use std::{
    env,
    fs::DirBuilder,
    io,
    path::{Path, PathBuf},
};

use easy_ext::ext;

/// TJ's state folder: `$XDG_STATE_HOME/tjentic`, or `~/.local/state/tjentic` when that is unset,
/// and `%LOCALAPPDATA%\tjentic` on Windows. `None` when the home folder isn't known.
#[must_use]
pub fn state() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        folder("LOCALAPPDATA").or_else(|| Some(env::home_dir()?.join("AppData").join("Local")))
    } else {
        folder("XDG_STATE_HOME").or_else(|| Some(env::home_dir()?.join(".local").join("state")))
    };
    Some(base?.join("tjentic"))
}

/// TJ's configuration folder: `$XDG_CONFIG_HOME/tjentic`, or `~/.config/tjentic` when that is
/// unset, and `%APPDATA%\tjentic` on Windows. `None` when the home folder isn't known.
#[must_use]
pub fn config() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        folder("APPDATA").or_else(|| Some(env::home_dir()?.join("AppData").join("Roaming")))
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| Some(env::home_dir()?.join(".config")))
    };
    Some(base?.join("tjentic"))
}

/// The absolute folder the environment variable `name` names, ignoring an empty or relative one
/// as the XDG specification asks.
fn folder(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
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

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::PathExt;

    #[test]
    fn a_new_folder_and_its_new_parents_are_its_owners_alone() {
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
