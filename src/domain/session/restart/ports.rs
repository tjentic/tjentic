use std::error::Error;

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{Restart, State};
use crate::domain::session::Handle;

/// A restart couldn't be saved.
#[derive(Debug, Error)]
#[error("cannot save the restart")]
pub struct SaveError(#[source] pub Box<dyn Error + Send + Sync>);

/// A restart couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read the session's restarts")]
pub struct FindError(#[source] pub Box<dyn Error + Send + Sync>);

/// The restarts sessions are due, and what became of them.
pub trait Restarts {
    /// Save `restart`, asked for at `now`, unless its conversation is due one it doesn't replace.
    /// Returns the restart that counts: this one, or the one already due. One saved before is
    /// returned as it was, whatever became of it.
    fn ask(&mut self, restart: &Restart, now: DateTime<Utc>) -> Result<Restart, SaveError>;

    /// The one `conversation` waits for.
    fn due(&mut self, conversation: Handle) -> Result<Option<Restart>, FindError>;

    /// How far the restart `id` is, or `None` where there is none.
    fn state(&mut self, id: TypedUuid<Restart>) -> Result<Option<State>, FindError>;

    /// Record at `now` that the due restart `id` ended as `state`. One that ended before keeps
    /// how it did.
    fn end(
        &mut self,
        id: TypedUuid<Restart>,
        state: &State,
        now: DateTime<Utc>,
    ) -> Result<(), SaveError>;

    /// Why the last restart of `conversation` failed, once: `None` after its agent was told.
    fn take_failure(&mut self, conversation: Handle) -> Result<Option<String>, SaveError>;
}
