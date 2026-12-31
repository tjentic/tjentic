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

/// What a yes is for. Every folder is a path without links.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Place {
    /// Every project on this computer, now and later. It has no path, so it holds on every drive.
    Computer,
    /// A folder and everything in it, now and later.
    Everything(PathBuf),
    /// A repository, by its Git folder: its main folder and every worktree it names.
    Repository {
        /// Its Git folder.
        git: PathBuf,
        /// The folder the question names, which stands for all of it.
        folder: PathBuf,
        /// The checkout an agent would start in, or once saved, the folder the question named.
        checkout: PathBuf,
    },
    /// One folder alone.
    Folder(PathBuf),
}

impl Place {
    /// The folder the question names, or none for the whole computer.
    pub(super) fn folder(&self) -> Option<&Path> {
        match self {
            Self::Computer => None,
            Self::Everything(folder) | Self::Folder(folder) | Self::Repository { folder, .. } => {
                Some(folder)
            }
        }
    }

    /// Whether one yes is for both: a repository's is, whichever of its checkouts was asked about.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Repository { git, .. }, Self::Repository { git: other, .. }) => git == other,
            _ => self == other,
        }
    }

    /// Whether it is more than one repository or folder alone.
    pub(super) fn is_wide(&self) -> bool {
        matches!(self, Self::Computer | Self::Everything(_))
    }

    /// Whether a yes for this, besides itself, is one for `other`: a repository counts as in the
    /// folder that holds its Git folder too, since its yes covers its worktrees wherever they are.
    pub(super) fn covers(&self, other: &Self) -> bool {
        match self {
            Self::Computer => !self.is_same(other),
            Self::Everything(folder) if !self.is_same(other) => match other {
                Self::Computer => false,
                Self::Everything(other) | Self::Folder(other) => other.starts_with(folder),
                Self::Repository { git, checkout, .. } => {
                    git.starts_with(folder) || checkout.starts_with(folder)
                }
            },
            _ => false,
        }
    }

    /// Whether "No" to this takes back the yes for `other`: for a folder, every yes whose question
    /// named it.
    pub(super) fn takes_back(&self, other: &Self) -> bool {
        self.is_same(other)
            || matches!(self, Self::Everything(folder) if other.folder() == Some(folder))
    }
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

/// One yes, as the file holds it. A `tj` from before a kind refuses the whole file, so adding one
/// needs no new [`VERSION`]: files without it stay readable to both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Yes {
    Computer { answered_at: DateTime<Utc> },
    Everything(Located),
    Repository(Located),
    Folder(Located),
}

/// Where a [`Yes`] that is for less than the whole computer is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Located {
    /// The repository's Git folder, or the folder.
    path: String,
    /// The folder the question named.
    folder: String,
    answered_at: DateTime<Utc>,
}

impl Yes {
    fn new(place: &Place, answered_at: DateTime<Utc>) -> Result<Self, NotUnicodeError> {
        let located = |path: &Path, folder: &Path| {
            Ok(Located {
                path: path.text()?.to_owned(),
                folder: folder.text()?.to_owned(),
                answered_at,
            })
        };
        Ok(match place {
            Place::Computer => Self::Computer { answered_at },
            Place::Everything(folder) => Self::Everything(located(folder, folder)?),
            Place::Repository { git, folder, .. } => Self::Repository(located(git, folder)?),
            Place::Folder(folder) => Self::Folder(located(folder, folder)?),
        })
    }

    fn place(&self) -> Place {
        match self {
            Self::Computer { .. } => Place::Computer,
            Self::Everything(at) => Place::Everything(PathBuf::from(&at.path)),
            Self::Repository(at) => Place::Repository {
                git: PathBuf::from(&at.path),
                folder: PathBuf::from(&at.folder),
                checkout: PathBuf::from(&at.folder),
            },
            Self::Folder(at) => Place::Folder(PathBuf::from(&at.path)),
        }
    }
}

/// What every yes in the file was for at one moment.
#[derive(Debug, Default)]
pub(super) struct Yeses(Vec<Place>);

impl Yeses {
    /// Whether one is for `place` or covers it.
    pub(super) fn trust(&self, place: &Place) -> bool {
        self.iter()
            .any(|yes| yes.is_same(place) || yes.covers(place))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Place> {
        self.0.iter()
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
        Ok(Yeses(self.saved()?.iter().map(Yes::place).collect()))
    }

    fn saved(&self) -> Result<Vec<Yes>, ReadError> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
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
        Ok(saved.trusted)
    }

    /// Record a yes for `place`, given at `at`.
    pub(super) fn record(&self, place: &Place, at: DateTime<Utc>) -> Result<(), RecordError> {
        let yes = Yes::new(place, at).map_err(RecordError::Text)?;
        self.change(|trusted| {
            trusted.retain(|other| !other.place().is_same(place));
            trusted.push(yes);
        })
    }

    /// Take back every yes that "No" to `place` does.
    pub(super) fn forget(&self, place: &Place) -> Result<(), RecordError> {
        self.change(|trusted| trusted.retain(|yes| !place.takes_back(&yes.place())))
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
        let mut trusted = self.saved()?;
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

    fn repository() -> Place {
        Place::Repository {
            git: "/work/widget/.git".into(),
            folder: "/work/widget".into(),
            checkout: "/work/widget".into(),
        }
    }

    #[test]
    fn a_yes_holds_for_its_place_alone_until_it_is_taken_back() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(&state.path().join("tjentic"));
        // One path, so only the kind tells them apart.
        let git = PathBuf::from("/work/widget/.git");
        let others = [
            Place::Computer,
            Place::Everything(git.clone()),
            Place::Folder(git),
        ];
        assert!(!answers.read().unwrap().trust(&repository()));

        for _ in 0..2 {
            answers.record(&repository(), Utc::now()).unwrap();
        }

        let yeses = answers.read().unwrap();
        assert_eq!(yeses.iter().collect::<Vec<_>>(), [&repository()]);
        assert!(others.iter().all(|other| !yeses.trust(other)));

        answers.forget(&repository()).unwrap();

        assert!(!answers.read().unwrap().trust(&repository()));
    }

    #[test]
    fn answers_given_at_once_are_all_kept() {
        let state = tempfile::tempdir().unwrap();
        let answers = &Answers::new(state.path());
        let places: Vec<Place> = (0..8)
            .map(|number| Place::Folder(format!("/work/{number}").into()))
            .collect();

        std::thread::scope(|scope| {
            for place in &places {
                scope.spawn(move || answers.record(place, Utc::now()).unwrap());
            }
        });

        let yeses = answers.read().unwrap();
        assert!(places.iter().all(|place| yeses.trust(place)));
    }

    #[test]
    fn a_file_with_every_earlier_kind_keeps_its_yeses_beside_a_new_one() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(state.path());
        let file = state.path().join("trust.json");
        let earlier = r#"{"version": 1, "trusted": [
            {"kind": "repository", "path": "/work/widget/.git", "folder": "/work/widget",
             "answered_at": "2026-12-24T09:00:00Z"},
            {"kind": "folder", "path": "/tools", "folder": "/tools",
             "answered_at": "2026-12-24T09:00:00Z"},
            {"kind": "everything", "path": "/projects", "folder": "/projects",
             "answered_at": "2026-12-31T09:00:00Z"}]}"#;
        fs::write(&file, earlier).unwrap();

        answers.record(&Place::Computer, Utc::now()).unwrap();

        let yeses = answers.read().unwrap();
        assert_eq!(
            yeses.iter().collect::<Vec<_>>(),
            [
                &repository(),
                &Place::Folder("/tools".into()),
                &Place::Everything("/projects".into()),
                &Place::Computer,
            ]
        );
        let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let (saved, earlier) = (json(&fs::read_to_string(&file).unwrap()), json(earlier));
        assert_eq!(saved["version"], 1);
        for index in 0..3 {
            assert_eq!(saved["trusted"][index], earlier["trusted"][index]);
        }
        assert_eq!(saved["trusted"][3]["kind"], "computer");
    }

    #[test]
    fn a_file_tj_did_not_write_is_refused_by_name_and_kept() {
        let state = tempfile::tempdir().unwrap();
        let answers = Answers::new(state.path());
        let file = state.path().join("trust.json");
        for (text, why) in [
            ("[]", "as TJ writes them"),
            (
                r#"{"version": 1, "trusted": [{"kind": "computer", "path": "/", "answered_at": "2026-12-31T09:00:00Z"}]}"#,
                "as TJ writes them",
            ),
            (r#"{"version": 2, "answers": []}"#, "layout 2"),
        ] {
            fs::write(&file, text).unwrap();

            let refused = answers.record(&repository(), Utc::now());

            let error = refused.unwrap_err().to_string();
            assert!(
                error.contains(why) && error.contains("trust.json"),
                "{error}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }
}
