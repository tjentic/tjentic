//! Claude's memory notes: where it keeps its own without TJ, and the settings that give it TJ's
//! folder to read and never write.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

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

/// The folder where Claude, started without TJ, keeps its notes for the repository whose main
/// worktree, or folder outside Git, is `root`: the one the user settings in `profile` name, or
/// its own in the profile. `None` when there is none. The variable that renames Claude's folder
/// for a project isn't followed.
pub fn own(profile: &Path, root: &Path) -> io::Result<Option<PathBuf>> {
    let settings = SettingsFile(profile.join("settings.json")).value()?;
    if let Some(named) = settings.get(DIRECTORY).and_then(Value::as_str) {
        let folder = match named.strip_prefix("~/") {
            Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
            None => PathBuf::from(named),
        };
        return Ok((folder.is_absolute() && folder.is_dir()).then_some(folder));
    }
    let projects = profile.join("projects");
    let name = project(root);
    let folder = if name.len() > NAME_LIMIT {
        // The hash isn't documented, so the folder is told by the rest, when only one has it.
        let start = format!("{}-", &name[..NAME_LIMIT]);
        let mut found = Vec::new();
        match fs::read_dir(&projects) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if entry.file_name().to_string_lossy().starts_with(&start) {
                        found.push(entry.path());
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        match <[PathBuf; 1]>::try_from(found) {
            Ok([only]) => only,
            Err(_) => return Ok(None),
        }
    } else {
        projects.join(name)
    };
    let folder = folder.join("memory");
    Ok(folder.is_dir().then_some(folder))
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
        let root = PathBuf::from(format!("/{}", "a".repeat(300)));
        let start = format!("-{}", "a".repeat(199));
        let folder = profile.path().join(format!("projects/{start}-x1y2/memory"));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(own(profile.path(), &root).unwrap(), Some(folder));

        fs::create_dir_all(profile.path().join(format!("projects/{start}-z3/memory"))).unwrap();

        assert_eq!(own(profile.path(), &root).unwrap(), None);
    }

    #[test]
    fn a_folder_the_user_s_settings_name_comes_first() {
        let profile = tempfile::tempdir().unwrap();
        let named = profile.path().join("mine");
        fs::create_dir(&named).unwrap();
        fs::write(
            profile.path().join("settings.json"),
            json!({ DIRECTORY: named }).to_string(),
        )
        .unwrap();

        assert_eq!(
            own(profile.path(), Path::new("/a")).unwrap(),
            Some(named)
        );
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
