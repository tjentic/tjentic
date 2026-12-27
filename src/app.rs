//! How TJ interacts with the application hosting a session.

use crate::{domain::session::Terminal, session::presence::Presence};

mod t3code;

/// The app thread hosting this invocation, if any.
pub(crate) fn current() -> Option<Terminal> {
    t3code::current()
}

/// A terminal has no app status. An unreachable app has an unknown status.
pub(crate) fn presence(host: &Terminal) -> Option<Presence> {
    t3code::presence(host)
}

/// App-specific variables a new terminal must never inherit from its sender.
pub const SESSION_VARIABLES: [&str; 2] = t3code::SESSION_VARIABLES;

use crate::{
    domain::session::Launch,
    folders::Folders,
    ipc::{endpoint::SocketPath, listener, runtime::Runtime},
    sqlite::handoffs::Handoff,
};
use interprocess::local_socket::{
    GenericFilePath, ListenerNonblockingMode, Stream, ToFsName, prelude::*,
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use uuid::Uuid;

type Failure = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Failure>;

pub(crate) struct Access(t3code::Access);
pub(crate) fn host(id: &str) -> Option<Terminal> {
    t3code::host(id)
}
pub(crate) fn configure(config: &mut Value) -> Result<(Option<Access>, Option<String>)> {
    t3code::configure(config)
}
pub(crate) fn access(servers: &Value) -> Option<Access> {
    t3code::access(servers).map(Access)
}
/// The first message from the sender, without a host's attribution.
pub(crate) fn message(text: &str) -> &str {
    t3code::message(text).unwrap_or(text)
}

pub(crate) fn denied_tools() -> Vec<String> {
    t3code::denied()
}

#[derive(Serialize, Deserialize)]
struct Open {
    title: String,
    folder: std::path::PathBuf,
    id: Uuid,
    agent: String,
    model: String,
    effort: String,
    prompt: String,
    recipient: Option<String>,
}

fn address(state: &Path, launch: Uuid) -> Result<SocketPath> {
    let endpoint = Runtime::of(state).endpoint()?;
    Ok(endpoint.chat(launch)?)
}

/// A private socket for one open chat. Only the relay holds its access.
pub(crate) struct Listener {
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

pub(crate) fn listen(launch: Uuid, access: Option<Access>) -> Result<Option<Listener>> {
    let Some(Access(mut access)) = access else {
        return Ok(None);
    };
    let folders = Folders::from_environment()?;
    let state = folders.state()?;
    let endpoint = Runtime::of(state).endpoint()?;
    let address = address(state, launch)?;
    let socket = listener::Listener::options(&endpoint, &address)?.create_sync()?;
    socket.set_nonblocking(ListenerNonblockingMode::Accept)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let worker = thread::Builder::new().spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            match socket.accept() {
                Ok(mut stream) => {
                    let result = (|| -> Result<String> {
                        stream.set_recv_timeout(Some(Duration::from_secs(10)))?;
                        let mut line = String::new();
                        BufReader::new(&stream).read_line(&mut line)?;
                        access.open(&serde_json::from_str(&line)?)
                    })()
                    .map_err(|e| e.to_string());
                    let _ = writeln!(stream, "{}", serde_json::json!(result));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::park_timeout(Duration::from_millis(100));
                }
                Err(_) => break,
            }
        }
    })?;
    Ok(Some(Listener {
        stop,
        worker: Some(worker),
    }))
}

/// Why a handoff could not open in the sender's app.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// An older offer is missing its lane decision or prompt.
    #[error("the handoff needs a lane decision and an assignment")]
    Incomplete,
    /// A named recipient needs an address in the same kind of app.
    #[error("the recipient has no recorded thread in this app")]
    NoThread,
    /// The sender's local endpoint could not be found.
    #[error("cannot locate the sender's chat")]
    Locate(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The relay stopped or was unreachable.
    #[error("cannot reach this chat. Reopen it through TJ and retry the handoff")]
    Connect(#[from] std::io::Error),
    /// The two programs disagree on what to send or receive.
    #[error("invalid chat reply. Restart the app after updating TJ")]
    Protocol(#[from] serde_json::Error),
    /// The app told the relay why it couldn't open the recipient.
    #[error("{0}")]
    Refused(String),
}

/// Ask the sender's live relay to open a handoff, keeping app credentials out of the store.
pub fn open(
    state: &Path,
    launch: TypedUuid<Launch>,
    handoff: &Handoff,
    title: &str,
    recipient: Option<&Terminal>,
) -> std::result::Result<String, OpenError> {
    let decision = handoff.decision.as_ref().ok_or(OpenError::Incomplete)?;
    let id = handoff.transfer.id().into_untyped_uuid();
    let recipient = recipient
        .map(|host| {
            t3code::thread(host)
                .ok_or(OpenError::NoThread)
                .map(str::to_owned)
        })
        .transpose()?;
    let request = Open {
        title: title.to_owned(),
        folder: handoff
            .directory
            .as_deref()
            .unwrap_or_else(|| handoff.item.worktree())
            .to_path_buf(),
        id,
        agent: handoff.client.to_string(),
        model: decision.setting.family().to_string(),
        effort: decision.setting.effort().as_str().to_owned(),
        prompt: handoff.prompt.clone().ok_or(OpenError::Incomplete)?,
        recipient,
    };
    let address = address(state, launch.into_untyped_uuid()).map_err(OpenError::Locate)?;
    let mut stream = Stream::connect(address.as_path().to_fs_name::<GenericFilePath>()?)?;
    stream.set_recv_timeout(Some(Duration::from_secs(120)))?;
    writeln!(stream, "{}", serde_json::to_string(&request)?)?;
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    let result: std::result::Result<String, String> = serde_json::from_str(&response)?;
    result.map_err(OpenError::Refused)
}
