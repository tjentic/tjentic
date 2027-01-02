//! Installs and runs the client entry points that connect an app to TJ's session service.

mod chat;
mod service;
pub(super) mod stream;
pub(super) mod threads;

use super::trust::Trust;
use crate::{
    command::Group,
    development::{self, CommandExt as _},
    domain::{
        client::Client,
        plugin::{Identity, Managed, replica::Place},
        session::{Caller, Start, Wrapper},
        standards::{Skills, coverage::Listed},
    },
    escape::StrExt as _,
    folders::{Folders, PathExt as _},
    plugins::revisions::copies,
    processes::Table,
    terminal,
    update::program,
    worktree::CommandExt as _,
};
use display_full_error::DisplayFullErrorExt as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    ffi::OsStr,
    fs,
    io::{self, Write},
    mem,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use strum::VariantArray;
use url::Url;
use uuid::Uuid;

pub(super) type Failure = Box<dyn Error + Send + Sync>;
pub(super) type Result<T> = std::result::Result<T, Failure>;
// A relay must clear the previous standards record before sending a replacement.
// The installed command reads a handoff's offer for the relay, and answers only its own parent.
// It says whether a conversation keeps an assignment its client couldn't answer.
// It says how a chat goes on after a restart, and hears what came of one. It starts a chat's
// subagents.
// A relay turns off only the plugins of the marketplace the installed command says it pins.
const VERSION: u32 = 7;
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
        _listed: &[Listed],
    ) -> Result<bool> {
        Ok(false)
    }
    /// Whether a message the client couldn't answer stays in the conversation, so that its next
    /// turn can act on it.
    fn keeps_unanswered(&self) -> bool {
        false
    }
    /// Whether the saved conversation `thread` has the message that brought it the handoff
    /// `transfer`. A client that ends early can lose one it was sent.
    fn has_handoff(&self, _folders: &Folders, _thread: Uuid, _transfer: Uuid) -> Result<bool> {
        Ok(true)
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
    pub(super) managed: Pinned,
    /// Why the client won't run TJ's hook, which nobody else is told.
    #[serde(skip)]
    pub(super) unhooked: Option<String>,
}

/// The marketplace whose plugins TJ loads, as [`Managed`] holds it.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Pinned {
    marketplace: Option<String>,
    left: BTreeSet<String>,
}

impl From<&Managed> for Pinned {
    fn from(managed: &Managed) -> Self {
        Self {
            marketplace: managed.marketplace().map(str::to_owned),
            left: managed.left().clone(),
        }
    }
}

impl From<&Pinned> for Managed {
    fn from(pinned: &Pinned) -> Self {
        Self::new(pinned.marketplace.clone(), pinned.left.clone())
    }
}

/// The installed command chose the standards before seeing the app's settings.
/// Remove the app's choices for those plugins, and for any TJ copy, before adding TJ's own.
pub(super) fn managed(identity: &str, managed: &Managed) -> bool {
    managed.covers(identity)
        || identity
            .rsplit_once('@')
            .is_some_and(|(_, market)| copies::is_copy(market))
}

pub(super) fn app_plugins(plugins: &mut Value, managed: &Managed) {
    if let Some(table) = plugins.as_object_mut() {
        table.retain(|identity, _| !self::managed(identity, managed));
    }
}

#[derive(Serialize, Deserialize)]
enum Action {
    Prepare {
        folder: PathBuf,
        resume: Option<Uuid>,
        history: Option<Uuid>,
    },
    /// The last standards in the conversation, which are uncertain without a `digest`.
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
    /// Which handoff's assignment is in the conversation, once a message that carried one is
    /// withdrawn.
    Assignment {
        transfer: Option<Uuid>,
    },
    /// What to send the host for a handoff this chat offered.
    Offer {
        transfer: Uuid,
    },
    /// What to send the host for this chat to go on after a restart.
    GoOn {
        restart: Uuid,
    },
    /// Start a subagent this chat asked for.
    Start {
        subagent: Uuid,
    },
    /// Whether this chat is due this restart, which its relay does itself.
    Restart {
        restart: Uuid,
    },
    /// This restart was done, or the client stayed open as it was for the reason `failed` gives.
    Restarted {
        restart: Uuid,
        failed: Option<String>,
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
    assigned: Option<Uuid>,
}

/// Text that only TJ's own programs hold, so an install replaces no program of the user's that
/// has the same name.
static MARK: &str = "tjentic's relay for chats in apps";

/// Put the program each app starts beside an installed `tj`, replacing an older one TJ put there
/// only once its successor is ready.
pub fn install(tj: &Path) -> io::Result<Vec<PathBuf>> {
    let source = source(tj);
    #[cfg(windows)]
    remove_replaced(tj)?;
    // One name that is the user's own doesn't stop the other from following an update.
    let put: Vec<_> = Client::VARIANTS
        .iter()
        .map(|agent| {
            let target = tj.with_file_name(format!("tj-{agent}{}", env::consts::EXE_SUFFIX));
            put(&source, &target).map(|()| target)
        })
        .collect();
    put.into_iter().collect()
}

/// Bring the app programs beside `tj` to its own build. An update can stop once Cargo has
/// replaced `tj` and before they follow, so this looks each time.
pub(crate) fn refresh(tj: &Path) -> io::Result<()> {
    // A build from before chats in apps has none.
    if source(tj).is_file() {
        install(tj)?;
    }
    Ok(())
}

/// Delete the copies an earlier update moved aside but couldn't delete while a chat ran them.
#[cfg(windows)]
fn remove_replaced(tj: &Path) -> io::Result<()> {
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
    Ok(())
}

/// Make `target` the program `source`, unless a program that isn't TJ's is there.
fn put(source: &Path, target: &Path) -> io::Result<()> {
    let found = match fs::symlink_metadata(target) {
        Ok(found) => Some(found),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(found) = &found {
        if found.is_file() && file_id::get_file_id(target)? == file_id::get_file_id(source)? {
            return Ok(());
        }
        let program = if found.is_file() {
            fs::read(target)?
        } else {
            Vec::new()
        };
        if found.len() == source.metadata()?.len() && program == fs::read(source)? {
            return Ok(());
        }
        if !program
            .windows(MARK.len())
            .any(|part| part == MARK.as_bytes())
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "kept {}, which isn't TJ's. Move it aside and run tj agents",
                    target.display()
                ),
            ));
        }
    }
    let staging = target.with_file_name(format!(".tj-agent-{}", Uuid::new_v4()));
    if cfg!(windows) {
        fs::copy(source, &staging)?;
    } else {
        fs::hard_link(source, &staging)?;
    }
    let staging = tempfile::TempPath::try_from_path(staging)?;
    if found.is_none() {
        staging.persist_noclobber(target)?;
        return Ok(());
    }
    let old = target.with_file_name(format!(".tj-old-{}", Uuid::new_v4()));
    // Windows can't replace a program a chat is running, but can move it aside.
    if cfg!(windows) {
        fs::rename(target, &old)?;
    }
    let staged = staging.to_path_buf();
    if let Err(error) = staging.persist(target) {
        if cfg!(windows) {
            let _ = fs::rename(&old, target);
        }
        return Err(error.into());
    }
    // Another install may have made both names the same file, and Unix then keeps the two.
    let _ = fs::remove_file(staged);
    if cfg!(windows) {
        let _ = fs::remove_file(old);
    }
    Ok(())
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
    Ok(install(tj)?)
}

/// Whether `process` is a relay. A session in a terminal inside an app has the app's markers too,
/// so only the program that opened it tells the two apart.
pub fn runs(process: Wrapper) -> bool {
    Table.program(process).is_some_and(|name| {
        let name = Path::new(&name).file_stem().and_then(OsStr::to_str);
        name.and_then(|name| name.strip_prefix("tj-"))
            .is_some_and(|agent| Client::parse(agent).is_ok())
    })
}

/// Start the unmodified client indicated by the name under which the app ran us.
pub fn run() -> Result<ExitCode> {
    #[cfg(windows)]
    crate::processes::withhold_standard_handles()?;
    // Read here so that the linker keeps it in the program.
    std::hint::black_box(MARK);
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
        unclosed: Mutex::default(),
        finishing: Mutex::default(),
        ended: OnceLock::new(),
    };
    let ended = super::protocol(agent).run(&relay, env::args().skip(1).collect());
    relay.finish();
    ended
}

/// Serve one versioned request from a relay on the command's private pipes.
pub fn serve(protocol: u32, prepare: bool, folders: &Folders, api: Option<&Url>) -> Result<()> {
    if protocol != VERSION {
        return Err("TJ was updated, restart the app".into());
    }
    let request: Request = serde_json::from_reader(io::stdin().lock()).map_err(RequestError)?;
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
    /// Chats that ended while TJ couldn't record it, as when the store was locked. This process
    /// runs on, so only it can say they ended.
    unclosed: Mutex<Vec<Uuid>>,
    /// The threads of closed chats whose last handoff waits for the app.
    finishing: Mutex<Vec<JoinHandle<()>>>,
    /// Set when this process is asked to end, from the start of its client on.
    ended: OnceLock<Arc<AtomicBool>>,
}

/// What the installed command printed isn't the answer the relay asked for.
#[derive(Debug, thiserror::Error)]
#[error("can't read the answer {} relay gave this chat", tj.display())]
struct AnswerError {
    tj: PathBuf,
    source: serde_json::Error,
}

/// What the relay sent the installed command isn't a request.
#[derive(Debug, thiserror::Error)]
#[error("can't read the request a chat's relay sent tj")]
struct RequestError(#[source] serde_json::Error);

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
        let prepares = matches!(action, Action::Prepare { .. });
        if prepares {
            command.arg("--prepare");
        }
        if (prepares || matches!(action, Action::Start { .. }))
            && development::is_running()?
            && let Some(api) = env::var_os("TJ_TEST_GITHUB_API")
        {
            command.arg("--github-api").arg(api);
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
        serde_json::from_slice(&output.stdout).map_err(|source| self.unreadable(source).into())
    }

    fn unreadable(&self, source: serde_json::Error) -> AnswerError {
        AnswerError {
            tj: self.tj.clone(),
            source,
        }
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
        let unclosed = mem::take(&mut *self.unclosed());
        for id in unclosed {
            self.close(id);
        }
        self.installed.request(launch, action)
    }

    /// Record that the chat `launch` ended, or keep it for the next request to try again.
    fn close(&self, launch: Uuid) {
        if let Err(error) = self.installed.request(launch, Action::Close) {
            eprintln!("tj: ending chat: {}", error.display_full());
            self.unclosed().push(launch);
        }
    }

    fn unclosed(&self) -> MutexGuard<'_, Vec<Uuid>> {
        self.unclosed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn finish_later(&self, handoff: JoinHandle<()>) {
        let mut finishing = self.finishing();
        finishing.retain(|handoff| !handoff.is_finished());
        finishing.push(handoff);
    }

    /// Wait for the app to answer every handoff the closed chats sent, or until this process is
    /// asked to end.
    fn finish(&self) {
        let finishing = mem::take(&mut *self.finishing());
        let ended = || {
            self.ended
                .get()
                .is_some_and(|ended| ended.load(Ordering::SeqCst))
        };
        while finishing.iter().any(|handoff| !handoff.is_finished()) && !ended() {
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn finishing(&self) -> MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.finishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
        let Some(refusal) = self.trust.refusal(folder)? else {
            return Ok(None);
        };
        let said = format!(
            "tj: using an empty folder for this request, because you haven't trusted {}.\n{}",
            refusal.untrusted, refusal.remedy
        );
        eprintln!("{}", said.for_terminal());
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
