//! Codex's own installs of the plugins of other marketplaces that the clone's personal layer
//! selects: TJ doesn't pin those, so a session's instructions take their always-on skills from
//! where Codex keeps them, `plugins/cache/<marketplace>/<plugin>/<version>/` in its profile.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use thiserror::Error;

use crate::domain::plugin::Identity;

/// Codex's installs of a plugin couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read Codex's installs of plugins in {}", .path.display())]
pub struct ReadError {
    /// The folder.
    path: PathBuf,
    /// Why.
    #[source]
    source: io::Error,
}

/// The folder Codex installed `plugin` in, in the profile at `home`: the one version Codex
/// keeps, or the newest of several. `None` when Codex hasn't installed it.
pub fn find(home: &Path, plugin: &Identity) -> Result<Option<PathBuf>, ReadError> {
    let folder = home
        .join("plugins")
        .join("cache")
        .join(plugin.marketplace())
        .join(plugin.plugin());
    let unread = |source| ReadError {
        path: folder.clone(),
        source,
    };
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(unread(source)),
    };
    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for entry in entries {
        let entry = entry.map_err(unread)?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let modified = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .map_err(unread)?;
        if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
            newest = Some((modified, path));
        }
    }
    Ok(newest.map(|(_, path)| path))
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    fn notes() -> Identity {
        Identity::parse("notes@journal").unwrap()
    }

    #[test]
    fn a_plugin_codex_hasn_t_installed_has_no_folder() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(find(home.path(), &notes()).unwrap(), None);
    }

    // Windows opens no folder as a file, to date it.
    #[cfg(unix)]
    #[test]
    fn of_several_versions_the_newest_is_the_install() {
        let home = tempfile::tempdir().unwrap();
        let plugin = home.path().join("plugins/cache/journal/notes");
        fs::create_dir_all(plugin.join("1.0.0")).unwrap();
        fs::create_dir_all(plugin.join("1.2.0")).unwrap();
        File::create(plugin.join("stray")).unwrap();
        let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        File::open(plugin.join("1.0.0"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(
            find(home.path(), &notes()).unwrap(),
            Some(plugin.join("1.2.0"))
        );
    }
}
