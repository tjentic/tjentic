//! Each plugin revision's tree on disk, at `<plugin>/<commit>/` in one folder, and the
//! conventions read from it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use thiserror::Error;

use crate::{
    config::StrExt,
    domain::{plugin::Revision, standards::Convention},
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
    /// A folder or file the conventions are read through is a symbolic link, which could put
    /// any file on the machine in front of the model.
    #[error("{} is a symbolic link: a convention is read only from its own tree", .path.display())]
    Linked {
        /// The link.
        path: PathBuf,
    },
    /// A convention's file, or its folder's name, is not UTF-8.
    #[error("{} is not UTF-8", .path.display())]
    NotUtf8 {
        /// The file or folder.
        path: PathBuf,
    },
    /// A convention's file has no text after its frontmatter, which dev-standards' review
    /// resolver refuses too.
    #[error("{} has no text after its frontmatter", .path.display())]
    Empty {
        /// The file.
        path: PathBuf,
    },
    /// A convention's text, after its frontmatter, holds a NUL byte, which no text does and
    /// dev-standards' review resolver refuses too.
    #[error("{} holds a NUL byte after its frontmatter", .path.display())]
    NulByte {
        /// The file.
        path: PathBuf,
    },
}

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

/// A convention's `SKILL.md`: frontmatter for the clients, then the text a session sees.
struct Skill(String);

impl Skill {
    /// The file's text, without a byte order mark and with Windows line endings made Unix ones.
    fn new(file: &str) -> Self {
        Self(file.without_byte_order_mark().replace("\r\n", "\n"))
    }

    /// The text after the frontmatter, which neither client shows the model. As dev-standards'
    /// review resolver reads it, frontmatter opens with a first line of `---` and closes at the
    /// next such line; a file without a closing line has none.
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

    /// The conventions of `revision`: one for each `skills/conventions/<name>/SKILL.md` in its
    /// tree, in no order. Nothing else is read: not its tasks, nothing outside `skills/` and
    /// nothing deeper, where Claude finds no skill. An entry without a `SKILL.md` isn't a
    /// convention, as neither client loads it as a skill, and a tree without
    /// `skills/conventions/` has none. A symbolic link that a convention would be read through,
    /// from the plugin's folder down to its `SKILL.md`, is refused; the folder of trees may be
    /// reached through one.
    pub fn conventions(&self, revision: &Revision) -> Result<Vec<Convention>, ReadError> {
        let plugin = self.0.join(revision.plugin().as_str());
        let tree = plugin.join(revision.pin().commit().as_str());
        if let Some(link) = [plugin, tree.clone()]
            .into_iter()
            .find(|path| path.is_symlink())
        {
            return Err(ReadError::Linked { path: link });
        }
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
        let skills = tree.join("skills");
        let folder = skills.join("conventions");
        if let Some(link) = [skills, folder.clone()]
            .into_iter()
            .find(|path| path.is_symlink())
        {
            return Err(ReadError::Linked { path: link });
        }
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
            // A linked skill file is refused whatever it leads to, even nothing.
            if file.is_symlink() {
                return Err(ReadError::Linked { path: file });
            }
            // A linked entry is refused only once it may hold a skill file; one that holds none
            // is a stray entry, read through nothing.
            let found = match fs::metadata(&file) {
                Ok(_) => Ok(()),
                Err(error) if error.is_absent() => continue,
                Err(source) => Err(source),
            };
            if entry.path().is_symlink() {
                return Err(ReadError::Linked { path: entry.path() });
            }
            let bytes = found
                .and_then(|()| fs::read(&file))
                .map_err(|source| ReadError::Read {
                    path: file.clone(),
                    source,
                })?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ReadError::NotUtf8 { path: entry.path() })?;
            let text =
                String::from_utf8(bytes).map_err(|_| ReadError::NotUtf8 { path: file.clone() })?;
            let text = Skill::new(&text).text().to_owned();
            if text.trim().is_empty() {
                return Err(ReadError::Empty { path: file });
            }
            if text.contains('\0') {
                return Err(ReadError::NulByte { path: file });
            }
            conventions.push(Convention::new(name, text));
        }
        Ok(conventions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontmatter_is_left_out() {
        let skill = Skill::new("---\nname: naming\ndescription: Use when.\n---\n\n# Naming\n");

        assert_eq!(skill.text(), "\n# Naming\n");
    }

    #[test]
    fn a_byte_order_mark_and_windows_line_endings_are_read_as_text() {
        let skill = Skill::new("\u{feff}---\r\nname: naming\r\n---\r\n# Naming\r\nA rule.\r\n");

        assert_eq!(skill.text(), "# Naming\nA rule.\n");
    }

    #[test]
    fn text_without_frontmatter_is_kept_whole() {
        for file in [
            "# Naming\n---\nA rule.\n",
            "---\nname: naming\n# Naming, with no closing line\n",
            "--- \nname: naming\n---\n",
            "---",
        ] {
            assert_eq!(Skill::new(file).text(), file);
        }
    }

    #[test]
    fn frontmatter_closes_at_a_line_of_exactly_three_dashes() {
        for (file, text) in [
            ("---\nname: naming\n--- \n---\nA rule.", "A rule."),
            ("---\n---", ""),
            ("---\nname: naming\n---", ""),
        ] {
            assert_eq!(Skill::new(file).text(), text, "{file:?}");
        }
    }
}
