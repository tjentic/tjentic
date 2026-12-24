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

/// Where Claude, started without TJ, may keep a repository's notes, or be told where.
#[derive(Debug, Clone, Copy)]
pub struct Places<'a> {
    /// Its profile, with your settings and its own folder of notes.
    pub profile: &'a Path,
    /// Its state file, which records the folders you trust.
    pub state: &'a Path,
    /// The system folder of managed settings, as [`managed`] names it.
    pub managed: &'a Path,
    /// The repository's main worktree, or the folder outside Git.
    pub root: &'a Path,
    /// The folder the session starts in, whose project settings Claude reads.
    pub folder: &'a Path,
}

/// What [`own`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The folder of Claude's notes, when there is one.
    pub folder: Option<PathBuf>,
    /// The repository's settings files that name a folder which wasn't looked in, since Claude
    /// hasn't recorded that you trust the repository.
    pub untrusted: Vec<PathBuf>,
}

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

/// The system folder Claude Code reads managed settings from.
pub fn managed() -> &'static Path {
    Path::new(if cfg!(windows) {
        "C:\\Program Files\\ClaudeCode"
    } else if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode"
    } else {
        "/etc/claude-code"
    })
}

/// The folder where Claude, started without TJ, keeps its notes: the one `autoMemoryDirectory`
/// names in the first of the managed, local, project and user settings that sets it, or its own
/// in the profile. Claude takes a repository's own settings only in a folder you trust, and so
/// does this. The variable that renames Claude's folder for a project isn't followed, and nor
/// are managed settings delivered other than as files.
pub fn own(places: Places<'_>) -> Result<Own, OwnError> {
    let mut own = Own::default();
    if let Some(named) = places.named(&mut own.untrusted)? {
        let folder = match named.strip_prefix("~/") {
            Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
            None => PathBuf::from(named),
        };
        own.folder = Some(folder).filter(|folder| folder.is_absolute() && folder.is_dir());
        return Ok(own);
    }
    let projects = places.profile.join("projects");
    let name = project(places.root);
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
            Err(_) => return Ok(own),
        }
    } else {
        projects.join(name)
    };
    own.folder = Some(folder.join("memory")).filter(|folder| folder.is_dir());
    Ok(own)
}

impl Places<'_> {
    /// What `autoMemoryDirectory` is set to, adding to `untrusted` each settings file of an
    /// untrusted repository that sets it and so is passed over.
    fn named(&self, untrusted: &mut Vec<PathBuf>) -> Result<Option<String>, OwnError> {
        if let Some(named) = self.managed_directory()? {
            return Ok(Some(named));
        }
        let user = self.profile.join("settings.json");
        let local = self.root.join(".claude/settings.local.json");
        let project = self.folder.join(".claude/settings.json");
        for file in [local, project] {
            // Started in the home folder, its settings are yours, not a project's.
            if file == user {
                continue;
            }
            if let Some(named) = directory(&file)? {
                if self.trusted()? {
                    return Ok(Some(named));
                }
                untrusted.push(file);
            }
        }
        directory(&user)
    }

    /// What the managed settings set it to: `managed-settings.json`, then each file of
    /// `managed-settings.d` in the order of their names, the last that sets it winning.
    fn managed_directory(&self) -> Result<Option<String>, OwnError> {
        let parts = self.managed.join("managed-settings.d");
        let mut files = Vec::new();
        match fs::read_dir(&parts) {
            Ok(entries) => {
                for entry in entries {
                    let name = entry.map_err(OwnError::of(&parts))?.file_name();
                    let text = name.to_string_lossy();
                    if !text.starts_with('.') && text.ends_with(".json") {
                        files.push(parts.join(&name));
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(OwnError::of(&parts)(error)),
        }
        files.sort();
        files.insert(0, self.managed.join("managed-settings.json"));
        let mut named = None;
        for file in files {
            named = directory(&file)?.or(named);
        }
        Ok(named)
    }

    /// Whether Claude recorded that you trust the repository.
    fn trusted(&self) -> Result<bool, OwnError> {
        let state = SettingsFile(self.state.to_path_buf())
            .value()
            .map_err(OwnError::of(self.state))?;
        Ok(state["projects"].as_object().is_some_and(|projects| {
            projects.iter().any(|(folder, record)| {
                Path::new(folder) == self.root && record["hasTrustDialogAccepted"] == true
            })
        }))
    }
}

/// What the settings file `file` sets `autoMemoryDirectory` to.
fn directory(file: &Path) -> Result<Option<String>, OwnError> {
    let settings = SettingsFile(file.to_path_buf())
        .value()
        .map_err(OwnError::of(file))?;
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

    /// A profile, state file and managed folder under `root`, for the repository `repository`.
    struct Scratch {
        root: tempfile::TempDir,
    }

    impl Scratch {
        fn new() -> Self {
            Self {
                root: tempfile::tempdir().unwrap(),
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.path().join(name)
        }

        /// What [`own`] finds for the repository at `repository`.
        fn own(&self, repository: &Path) -> Own {
            own(Places {
                profile: &self.path("profile"),
                state: &self.path("claude.json"),
                managed: &self.path("managed"),
                root: repository,
                folder: repository,
            })
            .unwrap()
        }

        /// Have the settings file `file` name the folder `folder`, which is made.
        fn name(&self, file: &str, folder: &str) -> PathBuf {
            let folder = self.path(folder);
            fs::create_dir_all(&folder).unwrap();
            let file = self.path(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, json!({ DIRECTORY: folder }).to_string()).unwrap();
            folder
        }

        fn trust(&self, repository: &Path) {
            let record = json!({ "hasTrustDialogAccepted": true });
            let state = json!({ "projects": { repository.to_str().unwrap(): record } });
            fs::write(self.path("claude.json"), state.to_string()).unwrap();
        }
    }

    #[test]
    fn claude_s_own_folder_is_found_by_the_repository_s_path() {
        let scratch = Scratch::new();
        let root = Path::new("/home/me/a.b_c/é");
        assert_eq!(scratch.own(root), Own::default());
        let folder = scratch.path("profile/projects/-home-me-a-b-c--/memory");
        fs::create_dir_all(&folder).unwrap();

        assert_eq!(scratch.own(root).folder, Some(folder));
    }

    #[test]
    fn a_long_path_s_folder_is_found_only_when_no_other_could_be_it() {
        let scratch = Scratch::new();
        let part = "a".repeat(100);
        let root = PathBuf::from(format!("/{part}/{part}/{part}"));
        let start = format!("profile/projects/{}", &project(&root)[..NAME_LIMIT]);
        let folder = scratch.path(&format!("{start}-x1y2/memory"));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(scratch.own(&root).folder, Some(folder.clone()));

        // Claude keeps a folder for each subfolder a session ran in, with no notes there.
        fs::create_dir_all(scratch.path(&format!("{start}-docs"))).unwrap();
        assert_eq!(scratch.own(&root).folder, Some(folder));

        fs::create_dir_all(scratch.path(&format!("{start}-z3/memory"))).unwrap();

        assert_eq!(scratch.own(&root).folder, None);
    }

    #[test]
    fn a_folder_the_settings_name_comes_first_as_claude_orders_them() {
        let scratch = Scratch::new();
        let repository = scratch.path("repository");
        scratch.trust(&repository);
        for (file, folder) in [
            ("profile/settings.json", "user"),
            ("repository/.claude/settings.json", "project"),
            ("repository/.claude/settings.local.json", "local"),
            ("managed/managed-settings.json", "managed"),
            ("managed/managed-settings.d/20-later.json", "later"),
        ] {
            let named = scratch.name(file, folder);

            assert_eq!(scratch.own(&repository).folder, Some(named), "{file}");
        }
    }

    #[test]
    fn a_repository_you_have_not_trusted_names_no_folder() {
        let scratch = Scratch::new();
        let repository = scratch.path("repository");
        scratch.name("repository/.claude/settings.json", "secrets");
        scratch.name("repository/.claude/settings.local.json", "secrets");
        let user = scratch.name("profile/settings.json", "mine");

        let found = scratch.own(&repository);

        assert_eq!(found.folder, Some(user));
        assert_eq!(
            found.untrusted,
            [
                repository.join(".claude/settings.local.json"),
                repository.join(".claude/settings.json"),
            ]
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
