//! Each plugin revision's tree on disk, at `<plugin>/<commit>/` in one folder, and the
//! conventions read from it. Step 2h downloads the trees; until then they are read as found.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use thiserror::Error;

use crate::domain::{plugin::Revision, standards::Convention};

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

/// Errors of reading a path in a tree.
#[ext(ErrorExt)]
impl io::Error {
    /// Nothing is at the path: it or a folder above it is missing, or a file stands where that
    /// folder belongs. Linux tells the two apart, and Windows reports both as missing.
    fn is_absent(&self) -> bool {
        matches!(
            self.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    }
}

impl Folder {
    /// The trees under `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_path_buf())
    }

    /// The conventions of `revision`: one for each `skills/conventions/<name>/SKILL.md` in its
    /// tree, in no order. Nothing else is read: not its tasks, nothing outside `skills/` and
    /// nothing deeper, where Claude finds no skill. An entry without a `SKILL.md` isn't a
    /// convention, as neither client loads it as a skill, and a tree without
    /// `skills/conventions/` has none.
    pub fn conventions(&self, revision: &Revision) -> Result<Vec<Convention>, ReadError> {
        let tree = self
            .0
            .join(revision.plugin().as_str())
            .join(revision.pin().commit().as_str());
        match fs::metadata(&tree) {
            Ok(metadata) if metadata.is_dir() => {}
            Err(source) if !source.is_absent() => {
                return Err(ReadError::Read { path: tree, source });
            }
            _ => {
                return Err(ReadError::Missing {
                    revision: revision.clone(),
                    path: tree,
                });
            }
        }
        let folder = tree.join("skills").join("conventions");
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
            let file = entry.path().join("SKILL.md");
            let bytes = match fs::read(&file) {
                Ok(bytes) => bytes,
                Err(error) if error.is_absent() => continue,
                Err(source) => return Err(ReadError::Read { path: file, source }),
            };
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ReadError::NotUtf8 { path: entry.path() })?;
            let text = String::from_utf8(bytes).map_err(|_| ReadError::NotUtf8 { path: file })?;
            conventions.push(Convention::new(revision.plugin().clone(), name, text));
        }
        Ok(conventions)
    }
}
