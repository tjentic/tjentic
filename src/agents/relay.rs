//! Installs and runs the client entry points that connect an app to TJ's session service.

mod chat;
mod service;
pub(super) mod stream;
pub(super) mod threads;

use super::trust::{Trust, advice};
use crate::{
    command::Group,
    development::{self, CommandExt as _},
    domain::{
        client::Client,
        plugin::{Identity, Marketplace, replica::Place},
        session::{Caller, Start},
        standards::Skills,
    },
    folders::{Folders, PathExt as _},
    plugins::revisions::copies,
    terminal,
    update::program,
    worktree::CommandExt as _,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};
use strum::VariantArray;
use url::Url;
use uuid::Uuid;

pub(super) type Failure = Box<dyn Error + Send + Sync>;
pub(super) type Result<T> = std::result::Result<T, Failure>;
// A relay must clear the previous standards record before sending a replacement.
// The installed command reads a handoff's offer for the relay, and answers only its own parent.
const VERSION: u32 = 4;
const PROTOCOL_QUERY: &str = "--tj-relay-protocol";

/// The agent side of a launch. The host can run either protocol.
pub(super) trait Protocol {
    fn program(&self) -> Result<Option<PathBuf>>;
    /// The version field of one native `--version` output line.
    fn version<'a>(&self, line: &'a str) -> Option<&'a str>;
    fn login(&self) -> &'static str;
    /// False when only a running client can say which personal skills it loads.
    fn check_personal(
        &self,
        _folders: &Folders,
        _directory: &Path,
        _personal: &[Identity],
        _pinned: &Skills,
    ) -> Result<bool> {
        Ok(false)
    }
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
    Standards {
        digest: Option<Vec<u8>>,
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
    /// What to send the host for a handoff this chat offered.
    Offer {
        transfer: Uuid,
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
    names(tj, Existing::Refresh)
}

#[derive(Clone, Copy)]
enum Existing {
    Refresh,
    Verify,
}

pub(crate) fn source(tj: &Path) -> PathBuf {
    tj.with_file_name(format!("tj-agent{}", env::consts::EXE_SUFFIX))
}

pub(crate) fn ensure(tj: &Path) -> Result<Vec<PathBuf>> {
    // The per-client --version requests bypass the protocol used to start a chat.
    let mut command = Command::new(source(tj));
    command
        .without_repository()
        .arg(PROTOCOL_QUERY)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = Group::new(command)
        .spawn()?
        .output_until(Duration::from_secs(15), &AtomicBool::new(false))?
        .ok_or("the tj-agent protocol check timed out")?;
    if !output.status.success() || output.stdout != format!("{VERSION}\n").as_bytes() {
        return Err("tj-agent is incompatible with this tj. Reinstall both together".into());
    }
    Ok(names(tj, Existing::Verify)?)
}

fn names(tj: &Path, existing: Existing) -> io::Result<Vec<PathBuf>> {
    let source = source(tj);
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
        if matches!(existing, Existing::Verify) {
            match fs::symlink_metadata(&target) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
                Ok(meta) => {
                    // An older installation and a user's own program can have the same name.
                    if !meta.is_file()
                        || (file_id::get_file_id(&target)? != file_id::get_file_id(&source)?
                            && (meta.len() != source.metadata()?.len()
                                || fs::read(&source)? != fs::read(&target)?))
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            format!(
                                "kept {} because it differs from {}. Move it aside or run tj agents to replace the app programs",
                                target.display(),
                                source.display()
                            ),
                        ));
                    }
                    names.push(target);
                    continue;
                }
            }
        }
        let staging = tj.with_file_name(format!(".tj-agent-{}", Uuid::new_v4()));
        if cfg!(windows) {
            fs::copy(&source, &staging)?;
        } else {
            fs::hard_link(&source, &staging)?;
        }
        if matches!(existing, Existing::Verify) {
            tempfile::TempPath::try_from_path(staging)?.persist_noclobber(&target)?;
            names.push(target);
            continue;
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
    if name == "agent" && env::args_os().skip(1).eq([PROTOCOL_QUERY]) {
        println!("{VERSION}");
        return Ok(ExitCode::SUCCESS);
    }
    let agent = Client::parse(name)?;
    let folders = Folders::from_environment()?;
    let state = folders.state()?.to_path_buf();
    state.create_private()?;
    let relay = Relay {
        trust: Trust::new(&state, folders.home(), super::files()),
        installed: Installed {
            tj: program.with_file_name(format!("tj{}", env::consts::EXE_SUFFIX)),
            state,
            agent,
        },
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
    installed: Installed,
}

/// The installed command, which alone opens the store. A chat's listener asks it from a thread
/// of its own.
#[derive(Clone)]
struct Installed {
    state: PathBuf,
    tj: PathBuf,
    agent: Client,
}

impl Installed {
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
}

/// Take a parent session's markers and terminal address from a client the app starts, as a
/// terminal launch does, so its tools see only its own session.
pub(super) fn isolate(command: &mut Command) {
    for name in Caller::MARKERS.into_iter().chain(terminal::ADDRESS) {
        command.env_remove(name);
    }
}

impl Relay {
    fn request(&self, launch: Uuid, action: Action) -> Result<Value> {
        self.installed.request(launch, action)
    }

    pub(super) fn empty(&self) -> Result<tempfile::TempDir> {
        let dir = tempfile::Builder::new()
            .prefix("empty-")
            .tempdir_in(&self.installed.state)?;
        self.trust.require(dir.path())?;
        Ok(dir)
    }

    pub(super) fn pass(mut command: Command, folder: &Path) -> Result<ExitCode> {
        isolate(&mut command);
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
            "tj: using an empty folder for this request. To trust the project, run in a terminal{}",
            advice(folder)
        );
        Ok(Some(self.empty()?))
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
