//! What checking and saving notes needs from outside: where they are kept, and how far their
//! replacements have come.

use std::{error::Error, path::PathBuf};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Held, Note, Progress, Replacement};

/// How far a replacement has come couldn't be told.
#[derive(Debug, Error)]
pub enum ReadError {
    /// There is no such issue or pull request, or your sign-in can't read it.
    #[error("{0} doesn't exist, or your GitHub sign-in can't read it")]
    NotFound(Replacement),
    /// GitHub couldn't be asked, or its answer couldn't be read.
    #[error("could not read {replacement}")]
    Unreachable {
        /// The replacement.
        replacement: Replacement,
        /// What failed.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
}

/// Where a clone's notes are kept.
pub trait Notes {
    /// Why the notes couldn't be listed.
    type ListError: Error + Send + Sync + 'static;
    /// Why a note couldn't be saved.
    type SaveError: Error + Send + Sync + 'static;
    /// Why a note couldn't be archived.
    type ArchiveError: Error + Send + Sync + 'static;

    /// Every note, whoever wrote it.
    fn list(&self) -> Result<Vec<Held>, Self::ListError>;

    /// Write `note` as of `at`, with its line in the index, keeping an earlier note of its name
    /// in the archive. Returns the note's file.
    fn save(&self, note: &Note, at: DateTime<Utc>) -> Result<PathBuf, Self::SaveError>;

    /// Move `note` to the archive's folder for the day of `at` and drop its line from the index.
    /// Returns where it is now, or `None` when it has changed or gone since it was listed.
    fn archive(
        &self,
        note: &Held,
        at: DateTime<Utc>,
    ) -> Result<Option<PathBuf>, Self::ArchiveError>;
}

/// The issues and pull requests that replace notes, in any repository.
pub trait Replacements {
    /// How far each of `asked` has come, in their order.
    fn read(&self, asked: &[Replacement]) -> Vec<Result<Progress, ReadError>>;
}
