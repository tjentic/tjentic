//! Each plugin revision's tree on disk, at `<plugin>/<commit>/` in one folder or wherever a
//! client installed it, and the conventions and task skills read from it.

/// The copies of pinned revisions the runtime writes, and what each holds.
pub mod copies;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use thiserror::Error;

use crate::domain::{
    plugin::{Name, NameError, Pin, PinError, Revision},
    standards::Convention,
};

/// The folder holding each revision's tree, at `<plugin>/<commit>/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folder(PathBuf);

/// Why a revision's conventions cannot be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// No tree of the revision is on disk.
    #[error("{revision} is not on disk: there is no folder {}", .path.display())]
    Missing {
        /// The revision.
        revision: Revision,
        /// Where its tree belongs.
        path: PathBuf,
    },
    /// A folder or file of the tree cannot be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The folder or file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A convention's file, or its folder's name, is not UTF-8.
    #[error("{} is not UTF-8", .path.display())]
    NotUtf8 {
        /// The file or folder.
        path: PathBuf,
    },
}

#[ext(ErrorExt)]
impl io::Error {
    /// Nothing is at the path: it is missing, or a file stands where a folder above it belongs.
    fn is_absent(&self) -> bool {
        matches!(
            self.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    }
}

/// A convention's `SKILL.md`: frontmatter for the clients, then the text a session sees.
struct Skill(String);

impl Skill {
    /// The text after the frontmatter, which neither client shows the model. Frontmatter opens
    /// with a first line of `---` and closes at the next such line; a file without a closing
    /// line has none.
    fn text(&self) -> &str {
        if let Some(rest) = self.0.strip_prefix("---\n") {
            let mut end = 0;
            for line in rest.split_inclusive('\n') {
                end += line.len();
                if line.strip_suffix('\n').unwrap_or(line) == "---" {
                    return &rest[end..];
                }
            }
        }
        &self.0
    }
}

impl Folder {
    /// The trees under `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_path_buf())
    }

    /// The conventions of `revision`, read from its tree at `<plugin>/<commit>/`, as
    /// [`Tree::conventions`] reads them.
    pub fn conventions(&self, revision: &Revision) -> Result<Vec<Convention>, ReadError> {
        let path = self
            .0
            .join(revision.plugin().as_str())
            .join(revision.pin().commit().as_str());
        Tree::new(revision.clone(), &path).conventions()
    }
}

/// One revision's tree, wherever it is on disk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tree {
    revision: Revision,
    path: PathBuf,
}

/// The tree holds no one task skill of the name.
#[derive(Debug, Error)]
pub enum TaskError {
    /// The tree can't be read.
    #[error("cannot read {revision}")]
    Read {
        /// The revision.
        revision: Revision,
        /// Why, boxed because a Windows path makes it large.
        #[source]
        source: Box<ReadError>,
    },
    /// The tree holds no skill of the name, or more than one.
    #[error("{revision} holds {found} skills named {name}, not exactly one")]
    Count {
        /// The revision.
        revision: Revision,
        /// The skill's name.
        name: String,
        /// How many it holds.
        found: usize,
    },
}

/// Why text doesn't name a plugin revision's tree.
#[derive(Debug, Error)]
pub enum TreeError {
    /// It isn't `IDENTITY=COMMIT=FOLDER`.
    #[error("expected IDENTITY=COMMIT=FOLDER, such as rust@tjentic=<commit>=<folder>")]
    Shape,
    /// The identity names no plugin TJ reads: one of another marketplace, or none.
    #[error("{identity} is not a plugin TJ reads")]
    Name {
        /// The identity, as given.
        identity: String,
        /// Why.
        #[source]
        source: NameError,
    },
    /// The commit is no pin.
    #[error(transparent)]
    Pin(PinError),
}

impl TreeError {
    /// Whether the text named a plugin of another marketplace, which TJ doesn't read yet.
    pub fn is_other_marketplace(&self) -> bool {
        matches!(
            self,
            Self::Name {
                source: NameError::OtherMarketplace { .. },
                ..
            }
        )
    }
}

impl Tree {
    /// A tree as `IDENTITY=COMMIT=FOLDER` names it, the identity being `<plugin>@tjentic`.
    pub fn parse(text: &str) -> Result<Self, TreeError> {
        let mut parts = text.splitn(3, '=');
        let (Some(identity), Some(commit), Some(folder)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Err(TreeError::Shape);
        };
        let name = Name::parse_qualified(identity).map_err(|source| TreeError::Name {
            identity: identity.to_owned(),
            source,
        })?;
        let pin = Pin::parse(commit).map_err(TreeError::Pin)?;
        Ok(Self::new(Revision::new(name, pin), Path::new(folder)))
    }

    /// `revision`'s files at `path`.
    pub fn new(revision: Revision, path: &Path) -> Self {
        Self {
            revision,
            path: path.to_path_buf(),
        }
    }

    /// The revision it holds.
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// The folder it was named at.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The tree's folder, or why it isn't there.
    fn folder(&self) -> Result<&Path, ReadError> {
        if self.path.is_dir() {
            Ok(&self.path)
        } else {
            Err(ReadError::Missing {
                revision: self.revision.clone(),
                path: self.path.clone(),
            })
        }
    }

    /// The conventions: one for each `skills/conventions/<name>/SKILL.md`, in no order.
    /// Nothing else is read: not its tasks, nothing outside `skills/` and nothing deeper, where
    /// Claude finds no skill. An entry without a `SKILL.md` isn't a convention, and a tree
    /// without `skills/conventions/` has none.
    pub fn conventions(&self) -> Result<Vec<Convention>, ReadError> {
        let folder = self.folder()?.join("skills").join("conventions");
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.is_absent() => return Ok(Vec::new()),
            Err(source) => {
                return Err(ReadError::Read {
                    path: folder,
                    source,
                });
            }
        };
        let mut conventions = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| ReadError::Read {
                path: folder.clone(),
                source,
            })?;
            let Some(skill) = Skill::read(&entry.path().join("SKILL.md"))? else {
                continue;
            };
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ReadError::NotUtf8 { path: entry.path() })?;
            conventions.push(Convention::new(
                self.revision.plugin().clone(),
                name,
                skill.text().to_owned(),
            ));
        }
        Ok(conventions)
    }

    /// The text of the skill `name`, which must be `skills/<group>/<name>/SKILL.md` in exactly
    /// one group, such as `skills/tasks/review/`.
    pub fn task(&self, name: &str) -> Result<String, TaskError> {
        let unread = |source| TaskError::Read {
            revision: self.revision.clone(),
            source: Box::new(source),
        };
        let skills = self.folder().map_err(unread)?.join("skills");
        let groups = match fs::read_dir(&skills) {
            Ok(groups) => groups,
            Err(error) if error.is_absent() => {
                return Err(TaskError::Count {
                    revision: self.revision.clone(),
                    name: name.to_owned(),
                    found: 0,
                });
            }
            Err(source) => {
                return Err(unread(ReadError::Read {
                    path: skills,
                    source,
                }));
            }
        };
        let mut found = Vec::new();
        for group in groups {
            let group = group
                .map_err(|source| {
                    unread(ReadError::Read {
                        path: skills.clone(),
                        source,
                    })
                })?
                .path();
            if let Some(skill) = Skill::read(&group.join(name).join("SKILL.md")).map_err(unread)? {
                found.push(skill.text().to_owned());
            }
        }
        match <[String; 1]>::try_from(found) {
            Ok([text]) => Ok(text),
            Err(found) => Err(TaskError::Count {
                revision: self.revision.clone(),
                name: name.to_owned(),
                found: found.len(),
            }),
        }
    }
}

impl Skill {
    /// The `SKILL.md` at `file`, or `None` when there is no file.
    fn read(file: &Path) -> Result<Option<Self>, ReadError> {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.is_absent() => return Ok(None),
            Err(source) => {
                return Err(ReadError::Read {
                    path: file.to_owned(),
                    source,
                });
            }
        };
        let text = String::from_utf8(bytes).map_err(|_| ReadError::NotUtf8 {
            path: file.to_owned(),
        })?;
        Ok(Some(Self(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::forge::Oid;

    #[test]
    fn a_tree_is_an_identity_a_commit_and_a_folder() {
        let commit = "a".repeat(40);
        let tree = Tree::parse(&format!("dev@tjentic={commit}=/x/y=z")).unwrap();
        assert_eq!(tree.revision().plugin().as_str(), "dev");
        assert_eq!(
            tree.revision().pin().commit(),
            &Oid::parse(&commit).unwrap()
        );
        assert_eq!(tree.path, Path::new("/x/y=z"));
        assert!(
            Tree::parse(&format!("my_tool@team={commit}=/x"))
                .unwrap_err()
                .is_other_marketplace()
        );
        for text in [
            "dev@tjentic",
            &format!("dev@tjentic={commit}"),
            "dev@tjentic=abc=/x",
            &format!("dev={commit}=/x"),
            &format!("Dev@tjentic={commit}=/x"),
        ] {
            let error = Tree::parse(text).unwrap_err();
            assert!(!error.is_other_marketplace(), "{text}");
        }
    }

    fn text(file: &str) -> String {
        Skill(file.to_owned()).text().to_owned()
    }

    #[test]
    fn the_frontmatter_is_left_out() {
        assert_eq!(
            text("---\nname: naming\ndescription: Use when.\n---\n\n# Naming\n"),
            "\n# Naming\n"
        );
    }

    #[test]
    fn text_without_frontmatter_is_kept_whole() {
        for file in [
            "# Naming\n---\nA rule.\n",
            "---\nname: naming\n# Naming, with no closing line\n",
            "--- \nname: naming\n---\n",
        ] {
            assert_eq!(text(file), file);
        }
    }

    #[test]
    fn frontmatter_closes_at_a_line_of_exactly_three_dashes() {
        for (file, after) in [
            ("---\nname: naming\n--- \n---\nA rule.", "A rule."),
            ("---\n---", ""),
        ] {
            assert_eq!(text(file), after, "{file:?}");
        }
    }
}
