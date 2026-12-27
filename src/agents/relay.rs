//! The program an app starts. Only the installed command opens the store.
mod service;
use super::trust::Trust;
use crate::{
    development::{self, CommandExt as _},
    domain::{
        client::Client,
        plugin::{Marketplace, replica::Place},
        session::Start,
    },
    folders::{Folders, PathExt as _},
    plugins::revisions::copies,
    processes::{
        child::{Child, Seat},
        ending,
        signals::{Endings, Work},
    },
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
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, ExitCode, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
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
    pub(super) id: Uuid,
    pub(super) cwd: PathBuf,
    pub(super) settings: Settings,
    locks: Vec<File>,
    seen: Option<Vec<u8>>,
}
pub(super) fn handoff(text: &str) -> Option<Uuid> {
    crate::app::message(text)
        .lines()
        .next()?
        .strip_prefix("TJ handoff ")?
        .parse()
        .ok()
}

impl Chat<'_> {
    pub(super) fn bind(&self, thread: Uuid, host: Option<String>) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Bind {
                seen: self.seen.clone(),
                thread,
                folder: self.cwd.clone(),
                host,
            },
        )?;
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
    pub(super) fn refresh(&mut self, mut prepared: Chat<'_>, host: Option<String>) -> Result<()> {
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
        Ok(())
    }

    pub(super) fn reserve(&self, text: &str, new_chat: bool) -> Result<Option<Reservation>> {
        let Some(transfer) = handoff(text) else {
            return Ok(None);
        };
        let claim =
            RecipientClaim::take(&self.relay.state, TypedUuid::from_untyped_uuid(transfer))?
                .ok_or("another recipient is opening this handoff")?;
        let reservation = Reservation {
            transfer,
            new_chat,
            _claim: claim,
        };
        self.relay.request(self.id, reservation.action(false))?;
        Ok(Some(reservation))
    }

    pub(super) fn accept(&self, reservation: &Reservation) -> Result<()> {
        self.relay.request(self.id, reservation.action(true))?;
        Ok(())
    }
}

/// Keep other recipients and cancellation out until the client answers. Dropping
/// this on a refused request or a broken pipe leaves the original offer intact.
pub(super) struct Reservation {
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
        if let Err(e) = self.relay.request(self.id, Action::Close) {
            eprintln!("tj: ending chat: {e}");
        }
    }
}

fn digest(text: &str) -> Vec<u8> {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(text).to_vec()
}

pub(super) enum Event {
    Tick,
    App(Vec<u8>),
    Agent(Vec<u8>),
    Closed,
    Exited,
    Failed(io::Error),
}

fn read(
    input: impl io::Read + Send + 'static,
    send: SyncSender<Event>,
    line: fn(Vec<u8>) -> Event,
    end: Event,
) {
    thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            let mut bytes = Vec::new();
            match input.read_until(b'\n', &mut bytes) {
                Ok(0) => {
                    let _ = send.send(end);
                    break;
                }
                Ok(_) => {
                    if send.send(line(bytes)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = send.send(Event::Failed(e));
                    break;
                }
            }
        }
    });
}

/// One reader in each direction keeps a full pipe from blocking the other.
pub(super) struct Pipes {
    child: Option<Child>,
    input: Option<ChildStdin>,
    events: Receiver<Event>,
    endings: Endings,
    eof: bool,
    deadline: Option<Instant>,
}
impl Pipes {
    pub(super) fn start(mut command: Command) -> Result<Self> {
        command
            .without_repository()
            .on_own_profiles()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // The callback handles cross-session refusals. Accepting one here
        // would terminate every chat sharing this relay.
        let endings = Endings::take(Work::Service, |_| false)?;
        let mut child = Child::start(command, Seat::Apart)?;
        let (input, output) = child.take_pipes().ok_or("cannot open agent pipes")?;
        let (tx, events) = mpsc::sync_channel(64);
        read(io::stdin(), tx.clone(), Event::App, Event::Closed);
        read(output, tx, Event::Agent, Event::Exited);
        Ok(Self {
            child: Some(child),
            input: Some(input),
            events,
            endings,
            eof: false,
            deadline: None,
        })
    }
    pub(super) fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let input = self.input.as_mut().ok_or("agent input is closed")?;
        input.write_all(bytes)?;
        input.flush()?;
        Ok(())
    }
    pub(super) fn message(&mut self, value: &Value) -> Result<()> {
        self.send(format!("{value}\n").as_bytes())
    }
    pub(super) fn receive(&mut self, drain: Option<Duration>, preparing: bool) -> Result<Event> {
        loop {
            if self.eof && !preparing && self.input.take().is_some() {
                self.deadline = drain.map(|limit| Instant::now() + limit);
            }
            if self.endings.asked() || self.deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(Event::Exited);
            }
            match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Closed) => {
                    // Drain through the protocol handler. The app can close its input
                    // while a request (including our own initialization) is in flight.
                    self.eof = true;
                }
                Ok(event) => return Ok(event),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(Event::Exited),
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(Event::Tick),
            }
        }
    }

    pub(super) fn finish(&mut self) -> Result<ExitCode> {
        self.input.take();
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && !self.endings.asked() {
            if let Some(status) = self.child.as_mut().ok_or("missing client")?.try_wait()? {
                return Ok(status
                    .code()
                    .and_then(|c| u8::try_from(c).ok())
                    .map_or(ExitCode::FAILURE, ExitCode::from));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(ExitCode::SUCCESS)
    }
}
impl Drop for Pipes {
    fn drop(&mut self) {
        self.input.take();
        if let Some(child) = self.child.take() {
            let _ = ending::end(vec![child]);
        }
    }
}

pub(super) fn output(bytes: &[u8]) -> Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()?;
    Ok(())
}

pub(super) fn reply(value: &Value) -> Result<()> {
    output(format!("{value}\n").as_bytes())
}
