use std::error::Error;

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{Restart, State};
use crate::domain::session::Launch;

/// A restart couldn't be saved.
#[derive(Debug, Error)]
#[error("cannot save the restart")]
pub struct SaveError(#[source] pub Box<dyn Error + Send + Sync>);

/// A restart couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read the session's restarts")]
pub struct FindError(#[source] pub Box<dyn Error + Send + Sync>);

/// The restarts launches are due, and what became of them.
pub trait Restarts {
    /// Save `restart`, asked for at `now`, unless its launch is due one it doesn't replace.
    /// Returns the restart that counts: this one, or the one already due. One saved before is
    /// returned as it was, whatever became of it, unless it is still due for another launch, whose
    /// tab closed first: then it is this launch's.
    fn ask(&mut self, restart: &Restart, now: DateTime<Utc>) -> Result<Restart, SaveError>;

    /// The one `launch` waits for.
    fn due(&mut self, launch: TypedUuid<Launch>) -> Result<Option<Restart>, FindError>;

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

    /// Why the last restart of `launch` failed, once: `None` after its agent was told.
    fn take_failure(&mut self, launch: TypedUuid<Launch>) -> Result<Option<String>, SaveError>;
}
