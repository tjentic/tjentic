use std::path::Path;

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{Handle, Launch, Role, Screen, Session, Start, restart::Activity};
use crate::domain::{client::Client, plugin::replica::Place, tracker::Reference};

/// The ownership record. Several sessions may have roles on an item, but only one owns it.
pub trait Ownership {
    /// Reading the owner or a session failed.
    type ReadError: std::error::Error + Send + Sync + 'static;
    /// Recording a change failed, including when another session changed the owner first.
    type WriteError;

    /// Who is responsible for this item now.
    fn item_owner(&mut self, item: &Reference) -> Result<Option<Handle>, Self::ReadError>;
    /// The session as last recorded.
    fn session(&mut self, handle: Handle) -> Result<Option<Session>, Self::ReadError>;
    /// Change one role only if the owner still matches the one the gate checked.
    fn record_role(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        expected: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<(), Self::WriteError>;
}

/// The process table could not be read, so liveness is unknown; it never means "stopped".
#[derive(Debug, Error)]
#[error("cannot read the process table")]
pub struct ProcessTableError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Reads the operating system's process table.
pub trait Processes {
    /// When the process with this PID started, or `None` when no such process runs.
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError>;
}

/// A client that a launch started and that still runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Running<'a> {
    /// The launch.
    pub launch: TypedUuid<Launch>,
    /// The folder it started in.
    pub folder: &'a Path,
    /// The client's process.
    pub process: u32,
    /// When TJ started it.
    pub since: DateTime<Utc>,
}

/// What TJ needs from a client: core's driver port, which `claude::Driver` and `codex::Driver`
/// implement. The session service starts the client's own screen in the foreground, in a process
/// group of its own, and records the launch around it.
// TODO(#53): deliver a notice.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Driver {
    /// The client it drives.
    const CLIENT: Client;

    /// Why the folder's trust can't be told.
    type AdmitError: std::error::Error + Send + Sync + 'static;

    /// Why the screen can't be started.
    type StartError: std::error::Error + Send + Sync + 'static;

    /// Why the conversation the screen opened can't be told.
    type BindError: std::error::Error + Send + Sync + 'static;

    /// Why what the client does can't be told.
    type ActivityError: std::error::Error + Send + Sync + 'static;

    /// Where the client loads plugin copies from, which TJ holds at their pins there.
    fn place(&self) -> Place;

    /// Whether the repository's own plugin selection may load in `folder`. When not, the
    /// session loads no selected plugin. Codex asks the trust question here, on the
    /// terminal, when neither Codex nor TJ's record answers it (R14).
    async fn admits(&mut self, folder: &Path) -> Result<bool, Self::AdmitError>;

    /// The client's own screen for `start`: its program, arguments and environment, with TJ's
    /// plugins, instructions and tools, and the conversation it opens when the driver names it
    /// before it starts. It may write files the screen reads into `start.scratch`.
    async fn start(&mut self, start: &Start) -> Result<Screen, Self::StartError>;

    /// The conversation the screen opened, once its client has exited, for a screen that
    /// couldn't name it before it started ([`Screen::conversation`] was `None`); `None` when it
    /// opened none, as when the client was closed before its first message.
    async fn bind(&mut self) -> Result<Option<Handle>, Self::BindError>;

    /// What `client` does, for a restart that opens `conversation` again.
    async fn activity(
        &mut self,
        client: Running<'_>,
        conversation: Handle,
    ) -> Result<Activity, Self::ActivityError>;

    /// The screen for `start` as [`Self::start`] gives it, while a client that has its
    /// conversation open still runs. It takes over from that client once it has closed, through
    /// [`Self::take_over`].
    async fn ready(&mut self, start: &Start) -> Result<Screen, Self::StartError>;

    /// Have `screen`, from [`Self::ready`], open its conversation with the permissions the client
    /// before it had, now that it has gone. `closed` says whether that client closed by itself: one
    /// that was killed may not have saved a switch. It never has more: when they can't be told, it
    /// has the strictest there are, and what to tell the user is returned.
    fn take_over(&self, screen: &mut Screen, closed: bool) -> Option<String>;
}
