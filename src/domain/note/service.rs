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
) -> Result<Written, WriteError<N::SaveError>> {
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
/// dropped or can't be read, or can't be moved, leaving it where it is. A read cut short answers
/// only the replacements it asked about first, so `at` also picks where in the list they start,
/// and no note is behind the others at every check.
pub fn check<N: Notes>(
    notes: &N,
    replacements: &impl Replacements,
    at: DateTime<Utc>,
) -> Result<Checked, N::ListError> {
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
    if !asked.is_empty() {
        let first = at.timestamp_subsec_micros() as usize % asked.len();
        asked.rotate_left(first);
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
                    Some(Ok(Progress::Shipped)) => match notes.archive(&note, at) {
                        Ok(to) => {
                            checked.archived.extend(to.map(|to| Archived {
                                file: note.file.clone(),
                                to,
                                replacement: replacement.clone(),
                            }));
                            continue;
                        }
                        // The others are still checked, and what has moved is still told.
                        Err(error) => Fault::Unmoved {
                            replacement: replacement.clone(),
                            reason: error.to_string_full(),
                        },
                    },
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

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, io, path::Path};

    use super::*;
    use crate::domain::note::Held;

    /// Notes `1.md` to `<count>.md`, each replaced by the issue of its number; `held_open`
    /// can't be moved.
    struct Fake {
        count: u32,
        held_open: u32,
        moved: RefCell<Vec<PathBuf>>,
    }

    fn issue(number: u32) -> Replacement {
        Replacement::parse(&format!("https://github.com/paper/widget/issues/{number}")).unwrap()
    }

    impl Notes for Fake {
        type ListError = io::Error;
        type SaveError = io::Error;
        type ArchiveError = io::Error;

        fn list(&self) -> Result<Vec<Held>, io::Error> {
            let held = (1..=self.count).map(|number| Held {
                file: PathBuf::from(format!("{number}.md")),
                replacement: Ok(issue(number)),
            });
            Ok(held
                .filter(|note| !self.moved.borrow().contains(&note.file))
                .collect())
        }

        fn save(&self, _: &Note, _: DateTime<Utc>) -> Result<PathBuf, io::Error> {
            unreachable!("a check saves nothing")
        }

        fn archive(&self, note: &Held, _: DateTime<Utc>) -> Result<Option<PathBuf>, io::Error> {
            if note.file == Path::new(&format!("{}.md", self.held_open)) {
                return Err(io::Error::other("another process holds it"));
            }
            self.moved.borrow_mut().push(note.file.clone());
            Ok(Some(Path::new("archive").join(&note.file)))
        }
    }

    /// Every replacement shipped, but only the first `answers` asked are answered in time.
    struct Slow {
        answers: usize,
    }

    impl Replacements for Slow {
        fn read(&self, asked: &[Replacement]) -> Vec<Result<Progress, ReadError>> {
            asked
                .iter()
                .enumerate()
                .map(|(at, replacement)| {
                    if at < self.answers {
                        Ok(Progress::Shipped)
                    } else {
                        Err(ReadError::Unreachable {
                            replacement: replacement.clone(),
                            source: "too slow".into(),
                        })
                    }
                })
                .collect()
        }
    }

    fn fake(count: u32, held_open: u32) -> Fake {
        Fake {
            count,
            held_open,
            moved: RefCell::default(),
        }
    }

    fn at(micros: u32) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, micros * 1_000).unwrap()
    }

    #[test]
    fn a_note_that_cannot_be_moved_is_flagged_and_the_others_still_move() {
        let notes = fake(3, 2);

        let checked = check(&notes, &Slow { answers: 3 }, at(0)).unwrap();

        let moved: Vec<&Path> = checked
            .archived
            .iter()
            .map(|one| one.file.as_path())
            .collect();
        assert_eq!(moved, [Path::new("1.md"), Path::new("3.md")]);
        let [flagged] = &checked.flagged[..] else {
            panic!("{checked:?}");
        };
        assert_eq!(
            flagged.to_string(),
            "2.md was replaced by https://github.com/paper/widget/issues/2, but couldn't be \
             moved to the archive: another process holds it"
        );
    }

    #[test]
    fn every_note_is_asked_about_first_at_some_check() {
        for first in 0..5 {
            let notes = fake(5, 0);

            check(&notes, &Slow { answers: 1 }, at(first)).unwrap();

            // 1_800_000_000 is the second; only its fraction picks the start.
            assert_eq!(
                *notes.moved.borrow(),
                [PathBuf::from(format!("{}.md", first + 1))]
            );
        }
    }
}
