//! Saving a note and checking the notes a session is about to load.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use super::{
    Archived, Checked, Fault, Flagged, Note, Progress, Replacement,
    ports::{Notes, ReadError, Replacements},
};

/// A note wasn't saved.
#[derive(Debug, Error)]
pub enum WriteError<E: std::error::Error + Send + Sync + 'static> {
    /// What it is to be replaced by already shipped.
    #[error("{0} already shipped, so follow it instead of saving a note")]
    Shipped(Replacement),
    /// What it is to be replaced by closed without shipping.
    #[error("{0} closed without shipping, so it replaces nothing: name one that is open")]
    Dropped(Replacement),
    /// What it is to be replaced by can't be found.
    #[error("nothing would replace the note")]
    NotFound(#[source] ReadError),
    /// The notes couldn't be changed.
    #[error("cannot save the note")]
    Notes(#[source] E),
}

/// A saved note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// Its file.
    pub file: PathBuf,
    /// Why its replacement couldn't be checked, if it couldn't.
    pub unchecked: Option<String>,
}

/// Save `note` when what replaces it is still open. It is saved too when GitHub can't be asked,
/// since the next session's check asks again.
pub fn write<N: Notes>(
    notes: &N,
    replacements: &impl Replacements,
    note: &Note,
    at: DateTime<Utc>,
) -> Result<Written, WriteError<N::Error>> {
    let replacement = note.replacement();
    let mut unchecked = None;
    for progress in replacements.read(std::slice::from_ref(replacement)) {
        match progress {
            Ok(Progress::Open) => {}
            Ok(Progress::Shipped) => return Err(WriteError::Shipped(replacement.clone())),
            Ok(Progress::Dropped) => return Err(WriteError::Dropped(replacement.clone())),
            Err(error @ ReadError::NotFound(_)) => return Err(WriteError::NotFound(error)),
            Err(error @ ReadError::Unreachable { .. }) => unchecked = Some(error.to_string_full()),
        }
    }
    let file = notes.save(note, at).map_err(WriteError::Notes)?;
    Ok(Written { file, unchecked })
}

/// Archive each note whose replacement shipped, and flag each that names none, or one that was
/// dropped or can't be read, leaving it where it is.
pub fn check<N: Notes>(
    notes: &N,
    replacements: &impl Replacements,
    at: DateTime<Utc>,
) -> Result<Checked, N::Error> {
    let held = notes.list()?;
    let mut asked: Vec<Replacement> = Vec::new();
    for replacement in held
        .iter()
        .filter_map(|note| note.replacement.as_ref().ok())
    {
        if !asked.contains(replacement) {
            asked.push(replacement.clone());
        }
    }
    let answers = replacements.read(&asked);
    let mut checked = Checked::default();
    for note in held {
        let fault = match &note.replacement {
            Err(unnamed) => Fault::Unnamed(unnamed.clone()),
            Ok(replacement) => {
                let answer = asked
                    .iter()
                    .zip(&answers)
                    .find_map(|(asked, answer)| (asked == replacement).then_some(answer));
                match answer {
                    Some(Ok(Progress::Open)) => continue,
                    Some(Ok(Progress::Shipped)) => {
                        if let Some(to) = notes.archive(&note, at)? {
                            checked.archived.push(Archived {
                                file: note.file.clone(),
                                to,
                                replacement: replacement.clone(),
                            });
                        }
                        continue;
                    }
                    Some(Ok(Progress::Dropped)) => Fault::Dropped(replacement.clone()),
                    Some(Err(error)) => Fault::Unread(error.to_string_full()),
                    None => Fault::Unread(format!("GitHub gave no answer for {replacement}")),
                }
            }
        };
        checked.flagged.push(Flagged {
            file: note.file,
            fault,
        });
    }
    Ok(checked)
}
