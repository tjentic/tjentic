//! The folders you said yes to, in a file of their own beside the store, so a store that starts
//! again asks nothing twice.

use std::{
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use atomic_write_file::AtomicWriteFile;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::folders::{NotUnicodeError, PathExt as _};

/// The version of the file's layout this build writes, and the only one it reads.
const VERSION: u32 = 1;

/// What a yes is recorded for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Place {
    /// A repository, by its Git folder: its main folder and every worktree it names.
    Repository(PathBuf),
    /// One folder, by its path without links.
    Folder(PathBuf),
    /// Everything in one folder, now and later, by its path without links.
    Everything(PathBuf),
}

/// The answers couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file couldn't be read.
    #[error("cannot read the folders you trust in {}", .file.display())]
    Read {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file isn't one TJ wrote.
    #[error("{} doesn't list the folders you trust as TJ writes them", .file.display())]
    Parse {
        /// The file.
        file: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Another build of TJ wrote the file, in a layout this one doesn't know.
    #[error("{} is in layout {found}, and this tj reads layout {VERSION}", .file.display())]
    Version {
        /// The file.
        file: PathBuf,
        /// Its layout.
        found: u32,
    },
}

/// An answer couldn't be recorded.
#[derive(Debug, Error)]
pub enum RecordError {
    /// The answers so far couldn't be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file holds paths as text.
    #[error("TJ can't record a folder that isn't Unicode text")]
    Text(#[source] NotUnicodeError),
    /// Another process's change couldn't be waited for.
    #[error("cannot lock {}", .file.display())]
    Lock {
        /// The lock's file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file couldn't be written.
    #[error("cannot write {}", .file.display())]
    Write {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// What every layout of the file says first.
#[derive(Debug, Deserialize)]
struct Layout {
    version: u32,
}

/// The file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    trusted: Vec<Yes>,
}

/// One yes, as the file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Yes {
    kind: Kind,
    /// The repository's Git folder, or the folder.
    path: String,
    /// The folder the question named.
    folder: String,
    answered_at: DateTime<Utc>,
}

/// What a [`Yes`] is for. A `tj` from before a kind refuses the whole file, so adding one needs no new
/// [`VERSION`]: files without it stay readable to both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Repository,
    Folder,
    Everything,
}

impl Yes {
    fn is_for(&self, place: &Place) -> bool {
        let (kind, path) = place.parts();
        self.kind == kind && Path::new(&self.path) == path
    }

    fn place(&self) -> Place {
        let path = PathBuf::from(&self.path);
        match self.kind {
            Kind::Repository => Place::Repository(path),
            Kind::Folder => Place::Folder(path),
            Kind::Everything => Place::Everything(path),
        }
    }
}

impl Place {
    fn parts(&self) -> (Kind, &Path) {
        match self {
            Self::Repository(path) => (Kind::Repository, path),
            Self::Folder(path) => (Kind::Folder, path),
            Self::Everything(path) => (Kind::Everything, path),
        }
    }
}

/// Every yes read from the file at one moment.
#[derive(Debug, Default)]
pub(super) struct Yeses(Vec<Yes>);

impl Yeses {
    /// Whether one is for `place`.
    pub(super) fn hold(&self, place: &Place) -> bool {
        self.0.iter().any(|yes| yes.is_for(place))
    }

    /// What each is for, with the folder its question named.
    pub(super) fn places(&self) -> impl Iterator<Item = (Place, &Path)> {
        self.0
            .iter()
            .map(|yes| (yes.place(), Path::new(&yes.folder)))
    }
}

/// The file of answers.
#[derive(Debug, Clone)]
pub(super) struct Answers {
    file: PathBuf,
}

impl Answers {
    /// The answers in TJ's state folder `state`.
    pub(super) fn new(state: &Path) -> Self {
        Self {
            file: state.join("trust.json"),
        }
    }

    /// Every yes now. There is none before the first.
    pub(super) fn read(&self) -> Result<Yeses, ReadError> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Yeses::default()),
            Err(source) => {
                return Err(ReadError::Read {
                    file: self.file.clone(),
                    source,
                });
            }
        };
        let unreadable = |source| ReadError::Parse {
            file: self.file.clone(),
            source,
        };
        let Layout { version } = serde_json::from_str(&text).map_err(unreadable)?;
        if version != VERSION {
            return Err(ReadError::Version {
                file: self.file.clone(),
                found: version,
            });
        }
        let saved: Saved = serde_json::from_str(&text).map_err(unreadable)?;
        Ok(Yeses(saved.trusted))
    }

    /// Record a yes, given at `at` to a question that named `folder`, for `place`.
    pub(super) fn record(
        &self,
        place: &Place,
        folder: &Path,
        at: DateTime<Utc>,
    ) -> Result<(), RecordError> {
        let (kind, path) = place.parts();
        let yes = Yes {
            kind,
            path: path.text().map_err(RecordError::Text)?.to_owned(),
            folder: folder.text().map_err(RecordError::Text)?.to_owned(),
            answered_at: at,
        };
        self.change(|trusted| {
            trusted.retain(|other| !other.is_for(place));
            trusted.push(yes);
        })
    }

    /// Take back the yes for `place`.
    pub(super) fn forget(&self, place: &Place) -> Result<(), RecordError> {
        self.change(|trusted| trusted.retain(|yes| !yes.is_for(place)))
    }

    /// Replace the file with what `change` makes of it. Changes made at the same time wait for
    /// each other, and a reader sees the file before or after one, never part of it.
    fn change(&self, change: impl FnOnce(&mut Vec<Yes>)) -> Result<(), RecordError> {
        let unwritten = |source| RecordError::Write {
            file: self.file.clone(),
            source,
        };
        if let Some(folder) = self.file.parent() {
            folder.create_private().map_err(unwritten)?;
        }
        let lock = self.file.with_extension("lock");
        let _held = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock)
            .and_then(|held| held.lock().map(|()| held))
            .map_err(|source| RecordError::Lock { file: lock, source })?;
        let Yeses(mut trusted) = self.read()?;
        change(&mut trusted);
        let saved = Saved {
            version: VERSION,
            trusted,
        };
        let text = serde_json::to_string_pretty(&saved).expect("text and a time are valid JSON");
        let mut file = AtomicWriteFile::open(&self.file).map_err(unwritten)?;
        file.write_all(format!("{text}\n").as_bytes())
            .map_err(unwritten)?;
        file.commit().map_err(unwritten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> [Place; 3] {
        // One path, so only the kind tells them apart.
        let path = PathBuf::from("/work/widget/.git");
        [
            Place::Repository(path.clone()),
            Place::Folder(path.clone()),
            Place::Everything(path),
        ]
    }

    #[test]
    fn a_yes_holds_for_its_place_alone_until_it_is_taken_back() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(&state.path().join("tjentic"));
        let [repository, folder, everything] = places();
        let asked = Path::new("/work/widget");
        assert!(!answers.read().unwrap().hold(&repository));

        for _ in 0..2 {
            answers.record(&repository, asked, Utc::now()).unwrap();
        }

        let yeses = answers.read().unwrap();
        assert!(yeses.hold(&repository));
        assert!(!yeses.hold(&folder) && !yeses.hold(&everything));
        assert_eq!(
            yeses.places().collect::<Vec<_>>(),
            [(repository.clone(), asked)]
        );

        answers.forget(&repository).unwrap();

        assert!(!answers.read().unwrap().hold(&repository));
    }

    #[test]
    fn answers_given_at_once_are_all_kept() {
        let state = tempfile::tempdir().unwrap();
        let answers = &Answers::new(state.path());
        let folders: Vec<PathBuf> = (0..8)
            .map(|number| PathBuf::from(format!("/work/{number}")))
            .collect();

        std::thread::scope(|scope| {
            for folder in &folders {
                scope.spawn(move || {
                    let place = Place::Folder(folder.clone());
                    answers.record(&place, folder, Utc::now()).unwrap();
                });
            }
        });

        let yeses = answers.read().unwrap();
        for folder in folders {
            assert!(yeses.hold(&Place::Folder(folder)));
        }
    }

    #[test]
    fn a_file_from_before_a_whole_folder_could_be_trusted_keeps_its_yeses_beside_a_new_one() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(state.path());
        let file = state.path().join("trust.json");
        let earlier = r#"{"version": 1, "trusted": [
            {"kind": "repository", "path": "/work/widget/.git", "folder": "/work/widget",
             "answered_at": "2026-12-24T09:00:00Z"},
            {"kind": "folder", "path": "/tools", "folder": "/tools",
             "answered_at": "2026-12-24T09:00:00Z"}]}"#;
        fs::write(&file, earlier).unwrap();
        let [repository, _, _] = places();
        let everything = Place::Everything("/projects".into());

        answers
            .record(&everything, Path::new("/projects"), Utc::now())
            .unwrap();

        let yeses = answers.read().unwrap();
        for place in [&repository, &Place::Folder("/tools".into()), &everything] {
            assert!(yeses.hold(place), "{place:?}");
        }
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["trusted"][2]["kind"], "everything");
    }

    #[test]
    fn a_file_tj_did_not_write_is_refused_by_name_and_kept() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(state.path());
        let file = state.path().join("trust.json");
        for (text, why) in [
            ("[]", "as TJ writes them"),
            (r#"{"version": 2, "answers": []}"#, "layout 2"),
        ] {
            fs::write(&file, text).unwrap();
            let [place, ..] = places();

            let refused = answers.record(&place, Path::new("/work"), Utc::now());

            let error = refused.unwrap_err().to_string();
            assert!(
                error.contains(why) && error.contains("trust.json"),
                "{error}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }
}
