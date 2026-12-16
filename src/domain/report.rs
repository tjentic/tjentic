//! Reports: the errors TJ records with the session, versions, command and output they came from.

/// The store that records and lists reports.
pub mod ports;

use chrono::{DateTime, Utc};

use super::{id::Id, session::Handle};

/// What a report says, before the store numbers it. It has no rule of its own, so its fields are
/// public and named.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Failure {
    /// When it happened.
    pub at: DateTime<Utc>,
    /// The session it happened in. A driver can fail before its client gives a thread ID, and the
    /// runtime's own failures belong to no session.
    pub session: Option<Handle>,
    /// The version of the `tj` build that recorded it.
    pub tj_version: String,
    /// The line the client prints for `--version`, such as `codex-cli 0.172.0`, which names the
    /// client; none when no client was involved.
    pub client_version: Option<String>,
    /// What failed, such as a command line or a client method.
    pub command: String,
    /// What it printed or answered.
    pub output: String,
}

/// A recorded failure and the number the store gave it.
#[derive(Debug, Clone)]
pub struct Report {
    id: Id<Self>,
    failure: Failure,
}

impl Report {
    /// A report as the store holds it. A failure has no rule to check.
    pub(crate) fn restore(id: Id<Self>, failure: Failure) -> Self {
        Self { id, failure }
    }

    /// The store's number for it.
    pub fn id(&self) -> Id<Self> {
        self.id
    }

    /// What it says.
    pub fn failure(&self) -> &Failure {
        &self.failure
    }
}
