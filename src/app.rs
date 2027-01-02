//! Identifies the app hosting a session, and routes to it what only the app can do: say whether a
//! chat is open, open one for a handoff, and move one to another model.

pub(crate) mod socket;
mod t3code;

use crate::{
    domain::{
        item::handoff::Transfer,
        lane::Setting,
        session::{
            Host, Launch,
            restart::{Reason, Restart},
        },
        subagent::Subagent,
    },
    session::presence::Presence,
    sqlite::handoffs::Handoff,
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};
use uuid::Uuid;

pub(crate) fn setup(
    home: Option<&Path>,
    programs: &[(crate::domain::client::Client, std::path::PathBuf)],
    report: &mut crate::setup::Report,
) {
    t3code::setup::configure(home, programs, report);
}

/// The app thread hosting this invocation, if any.
pub(crate) fn current() -> Option<Host> {
    t3code::current()
}

/// A terminal has no app status. An unreachable app has an unknown status.
pub(crate) fn presence(host: &Host) -> Option<Presence> {
    t3code::presence(host)
}

/// App-specific variables a new terminal must never inherit from its sender.
pub const SESSION_VARIABLES: [&str; 2] = t3code::SESSION_VARIABLES;

type Failure = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone)]
pub(crate) struct Access(t3code::Access);

pub(crate) fn host(id: &str) -> Option<Host> {
    t3code::host(id)
}

/// MCP servers supplied by the app. Each protocol translates the same
/// restrictions into the settings its client accepts.
pub(crate) const SERVERS: [&str; 2] = t3code::SERVERS;
pub(crate) const THREAD_ID: &str = t3code::THREAD_ID;

pub(crate) fn restricted_tools() -> impl Iterator<Item = &'static str> {
    t3code::restricted()
}

/// The copies the app made of a chat for its handoffs, by the handoff's ID, so that trying one
/// again makes no second copy.
#[derive(Default)]
struct Copies(Mutex<HashMap<Uuid, String>>);

impl Copies {
    fn of(&self, handoff: Uuid) -> Option<String> {
        self.held().get(&handoff).cloned()
    }

    fn keep(&self, handoff: Uuid, thread: String) {
        self.held().insert(handoff, thread);
    }

    fn forget(&self, handoff: Uuid) {
        self.held().remove(&handoff);
    }

    fn held(&self) -> MutexGuard<'_, HashMap<Uuid, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Access {
    pub(crate) fn read(server: &Value) -> Option<Self> {
        t3code::Access::read(server).map(Self)
    }
}

pub(crate) fn access(servers: &Value) -> Option<Access> {
    SERVERS
        .into_iter()
        .find_map(|name| Access::read(&servers[name]))
}

/// The commands that a call to `tool` of the app's `server` with `input` stands for, each as its
/// words.
pub(crate) fn stands_for(server: &str, tool: &str, input: &Value) -> Vec<&'static [&'static str]> {
    t3code::standing::stands_for(server, tool, input)
}

/// Each tool [`stands_for`] knows, as the name of its server, however a client writes that, and its
/// own.
pub(crate) fn tools() -> impl Iterator<Item = (String, &'static str)> {
    t3code::standing::tools()
}

/// The first message from the sender, without a host's attribution.
pub(crate) fn message(text: &str) -> &str {
    t3code::message(text).unwrap_or(text)
}

/// What a session of this user asks its chat's relay to have the app do. It names only a record of
/// the store, so nothing else can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Ask {
    /// Say whether the app lets TJ use its chats.
    Access,
    /// Open the recipient of this handoff.
    Open(Uuid),
    /// Go on by itself after this restart, on the model it gives.
    GoOn(Uuid),
    /// Do this restart once the turn that runs ends, which the relay does itself.
    Restart(Uuid),
    /// Start this subagent, which the relay does itself.
    Start(Uuid),
}

impl Ask {
    /// Whether only the app can do it, so that a chat it gave no access can't.
    fn is_for_app(self) -> bool {
        match self {
            Self::Access | Self::Open(_) | Self::GoOn(_) => true,
            Self::Restart(_) | Self::Start(_) => false,
        }
    }
}

/// The same, with all that the app is given, or that nothing is left to do.
#[derive(Serialize, Deserialize)]
pub(crate) enum Step {
    Open(Open),
    GoOn(GoOn),
    Done,
}

/// The model and effort a chat runs on, by the agent that has it.
#[derive(Serialize, Deserialize)]
struct Model {
    agent: String,
    family: String,
    effort: String,
}

impl From<&Setting> for Model {
    fn from(setting: &Setting) -> Self {
        Self {
            agent: setting.family().client().to_string(),
            family: setting.family().to_string(),
            effort: setting.effort().as_str().to_owned(),
        }
    }
}

/// A chat that goes on by itself once the turn that runs ends.
#[derive(Serialize, Deserialize)]
pub(crate) struct GoOn {
    /// The restart, which the app does once however often it is asked.
    id: Uuid,
    chat: String,
    /// The model it goes on with, unless that stays as it is.
    on: Option<Model>,
    message: String,
}

impl GoOn {
    /// How the chat of `host` goes on after `restart`, with `message`.
    pub(crate) fn new(
        restart: &Restart,
        host: &Host,
        message: &str,
    ) -> std::result::Result<Self, OpenError> {
        Ok(Self {
            id: restart.id().into_untyped_uuid(),
            chat: t3code::thread(host).ok_or(OpenError::NoThread)?.to_owned(),
            on: match restart.reason() {
                Reason::Lane(setting) => Some(setting.into()),
                Reason::Agent | Reason::Person => None,
            },
            message: message.to_owned(),
        })
    }

    pub(crate) fn changes_model(&self) -> bool {
        self.on.is_some()
    }
}

/// A recorded handoff as its sender's app opens it.
#[derive(Serialize, Deserialize)]
pub(crate) struct Open {
    title: String,
    folder: std::path::PathBuf,
    id: Uuid,
    on: Model,
    prompt: String,
    recipient: Recipient,
}

/// The chat a handoff opens.
#[derive(Serialize, Deserialize)]
enum Recipient {
    New,
    /// The closed one in this thread of the app.
    Closed(String),
    /// A new one with what was said in the sender's.
    Copy,
}

impl Open {
    /// What to open for `handoff` under `title`: a new chat, which can be a copy of its sender, or
    /// the one `recipient` names.
    pub(crate) fn new(
        handoff: &Handoff,
        title: String,
        recipient: Option<&Host>,
    ) -> std::result::Result<Self, OpenError> {
        let decision = handoff.decision.as_ref().ok_or(OpenError::Incomplete)?;
        let recipient = match recipient {
            Some(host) => {
                let thread = t3code::thread(host).ok_or(OpenError::NoThread)?;
                Recipient::Closed(thread.to_owned())
            }
            None if handoff.copy_of.is_some() => Recipient::Copy,
            None => Recipient::New,
        };
        Ok(Self {
            title,
            folder: handoff
                .directory
                .as_deref()
                .unwrap_or_else(|| handoff.item.worktree())
                .to_path_buf(),
            id: handoff.transfer.id().into_untyped_uuid(),
            on: (&decision.setting).into(),
            prompt: handoff.prompt.clone().ok_or(OpenError::Incomplete)?,
            recipient,
        })
    }
}

/// Why a session's app didn't do what its chat needs.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// An older offer is missing its lane decision or prompt.
    #[error("the handoff needs a lane decision and an assignment")]
    Incomplete,
    /// A chat needs an address in the same kind of app.
    #[error("the chat has no recorded thread in this app")]
    NoThread,
    /// The sender's local endpoint could not be found.
    #[error("cannot locate the sender's chat")]
    Locate(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The relay stopped or was unreachable.
    #[error("cannot reach this chat. Reopen it through TJ and try again")]
    Connect(#[from] std::io::Error),
    /// Another user's program answers where the relay should.
    #[error("the program at this chat's address isn't yours, so TJ sent it nothing")]
    Stranger,
    /// The two programs disagree on what to send or receive.
    #[error("invalid chat reply. Restart the app after updating TJ")]
    Protocol(#[from] serde_json::Error),
    /// The app told the relay why it couldn't do it.
    #[error("{0}")]
    Refused(String),
}

/// Ask the sender's live relay to open the handoff `transfer`. It reads the offer from the store
/// itself, so this names one and can't ask for anything else, and app credentials stay there.
pub fn open(
    state: &Path,
    launch: TypedUuid<Launch>,
    transfer: TypedUuid<Transfer>,
) -> std::result::Result<String, OpenError> {
    let ask = Ask::Open(transfer.into_untyped_uuid());
    socket::send(state, launch.into_untyped_uuid(), ask)
}

/// Ask the live relay of the chat of `launch` to have it go on by itself after `restart`, on that
/// one's model, as [`open`] does for a handoff. The app takes that only while the chat's turn runs.
pub fn go_on(
    state: &Path,
    launch: TypedUuid<Launch>,
    restart: TypedUuid<Restart>,
) -> std::result::Result<String, OpenError> {
    let ask = Ask::GoOn(restart.into_untyped_uuid());
    socket::send(state, launch.into_untyped_uuid(), ask)
}

/// Ask the live relay of the chat of `launch` to do `restart` once no turn runs, on the model the
/// chat has. The app itself has no part in it.
pub fn restart(
    state: &Path,
    launch: TypedUuid<Launch>,
    restart: TypedUuid<Restart>,
) -> std::result::Result<String, OpenError> {
    let ask = Ask::Restart(restart.into_untyped_uuid());
    socket::send(state, launch.into_untyped_uuid(), ask)
}

/// Ask the live relay of the chat of `launch` to start `subagent`, which only it can do: it has the
/// environment the app gives its agents. The app itself has no part in it.
pub fn start(
    state: &Path,
    launch: TypedUuid<Launch>,
    subagent: TypedUuid<Subagent>,
) -> std::result::Result<String, OpenError> {
    let ask = Ask::Start(subagent.into_untyped_uuid());
    socket::send(state, launch.into_untyped_uuid(), ask)
}

/// Whether the app of the chat of `launch` lets TJ open chats and set their models.
pub fn is_open_to(state: &Path, launch: TypedUuid<Launch>) -> bool {
    socket::send(state, launch.into_untyped_uuid(), Ask::Access).is_ok()
}
