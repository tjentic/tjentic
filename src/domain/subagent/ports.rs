use std::{error::Error, path::Path};

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{Finished, State, Subagent};
use crate::domain::session::{Handle, Screen, Start, Wrapper, ports::Driver};

/// A subagent couldn't be saved.
#[derive(Debug, Error)]
#[error("cannot save the subagent")]
pub struct SaveError(#[source] pub Box<dyn Error + Send + Sync>);

/// A subagent couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read the subagents")]
pub struct FindError(#[source] pub Box<dyn Error + Send + Sync>);

/// The subagents TJ started, and what came of them.
pub trait Subagents {
    /// Save `subagent`, asked for at `now`, unless one with its ID is saved. Returns the saved
    /// one, which is this tab's from then on if it still waited for another, which closed first.
    fn add(&mut self, subagent: &Subagent, now: DateTime<Utc>) -> Result<Subagent, SaveError>;

    /// The one with this ID, if there is one.
    fn find(&mut self, id: TypedUuid<Subagent>) -> Result<Option<Subagent>, FindError>;

    /// Those that wait for the `tj` process `tab` to start them, oldest first.
    fn waiting(&mut self, tab: Wrapper) -> Result<Vec<Subagent>, FindError>;

    /// Record that the waiting subagent `id` runs, and is the `tj` process `tab`'s from then on:
    /// `false` when it no longer waits, as when it was stopped or another process began it first.
    fn begin(&mut self, id: TypedUuid<Subagent>, tab: Wrapper) -> Result<bool, SaveError>;

    /// Record at `now` that the subagent `id` ended as `state`. One that ended before keeps how
    /// it did.
    fn end(
        &mut self,
        id: TypedUuid<Subagent>,
        state: &State,
        now: DateTime<Utc>,
    ) -> Result<(), SaveError>;

    /// Have the subagent `id` report to `conversation`, which its tab has open now.
    fn report_to(&mut self, id: TypedUuid<Subagent>, conversation: Handle)
    -> Result<(), SaveError>;

    /// Record that what came of the subagent `id` was read.
    fn read(&mut self, id: TypedUuid<Subagent>) -> Result<(), SaveError>;

    /// Whether anyone read what came of the subagent `id`.
    fn is_read(&mut self, id: TypedUuid<Subagent>) -> Result<bool, FindError>;
}

/// What a client that ran without a screen left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Output<'a> {
    /// What it printed.
    pub printed: &'a [u8],
    /// What it printed to standard error.
    pub errors: &'a str,
    /// The folder it ran in.
    pub folder: &'a Path,
}

/// A client that runs a subagent, which `claude::Driver` and `codex::Driver` implement.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Runner: Driver {
    /// Why what it came back with can't be told.
    type FinishError: Error + Send + Sync + 'static;

    /// The client without a screen for `start`: it does the first prompt, prints what it said and
    /// exits. It has the permissions the conversation `parent` last recorded, or the strictest
    /// there are where they can't be told.
    async fn headless(&mut self, start: &Start, parent: Handle)
    -> Result<Screen, Self::StartError>;

    /// What the run that left `output` came back with.
    async fn finished(&mut self, output: Output<'_>) -> Result<Finished, Self::FinishError>;
}
