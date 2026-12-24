//! Claude's memory notes: where it keeps its own without TJ, and the settings that give it TJ's
//! folder to read and never write.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use thiserror::Error;

use super::SettingsFile;
use crate::{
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

/// A file or folder that says where Claude keeps its notes couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read {}", .path.display())]
pub struct OwnError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

impl OwnError {
    /// What makes the error of reading `path`.
    fn of(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_path_buf();
        |source| Self { path, source }
    }
}

/// Claude's own default folder of notes for the repository at `root`, in its `profile`, when
/// there is one. No setting moves it, and nor does the variable that renames Claude's folder for
/// a project: TJ copies from nowhere else.
pub fn own(profile: &Path, root: &Path) -> Result<Option<PathBuf>, OwnError> {
    let projects = profile.join("projects");
    let name = project(root);
    let folder = if name.len() > NAME_LIMIT {
        // The hash isn't documented, so the folder is told by the rest, when only one of those
        // with it holds notes: Claude keeps another for each subfolder a session ran in.
        let start = format!("{}-", &name[..NAME_LIMIT]);
        let mut found = Vec::new();
        match fs::read_dir(&projects) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.map_err(OwnError::of(&projects))?;
                    if entry.file_name().to_string_lossy().starts_with(&start)
                        && entry.path().join("memory").is_dir()
                    {
                        found.push(entry.path());
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(OwnError::of(&projects)(error)),
        }
        match <[PathBuf; 1]>::try_from(found) {
            Ok([only]) => only,
            Err(_) => return Ok(None),
        }
    } else {
        projects.join(name)
    };
    Ok(Some(folder.join("memory")).filter(|folder| folder.is_dir()))
}

/// The folder your settings in `profile` have Claude keep its notes in, when they name one.
pub fn named(profile: &Path) -> Result<Option<String>, OwnError> {
    let file = profile.join("settings.json");
    let settings = SettingsFile(file.clone())
        .value()
        .map_err(OwnError::of(&file))?;
    Ok(settings
        .get(DIRECTORY)
        .and_then(Value::as_str)
        .map(str::to_owned))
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
pub(super) fn add(settings: &mut Value, notes: &Briefing) -> Result<(), NotUnicodeError> {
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
pub(super) fn pattern(path: &str) -> String {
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
    use super::*;

    #[test]
    fn claude_s_own_folder_is_found_by_the_repository_s_path() {
        let profile = tempfile::tempdir().unwrap();
        let root = Path::new("/home/me/a.b_c/é");
        assert_eq!(own(profile.path(), root).unwrap(), None);
        let folder = profile.path().join("projects/-home-me-a-b-c--/memory");
        fs::create_dir_all(&folder).unwrap();

        assert_eq!(own(profile.path(), root).unwrap(), Some(folder));
    }

    #[test]
    fn a_long_path_s_folder_is_found_only_when_no_other_could_be_it() {
        let profile = tempfile::tempdir().unwrap();
        let part = "a".repeat(100);
        let root = PathBuf::from(format!("/{part}/{part}/{part}"));
        let start = format!("projects/{}", &project(&root)[..NAME_LIMIT]);
        let folder = profile.path().join(format!("{start}-x1y2/memory"));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(own(profile.path(), &root).unwrap(), Some(folder.clone()));

        // Claude keeps a folder for each subfolder a session ran in, with no notes there.
        fs::create_dir_all(profile.path().join(format!("{start}-docs"))).unwrap();
        assert_eq!(own(profile.path(), &root).unwrap(), Some(folder));

        fs::create_dir_all(profile.path().join(format!("{start}-z3/memory"))).unwrap();

        assert_eq!(own(profile.path(), &root).unwrap(), None);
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
