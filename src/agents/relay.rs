//! The program an app starts. Only the installed command opens the store.
mod service;
pub(super) mod stream;
use super::trust::Trust;
use crate::{
    app,
    development::{self, CommandExt as _},
    domain::{
        client::Client,
        plugin::{Marketplace, replica::Place},
        session::Start,
    },
    folders::{Folders, PathExt as _},
    plugins::revisions::copies,
    session::startup::RecipientClaim,
    update::program,
    worktree::CommandExt as _,
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env,
    error::Error,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use strum::VariantArray;
use url::Url;
use uuid::Uuid;

pub(super) type Failure = Box<dyn Error + Send + Sync>;
pub(super) type Result<T> = std::result::Result<T, Failure>;
// Version 1 accepted a handoff in one call. A relay must now hold
// the claim across validation and acknowledgement by the client.
const VERSION: u32 = 2;
pub(super) trait Protocol {
    fn run(&self, relay: &Relay, args: Vec<String>) -> Result<ExitCode>;
    fn place(&self, folders: &Folders) -> Result<Place>;
    fn settings(&self, start: &Start, folders: &Folders) -> Result<Settings>;
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Settings {
    pub(super) instructions: String,
    pub(super) standards: Option<String>,
    pub(super) arguments: Vec<String>,
    pub(super) config: Value,
}

/// The installed command chose the standards before seeing the app's settings.
/// Remove the app's choices for those plugins before adding TJ's own.
pub(super) fn managed(identity: &str) -> bool {
    Marketplace::covers(identity)
        || identity
            .rsplit_once('@')
            .is_some_and(|(_, market)| copies::is_copy(market))
}

pub(super) fn app_plugins(plugins: &mut Value) {
    if let Some(table) = plugins.as_object_mut() {
        table.retain(|identity, _| !managed(identity));
    }
}

#[derive(Serialize, Deserialize)]
enum Action {
    Prepare {
        folder: PathBuf,
        resume: Option<Uuid>,
        history: Option<Uuid>,
    },
    Delivered {
        digest: Vec<u8>,
    },
    Bind {
        seen: Option<Vec<u8>>,
        thread: Uuid,
        folder: PathBuf,
        host: Option<String>,
    },
    Move {
        folder: PathBuf,
        resume: Option<Uuid>,
        host: Option<String>,
    },
    Handoff {
        commit: bool,
        transfer: Uuid,
        new_chat: bool,
    },
    Close,
}

#[derive(Serialize, Deserialize)]
struct Request {
    agent: String,
    pid: u32,
    launch: Uuid,
    action: Action,
}

#[derive(Serialize, Deserialize)]
struct Prepared {
    seen: Option<Vec<u8>>,
    settings: Settings,
    locks: Vec<PathBuf>,
    cwd: PathBuf,
}

/// Refresh the executable names next to an installed tj, replacing each only once ready.
pub fn install(tj: &Path) -> io::Result<Vec<PathBuf>> {
    let source = tj.with_file_name(format!("tj-agent{}", env::consts::EXE_SUFFIX));
    // A previous Windows update may have renamed a running copy that
    // couldn't be deleted until its last chat ended.
    #[cfg(windows)]
    if let Some(directory) = tj.parent() {
        for entry in fs::read_dir(directory)?.flatten() {
            if entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix(".tj-old-"))
                .is_some_and(|id| Uuid::parse_str(id).is_ok())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let mut names = vec![];
    for agent in Client::VARIANTS {
        let target = tj.with_file_name(format!("tj-{agent}{}", env::consts::EXE_SUFFIX));
        let staging = tj.with_file_name(format!(".tj-agent-{}", Uuid::new_v4()));
        if cfg!(windows) {
            fs::copy(&source, &staging)?;
        } else {
            fs::hard_link(&source, &staging)?;
        }
        let old = tj.with_file_name(format!(".tj-old-{}", Uuid::new_v4()));
        let moved = cfg!(windows) && target.exists();
        if moved {
            fs::rename(&target, &old)?;
        }
        if let Err(e) = fs::rename(&staging, &target) {
            if moved {
                let _ = fs::rename(&old, &target);
            }
            let _ = fs::remove_file(staging);
            return Err(e);
        }
        // POSIX rename is a no-op when the links already name the same file.
        let _ = fs::remove_file(staging);
        if moved {
            let _ = fs::remove_file(old);
        }
        names.push(target);
    }
    Ok(names)
}

/// Start the unmodified client indicated by the name under which the app ran us.
pub fn run() -> Result<ExitCode> {
    #[cfg(windows)]
    crate::processes::withhold_standard_handles()?;
    let program = program::installed()?;
    let name = program
        .file_stem()
        .and_then(|n| n.to_str())
        .and_then(|s| s.strip_prefix("tj-"))
        .ok_or("choose a program from tj agents")?;
    let agent = Client::parse(name)?;
    let folders = Folders::from_environment()?;
    let state = folders.state()?.to_path_buf();
    state.create_private()?;
    let relay = Relay {
        tj: program.with_file_name(format!("tj{}", env::consts::EXE_SUFFIX)),
        trust: Trust::new(&state, folders.home(), super::files()),
        state,
        agent,
        folder: env::current_dir()?,
    };
    super::protocol(agent).run(&relay, env::args().skip(1).collect())
}

/// Serve one versioned request from a relay on the command's private pipes.
pub fn serve(protocol: u32, prepare: bool, folders: &Folders, api: Option<&Url>) -> Result<()> {
    if protocol != VERSION {
        return Err("TJ was updated, restart the app".into());
    }
    let request: Request = serde_json::from_reader(io::stdin().lock())?;
    if prepare != matches!(request.action, Action::Prepare { .. }) {
        return Err("invalid relay operation".into());
    }
    let reply = service::answer(request, folders, api)?;
    serde_json::to_writer(io::stdout().lock(), &reply)?;
    Ok(())
}

pub(super) struct Relay {
    pub(super) trust: Trust,
    pub(super) folder: PathBuf,
    state: PathBuf,
    tj: PathBuf,
    agent: Client,
}

impl Relay {
    fn request(&self, launch: Uuid, action: Action) -> Result<Value> {
        let mut command = Command::new(&self.tj);
        command
            .arg("relay")
            .args(["--protocol", &VERSION.to_string()]);
        if matches!(action, Action::Prepare { .. }) {
            command.arg("--prepare");
            if development::is_running()?
                && let Some(api) = env::var_os("TJ_TEST_GITHUB_API")
            {
                command.arg("--github-api").arg(api);
            }
        }
        let mut helper = command
            .without_repository()
            .current_dir(&self.state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let request = Request {
            agent: self.agent.to_string(),
            pid: std::process::id(),
            launch,
            action,
        };
        serde_json::to_writer(helper.stdin.take().ok_or("no pipe to tj")?, &request)?;
        let output = helper.wait_with_output()?;
        if !output.status.success() {
            let report = String::from_utf8_lossy(&output.stderr);
            let why = report.trim();
            return Err(why.strip_prefix("tj: ").unwrap_or(why).to_owned().into());
        }
        io::stderr().write_all(&output.stderr)?;
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    pub(super) fn prepare(
        &self,
        folder: &Path,
        resume: Option<Uuid>,
        history: Option<Uuid>,
    ) -> Result<Chat<'_>> {
        let id = Uuid::new_v4();
        // Unwind even a failed preparation. It may have written scratch files or
        // put holds in the store before the installed command lost its pipe.
        let mut chat = Chat {
            relay: self,
            id,
            settings: Settings::default(),
            cwd: folder.to_path_buf(),
            locks: Vec::new(),
            seen: None,
            listener: None,
            progress: if resume.is_some() || history.is_some() {
                Progress::WithHistory
            } else {
                Progress::New
            },
        };
        let reply = self.request(
            id,
            Action::Prepare {
                folder: folder.into(),
                resume,
                history,
            },
        )?;
        let Prepared {
            seen,
            settings,
            locks,
            cwd,
        } = serde_json::from_value(reply)?;
        chat.seen = seen;
        chat.settings = settings;
        chat.cwd = cwd;
        for path in locks {
            let file = copies::lease(&self.state, &path)?;
            file.lock_shared()?;
            if !path.is_dir() {
                return Err("plugin copy disappeared during startup".into());
            }
            chat.locks.push(file);
        }
        Ok(chat)
    }

    pub(super) fn empty(&self) -> Result<tempfile::TempDir> {
        let dir = tempfile::Builder::new()
            .prefix("empty-")
            .tempdir_in(&self.state)?;
        self.trust.require(dir.path())?;
        Ok(dir)
    }

    pub(super) fn pass(mut command: Command, folder: &Path) -> Result<ExitCode> {
        let status = command
            .without_repository()
            .on_own_profiles()
            .current_dir(folder)
            .status()?;
        Ok(status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from))
    }

    pub(super) fn one_off(&self, folder: &Path) -> Result<Option<tempfile::TempDir>> {
        if self.trust.covers(folder)? {
            return Ok(None);
        }
        eprintln!(
            "tj: using an empty folder for this request. To trust the project run tj trust {}",
            folder.display()
        );
        Ok(Some(self.empty()?))
    }
}

pub(super) struct Chat<'a> {
    relay: &'a Relay,
    id: Uuid,
    pub(super) cwd: PathBuf,
    pub(super) settings: Settings,
    locks: Vec<File>,
    seen: Option<Vec<u8>>,
    listener: Option<app::Listener>,
    progress: Progress,
}

enum Progress {
    New,
    WithHistory,
    Started,
}

impl Chat<'_> {
    pub(super) fn bind(
        &mut self,
        thread: Uuid,
        host: Option<String>,
        access: Option<app::Access>,
    ) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Bind {
                seen: self.seen.clone(),
                thread,
                folder: self.cwd.clone(),
                host,
            },
        )?;
        self.listen(access)
    }

    pub(super) fn listen(&mut self, access: Option<app::Access>) -> Result<()> {
        // Release the previous socket before binding the replacement.
        self.listener.take();
        self.listener = app::listen(self.id, access)?;
        Ok(())
    }

    pub(super) fn changed_standards(&self) -> Option<&str> {
        let text = self.settings.standards.as_deref()?;
        (self.seen.as_ref() != Some(&digest(text))).then_some(text)
    }

    pub(super) fn delivered(&mut self) -> Result<()> {
        if let Some(text) = self.changed_standards() {
            let digest = digest(text);
            self.relay.request(
                self.id,
                Action::Delivered {
                    digest: digest.clone(),
                },
            )?;
            self.seen = Some(digest);
        }
        Ok(())
    }

    pub(super) fn moved(&mut self, folder: PathBuf) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Move {
                folder: folder.clone(),
                resume: None,
                host: None,
            },
        )?;
        self.cwd = folder;
        Ok(())
    }
    /// Only after a successful resume, transfer the new holds to the existing
    /// launch. Dropping the temporary preparation then releases only its scratch files.
    pub(super) fn refresh(
        &mut self,
        mut prepared: Chat<'_>,
        host: Option<String>,
        access: Option<app::Access>,
    ) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Move {
                folder: prepared.cwd.clone(),
                resume: Some(prepared.id),
                host,
            },
        )?;
        self.cwd.clone_from(&prepared.cwd);
        std::mem::swap(&mut self.locks, &mut prepared.locks);
        std::mem::swap(&mut self.settings, &mut prepared.settings);
        if access.is_some() {
            self.listen(access)?;
        }
        Ok(())
    }

    pub(super) fn is_first(&self) -> bool {
        !matches!(self.progress, Progress::Started)
    }

    /// Keep the claim with the request. Dropping a refused request leaves the
    /// first turn available for a retry.
    pub(super) fn first_turn(&self, text: Option<&str>) -> Result<Option<FirstTurn>> {
        if !self.is_first() {
            return Ok(None);
        }
        let reservation = self.reserve(text)?;
        Ok(Some(FirstTurn { reservation }))
    }

    fn reserve(&self, text: Option<&str>) -> Result<Option<Reservation>> {
        let Some(id) = text.and_then(handoff) else {
            return Ok(None);
        };
        let transfer = id.parse()?;
        let claim =
            RecipientClaim::take(&self.relay.state, TypedUuid::from_untyped_uuid(transfer))?
                .ok_or("another recipient is opening this handoff")?;
        let reservation = Reservation {
            transfer,
            new_chat: matches!(self.progress, Progress::New),
            _claim: claim,
        };
        self.relay.request(self.id, reservation.action(false))?;
        Ok(Some(reservation))
    }

    pub(super) fn started(&mut self, turn: FirstTurn) -> Result<()> {
        if let Some(reservation) = turn.reservation {
            self.relay.request(self.id, reservation.action(true))?;
        }
        self.progress = Progress::Started;
        Ok(())
    }
}

pub(super) fn handoff(text: &str) -> Option<&str> {
    app::message(text)
        .lines()
        .next()?
        .strip_prefix("TJ handoff ")
}

pub(super) struct FirstTurn {
    reservation: Option<Reservation>,
}

impl FirstTurn {
    pub(super) fn has_handoff(&self) -> bool {
        self.reservation.is_some()
    }
}

/// Keep other recipients and cancellation out until the client answers. Dropping
/// this on a refused request or a broken pipe leaves the original offer intact.
struct Reservation {
    transfer: Uuid,
    new_chat: bool,
    _claim: RecipientClaim,
}

impl Reservation {
    fn action(&self, commit: bool) -> Action {
        Action::Handoff {
            transfer: self.transfer,
            new_chat: self.new_chat,
            commit,
        }
    }
}
impl Drop for Chat<'_> {
    fn drop(&mut self) {
        self.listener.take();
        if let Err(e) = self.relay.request(self.id, Action::Close) {
            eprintln!("tj: ending chat: {e}");
        }
    }
}

fn digest(text: &str) -> Vec<u8> {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(text).to_vec()
}

pub(super) fn reply(value: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")?;
    out.flush()?;
    Ok(())
}
