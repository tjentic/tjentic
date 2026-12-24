use std::{
    borrow::Cow,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::StartError;

/// The monitor plugin for one `tj` program: Claude runs its monitors, `<tj> watch` and `<tj>
/// drift`, beside the session, and shows each notice they print. It names the program that wrote
/// it, so an update never leaves a session watching through a stale one.
pub(super) struct Monitor {
    /// `plugin.json`.
    manifest: String,
    /// `monitors/monitors.json`.
    monitors: String,
}

impl Monitor {
    /// The plugin whose monitors run the program at `tj`.
    pub(super) fn new(tj: &Path) -> Self {
        let program = tj.to_string_lossy();
        // Claude runs a monitor's command in a shell, so the path is one quoted word. Only a NUL
        // can't be quoted, and no path holds one.
        let program = shlex::try_quote(&program).unwrap_or(Cow::Borrowed(&*program));
        let manifest = json!({
            "name": "tj-watch",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Deliver actionable TJ events to their owning session.",
        });
        let monitors = json!([
            {
                "name": "item-watch",
                "command": format!("{program} watch"),
                "description": "TJ item events for this conversation",
            },
            {
                "name": "separate-work",
                "command": format!("{program} drift"),
                "description": "Separate work this conversation started",
            },
        ]);
        Self {
            manifest: manifest.to_string(),
            monitors: monitors.to_string(),
        }
    }

    /// Its folder under `cache`, `monitor/<digest>/`, named by what it holds, written whole the
    /// first time: into a staging folder beside it, then renamed into place, so Claude never
    /// loads a half-written plugin. Two `tj` writing it at once write the same files.
    pub(super) fn write(&self, cache: &Path) -> Result<PathBuf, StartError> {
        let mut digest = Sha256::new();
        digest.update(self.manifest.as_bytes());
        digest.update([0]);
        digest.update(self.monitors.as_bytes());
        // The first 8 bytes, in hex, tell one program's plugin from another's.
        let name = digest
            .finalize()
            .iter()
            .take(8)
            .fold(String::new(), |mut name, byte| {
                // Writing to a `String` can't fail.
                let _ = write!(name, "{byte:02x}");
                name
            });
        let parent = cache.join("monitor");
        let folder = parent.join(&name);
        if folder.join("monitors").join("monitors.json").is_file() {
            return Ok(folder);
        }
        let failed = |source| StartError::Monitor {
            folder: folder.clone(),
            source,
        };
        fs::create_dir_all(&parent).map_err(failed)?;
        let staging = tempfile::Builder::new()
            .prefix(".staging-")
            .tempdir_in(&parent)
            .map_err(failed)?;
        self.fill(staging.path()).map_err(failed)?;
        match fs::rename(staging.path(), &folder) {
            Ok(()) => {
                // Moved into place: nothing is left for the guard to remove.
                let _ = staging.keep();
                Ok(folder)
            }
            // Another `tj` put the same files there first.
            Err(_) if folder.join("monitors").join("monitors.json").is_file() => Ok(folder),
            Err(source) => Err(failed(source)),
        }
    }

    /// Write its files into `folder`.
    fn fill(&self, folder: &Path) -> io::Result<()> {
        let manifest = folder.join(".claude-plugin");
        fs::create_dir(&manifest)?;
        fs::write(manifest.join("plugin.json"), &self.manifest)?;
        let monitors = folder.join("monitors");
        fs::create_dir(&monitors)?;
        fs::write(monitors.join("monitors.json"), &self.monitors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitors_run_the_program_that_wrote_them_as_one_shell_word() {
        let monitor = Monitor::new(Path::new("/opt/my tools/tj"));

        let monitors: serde_json::Value = serde_json::from_str(&monitor.monitors).unwrap();
        let commands: Vec<&serde_json::Value> = monitors
            .as_array()
            .unwrap()
            .iter()
            .map(|monitor| &monitor["command"])
            .collect();
        assert_eq!(
            commands,
            ["'/opt/my tools/tj' watch", "'/opt/my tools/tj' drift"]
        );
    }

    #[test]
    fn a_plugin_is_written_once_and_found_again() {
        let cache = tempfile::tempdir().unwrap();
        let monitor = Monitor::new(Path::new("/usr/bin/tj"));

        let first = monitor.write(cache.path()).unwrap();
        let second = monitor.write(cache.path()).unwrap();

        assert_eq!(first, second);
        assert!(first.join(".claude-plugin").join("plugin.json").is_file());
        assert_eq!(
            fs::read_dir(cache.path().join("monitor")).unwrap().count(),
            1
        );
    }

    #[test]
    fn another_program_gets_a_plugin_of_its_own() {
        let cache = tempfile::tempdir().unwrap();

        let one = Monitor::new(Path::new("/a/tj"))
            .write(cache.path())
            .unwrap();
        let other = Monitor::new(Path::new("/b/tj"))
            .write(cache.path())
            .unwrap();

        assert_ne!(one, other);
    }
}
