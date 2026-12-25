//! Claude's memory notes: where it keeps its own without TJ, and the settings that give it TJ's
//! folder to read and never write.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use thiserror::Error;

use super::{Kept, KeptError, Uncopied};
use crate::{
    agents::claude::{PROFILE, SettingsFile},
    domain::note::Briefing,
    folders::{NotUnicodeError, PathExt as _},
};

/// Claude's setting for the folder its notes are in.
const DIRECTORY: &str = "autoMemoryDirectory";

/// TJ's tool that saves a note, as Claude names it.
const TOOL: &str = "mcp__tj__write_note";

/// The most UTF-16 units of a repository's path Claude keeps in its folder's name, which it
/// follows with a hash of the path when that is longer.
const NAME_LIMIT: usize = 200;

/// The settings that may name a folder for Claude's notes couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read {}", .path.display())]
pub struct NamedError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// Where Claude keeps its own notes for a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Own {
    /// It keeps none.
    Missing,
    /// In this folder.
    Folder(PathBuf),
    /// The repository's path is too long to tell its folder from another repository's.
    Unknown,
}

/// Claude's own default folder of notes for the repository at `root`, in its `profile`. No
/// setting moves it, and nor does the variable that renames Claude's folder for a project: TJ
/// copies from nowhere else.
pub fn own(profile: &Path, root: &Path) -> Own {
    let name = project(root);
    // Claude ends a longer name with a hash it doesn't document. A clone beside this one may
    // share all that comes before it, so no folder is known to be this repository's.
    if name.len() > NAME_LIMIT {
        return Own::Unknown;
    }
    let folder = profile.join("projects").join(name).join("memory");
    if folder.is_dir() {
        Own::Folder(folder)
    } else {
        Own::Missing
    }
}

/// The folder your settings in `profile` have Claude keep its notes in, when they name one.
pub fn named(profile: &Path) -> Result<Option<String>, NamedError> {
    let file = SettingsFile(profile.join("settings.json"));
    file.memory_directory().map_err(|source| NamedError {
        path: file.0.clone(),
        source,
    })
}

/// The notes Claude keeps in `profile` for the repository at `root`, and what TJ can't copy of
/// them.
pub(crate) fn kept(profile: &Path, root: &Path) -> Result<Kept, KeptError> {
    let named = named(profile).map_err(|source| KeptError::Named {
        product: PROFILE.product,
        source: Box::new(source),
    })?;
    let mut uncopied = Vec::new();
    let folder = match own(profile, root) {
        Own::Folder(folder) => Some(folder),
        Own::Missing => None,
        Own::Unknown => {
            uncopied.push(Uncopied::Unknown {
                within: profile.join("projects"),
            });
            None
        }
    };
    uncopied.extend(named.map(|folder| Uncopied::Named { folder }));
    Ok(Kept {
        product: PROFILE.product,
        folder,
        uncopied,
    })
}

impl SettingsFile {
    /// The folder it has Claude keep its notes in, when it names one.
    fn memory_directory(&self) -> io::Result<Option<String>> {
        let settings = self.value()?;
        Ok(settings
            .get(DIRECTORY)
            .and_then(Value::as_str)
            .map(str::to_owned))
    }
}

/// How Claude names its folder for `root`: a hyphen for each UTF-16 unit but an ASCII letter or
/// digit.
fn project(root: &Path) -> String {
    root.to_string_lossy()
        .encode_utf16()
        .map(|unit| {
            char::from_u32(u32::from(unit))
                .filter(char::is_ascii_alphanumeric)
                .unwrap_or('-')
        })
        .collect()
}

/// Put `notes` in `settings`: Claude loads their index, its file tools and the shell commands it
/// recognises can't change them, and TJ's tool saves one without asking.
pub(crate) fn add(settings: &mut Value, notes: &Briefing) -> Result<(), NotUnicodeError> {
    settings[DIRECTORY] = json!(notes.notes.text()?);
    settings["permissions"] = json!({
        // `Edit` covers every tool that changes a file, `Write` included.
        "deny": [format!("Edit({})", pattern(notes.root.text()?))],
        "allow": [TOOL],
    });
    Ok(())
}

/// The permission pattern for everything in the folder `path`: two slashes mean the whole file
/// system, and a Windows drive is its first folder. Claude 2.1.332 doesn't match a bracket, brace
/// or backslash of a path literally, so each is any one character.
pub(crate) fn pattern(path: &str) -> String {
    let path = match path.split_once(":\\") {
        Some((drive, rest)) if cfg!(windows) => {
            format!("/{}/{}", drive.to_lowercase(), rest.replace('\\', "/"))
        }
        _ => path.to_owned(),
    };
    format!("/{}/**", path.replace(['\\', '[', ']', '{', '}'], "?"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn claude_s_own_folder_is_found_by_the_repository_s_path() {
        let profile = tempfile::tempdir().unwrap();
        let root = Path::new("/home/me/a.b_c/é");
        assert_eq!(own(profile.path(), root), Own::Missing);
        let folder = profile.path().join("projects/-home-me-a-b-c--/memory");
        fs::create_dir_all(&folder).unwrap();

        assert_eq!(own(profile.path(), root), Own::Folder(folder));
    }

    #[test]
    fn a_long_path_s_folder_is_unknown_even_when_only_one_could_be_it() {
        let profile = tempfile::tempdir().unwrap();
        let parent = format!("/{}/{}", "a".repeat(100), "b".repeat(100));
        let neighbour = project(Path::new(&format!("{parent}/acme")));
        let folder = format!("projects/{}-x1y2/memory", &neighbour[..NAME_LIMIT]);
        fs::create_dir_all(profile.path().join(folder)).unwrap();

        let found = own(profile.path(), Path::new(&format!("{parent}/globex")));

        assert_eq!(found, Own::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn a_pattern_covers_a_folder_whatever_its_name_holds() {
        assert_eq!(pattern("/a b/(c)"), "//a b/(c)/**");
        assert_eq!(pattern("/a[b]/{c}\\d"), "//a?b?/?c??d/**");
    }

    #[cfg(windows)]
    #[test]
    fn a_pattern_covers_a_folder_on_its_drive() {
        assert_eq!(pattern("C:\\a\\[b]"), "//c/a/?b?/**");
    }
}
