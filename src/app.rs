//! Identifies the app hosting a session and routes presence checks and handoffs to that app.

pub(crate) mod socket;
mod t3code;

use crate::{
    domain::{
        item::handoff::Transfer,
        session::{Host, Launch},
    },
    session::presence::Presence,
    sqlite::handoffs::Handoff,
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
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

/// The first message from the sender, without a host's attribution.
pub(crate) fn message(text: &str) -> &str {
    t3code::message(text).unwrap_or(text)
}

/// A recorded handoff as its sender's app opens it.
#[derive(Serialize, Deserialize)]
pub(crate) struct Open {
    title: String,
    folder: std::path::PathBuf,
    id: Uuid,
    agent: String,
    model: String,
    effort: String,
    prompt: String,
    recipient: Option<String>,
}

impl Open {
    /// What to open for `handoff` under `title`: a new chat, or the one `recipient` names.
    pub(crate) fn new(
        handoff: &Handoff,
        title: String,
        recipient: Option<&Host>,
    ) -> std::result::Result<Self, OpenError> {
        let decision = handoff.decision.as_ref().ok_or(OpenError::Incomplete)?;
        let recipient = recipient
            .map(|host| {
                t3code::thread(host)
                    .ok_or(OpenError::NoThread)
                    .map(str::to_owned)
            })
            .transpose()?;
        Ok(Self {
            title,
            folder: handoff
                .directory
                .as_deref()
                .unwrap_or_else(|| handoff.item.worktree())
                .to_path_buf(),
            id: handoff.transfer.id().into_untyped_uuid(),
            agent: handoff.client.to_string(),
            model: decision.setting.family().to_string(),
            effort: decision.setting.effort().as_str().to_owned(),
            prompt: handoff.prompt.clone().ok_or(OpenError::Incomplete)?,
            recipient,
        })
    }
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
    /// Another user's program answers where the relay should.
    #[error("the program at this chat's address isn't yours, so TJ sent it nothing")]
    Stranger,
    /// The two programs disagree on what to send or receive.
    #[error("invalid chat reply. Restart the app after updating TJ")]
    Protocol(#[from] serde_json::Error),
    /// The app told the relay why it couldn't open the recipient.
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
    socket::send(
        state,
        launch.into_untyped_uuid(),
        transfer.into_untyped_uuid(),
    )
}
