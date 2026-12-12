//! Codex's own installs of the plugins of other marketplaces that the clone's personal layer
//! selects: TJ doesn't pin those, so a session's instructions take their always-on skills from
//! where Codex keeps them, `plugins/cache/<marketplace>/<plugin>/<version>/` in its profile.

use std::{
    cmp::Ordering,
    fs, io,
    path::{Path, PathBuf},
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

/// The folder Codex loads `plugin` from, in the profile at `home`, as Codex 0.172.0 chooses
/// among the folders under `plugins/cache/<marketplace>/<plugin>/`: one named `local`, or else
/// the name that sorts last, comparing runs of digits as numbers (`1.10.0` after `1.2.0`).
/// `None` when Codex hasn't installed it.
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
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unread)?;
        if entry.path().is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    let chosen = names
        .iter()
        .find(|name| *name == LOCAL)
        .or_else(|| names.iter().max_by(|one, other| by_version(one, other)));
    Ok(chosen.map(|name| folder.join(name)))
}

/// The folder Codex loads ahead of every version.
const LOCAL: &str = "local";

/// `one` against `other` as Codex orders plugin folders: run by run, digits as numbers and
/// anything else as text.
fn by_version(one: &str, other: &str) -> Ordering {
    let runs = |name: &str| {
        let mut runs: Vec<(bool, String)> = Vec::new();
        for character in name.chars() {
            let digit = character.is_ascii_digit();
            match runs.last_mut() {
                Some((kind, run)) if *kind == digit => run.push(character),
                _ => runs.push((digit, character.to_string())),
            }
        }
        runs
    };
    let (one, other) = (runs(one), runs(other));
    for ((one_digit, one_run), (other_digit, other_run)) in one.iter().zip(&other) {
        let order = if *one_digit && *other_digit {
            let (one_run, other_run) = (
                one_run.trim_start_matches('0'),
                other_run.trim_start_matches('0'),
            );
            one_run
                .len()
                .cmp(&other_run.len())
                .then_with(|| one_run.cmp(other_run))
        } else {
            one_run.cmp(other_run)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    one.len().cmp(&other.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes() -> Identity {
        Identity::parse("notes@journal").unwrap()
    }

    /// A profile whose Codex cached `notes` in `folders`.
    fn cached(folders: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let plugin = home.path().join("plugins/cache/journal/notes");
        for folder in folders {
            fs::create_dir_all(plugin.join(folder)).unwrap();
        }
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("stray"), "a file, not a version").unwrap();
        (home, plugin)
    }

    #[test]
    fn a_plugin_codex_hasn_t_installed_has_no_folder() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(find(home.path(), &notes()).unwrap(), None);
    }

    #[test]
    fn codex_s_choice_of_several_folders_is_the_install() {
        // Each as checked against Codex 0.172.0 on 30 Nov 2026.
        for (folders, chosen) in [
            (&["aaa", "zzz"][..], "zzz"),
            (&["1.10.0", "1.2.0"], "1.10.0"),
            (
                &["0000000009-ffffff", "0000000010-000000"],
                "0000000010-000000",
            ),
            (&["10.0.0", "local", "zz-10"], "local"),
        ] {
            let (home, plugin) = cached(folders);
            assert_eq!(
                find(home.path(), &notes()).unwrap(),
                Some(plugin.join(chosen)),
                "{folders:?}"
            );
        }
    }
}
