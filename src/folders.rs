use std::{
    env,
    ffi::OsString,
    fs::DirBuilder,
    io,
    path::{Path, PathBuf},
};

use easy_ext::ext;

/// TJ's state folder: `$XDG_STATE_HOME/tjentic`, or `~/.local/state/tjentic` when that is unset,
/// and `%LOCALAPPDATA%\tjentic` on Windows. `None` when no absolute home folder is known.
#[must_use]
pub fn state() -> Option<PathBuf> {
    Environment::current().state()
}

/// TJ's configuration folder: `$XDG_CONFIG_HOME/tjentic`, or `~/.config/tjentic` when that is
/// unset, and `%APPDATA%\tjentic` on Windows. `None` when no absolute home folder is known.
#[must_use]
pub fn config() -> Option<PathBuf> {
    Environment::current().config()
}

/// TJ's cache folder, for disposable data such as its builds: `$XDG_CACHE_HOME/tjentic`, or
/// `~/.cache/tjentic` when that is unset, and `%LOCALAPPDATA%\tjentic\cache` on Windows. `None` when no
/// absolute home folder is known.
#[must_use]
pub fn cache() -> Option<PathBuf> {
    Environment::current().cache()
}

/// Claude Code's profile: `$CLAUDE_CONFIG_DIR`, or `~/.claude`. `None` when no absolute home
/// folder is known.
#[must_use]
pub fn claude() -> Option<PathBuf> {
    Environment::current().claude()
}

/// What decides the folders: the platform, the environment's variables and the home folder.
struct Environment<F> {
    windows: bool,
    variable: F,
    home: Option<PathBuf>,
}

impl Environment<fn(&str) -> Option<OsString>> {
    /// This process's.
    fn current() -> Self {
        Self {
            windows: cfg!(windows),
            variable: |name| env::var_os(name),
            home: env::home_dir(),
        }
    }
}

impl<F: Fn(&str) -> Option<OsString>> Environment<F> {
    fn state(&self) -> Option<PathBuf> {
        let base = if self.windows {
            self.folder("LOCALAPPDATA")
                .or_else(|| Some(self.home()?.join("AppData").join("Local")))
        } else {
            self.folder("XDG_STATE_HOME")
                .or_else(|| Some(self.home()?.join(".local").join("state")))
        };
        Some(base?.join("tjentic"))
    }

    fn config(&self) -> Option<PathBuf> {
        let base = if self.windows {
            self.folder("APPDATA")
                .or_else(|| Some(self.home()?.join("AppData").join("Roaming")))
        } else {
            self.folder("XDG_CONFIG_HOME")
                .or_else(|| Some(self.home()?.join(".config")))
        };
        Some(base?.join("tjentic"))
    }

    fn cache(&self) -> Option<PathBuf> {
        if self.windows {
            Some(self.state()?.join("cache"))
        } else {
            let base = self
                .folder("XDG_CACHE_HOME")
                .or_else(|| Some(self.home()?.join(".cache")));
            Some(base?.join("tjentic"))
        }
    }

    /// Claude Code takes `CLAUDE_CONFIG_DIR` as given, so a relative one is resolved against
    /// the current folder and a leading `~/` against the home folder, as a shell would.
    fn claude(&self) -> Option<PathBuf> {
        match (self.variable)("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty()) {
            Some(value) => {
                let value = PathBuf::from(value);
                match value.strip_prefix("~") {
                    Ok(rest) => Some(self.home()?.join(rest)),
                    Err(_) => std::path::absolute(&value).ok(),
                }
            }
            None => Some(self.home()?.join(".claude")),
        }
    }

    /// The absolute folder the variable `name` names, ignoring an empty or relative one as the
    /// XDG specification asks.
    fn folder(&self, name: &str) -> Option<PathBuf> {
        (self.variable)(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    /// The home folder, when it is absolute: a relative one would name a folder of whatever
    /// project TJ runs in, whose files TJ would then trust as the user's.
    fn home(&self) -> Option<&Path> {
        self.home.as_deref().filter(|home| home.is_absolute())
    }
}

/// Folders TJ creates for its user alone.
#[ext(PathExt)]
pub(crate) impl Path {
    /// Create this folder and any missing parents, on Unix readable only by their owner, since
    /// TJ's state holds sessions, messages and reports. An existing folder keeps its mode.
    fn create_private(&self) -> io::Result<()> {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(
        windows: bool,
        variables: &[(&str, &str)],
        home: &str,
    ) -> Environment<impl Fn(&str) -> Option<OsString>> {
        let variables: Vec<(String, OsString)> = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        Environment {
            windows,
            variable: move |name: &str| {
                variables
                    .iter()
                    .find(|(each, _)| each == name)
                    .map(|(_, value)| value.clone())
            },
            home: Some(PathBuf::from(home)),
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_folders_follow_xdg_and_fall_back_to_the_home_folder() {
        let set = environment(
            false,
            &[
                ("XDG_STATE_HOME", "/state"),
                ("XDG_CONFIG_HOME", "/config"),
                ("XDG_CACHE_HOME", "/cache"),
                ("CLAUDE_CONFIG_DIR", "/claude"),
            ],
            "/home/me",
        );
        assert_eq!(set.state(), Some(PathBuf::from("/state/tjentic")));
        assert_eq!(set.config(), Some(PathBuf::from("/config/tjentic")));
        assert_eq!(set.cache(), Some(PathBuf::from("/cache/tjentic")));
        assert_eq!(set.claude(), Some(PathBuf::from("/claude")));
        // Relative or empty variables count as unset.
        let unset = environment(
            false,
            &[("XDG_STATE_HOME", "state"), ("XDG_CONFIG_HOME", "")],
            "/home/me",
        );
        assert_eq!(
            unset.state(),
            Some(PathBuf::from("/home/me/.local/state/tjentic"))
        );
        assert_eq!(
            unset.config(),
            Some(PathBuf::from("/home/me/.config/tjentic"))
        );
        assert_eq!(
            unset.cache(),
            Some(PathBuf::from("/home/me/.cache/tjentic"))
        );
        assert_eq!(unset.claude(), Some(PathBuf::from("/home/me/.claude")));
        let tilde = environment(
            false,
            &[("CLAUDE_CONFIG_DIR", "~/profiles/work")],
            "/home/me",
        );
        assert_eq!(
            tilde.claude(),
            Some(PathBuf::from("/home/me/profiles/work"))
        );
        let relative = environment(false, &[("CLAUDE_CONFIG_DIR", "work")], "/home/me");
        assert_eq!(
            relative.claude(),
            Some(env::current_dir().unwrap().join("work"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_folders_follow_its_application_data_folders() {
        let set = environment(
            true,
            &[("LOCALAPPDATA", r"C:\Local"), ("APPDATA", r"C:\Roaming")],
            r"C:\Users\me",
        );
        assert_eq!(set.state(), Some(PathBuf::from(r"C:\Local\tjentic")));
        assert_eq!(set.config(), Some(PathBuf::from(r"C:\Roaming\tjentic")));
        assert_eq!(set.cache(), Some(PathBuf::from(r"C:\Local\tjentic\cache")));
        let unset = environment(true, &[], r"C:\Users\me");
        assert_eq!(
            unset.state(),
            Some(PathBuf::from(r"C:\Users\me\AppData\Local\tjentic"))
        );
        assert_eq!(
            unset.config(),
            Some(PathBuf::from(r"C:\Users\me\AppData\Roaming\tjentic"))
        );
    }

    #[test]
    fn a_relative_home_folder_gives_no_folder() {
        let relative = environment(cfg!(windows), &[], "project");
        assert_eq!(relative.state(), None);
        assert_eq!(relative.config(), None);
        assert_eq!(relative.cache(), None);
        assert_eq!(relative.claude(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_folder_and_its_new_parents_are_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("state").join("tjentic");
        folder.create_private().unwrap();
        for path in [folder.as_path(), folder.parent().unwrap()] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", path.display());
        }
        folder.create_private().unwrap();
    }
}
