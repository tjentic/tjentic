//! Which folders Codex's own settings trust. TJ only reads them: it never writes Codex's
//! `config.toml`, and keeps the answers it asked for in its own store
//! ([R14](../../../designs/rust-only/design.md#3-decisions)).

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use super::settings::Trust;

/// Codex's settings couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file couldn't be read.
    #[error("cannot read {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file isn't Codex's settings.
    #[error("cannot read {} as Codex's settings", path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// Why.
        source: Box<toml::de::Error>,
    },
}

/// The part of Codex's `config.toml` that records trust.
#[derive(Debug, Default, Deserialize)]
struct Settings {
    #[serde(default)]
    projects: BTreeMap<PathBuf, Project>,
}

/// One folder's record.
#[derive(Debug, Deserialize)]
struct Project {
    #[serde(default)]
    trust_level: Option<String>,
}

/// What Codex's settings in the profile `codex_home` say of the first of `candidates` they
/// record: Codex takes the nearest record, the folder, then its worktree's root, then the
/// repository's main worktree. `None` when none is recorded. A record other than `trusted`
/// doesn't trust.
pub fn recorded(codex_home: &Path, candidates: &[PathBuf]) -> Result<Option<Trust>, ReadError> {
    let path = codex_home.join("config.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ReadError::Read { path, source }),
    };
    let settings: Settings = toml::from_str(&text).map_err(|source| ReadError::Parse {
        path: path.clone(),
        source: Box::new(source),
    })?;
    let levels: BTreeMap<PathBuf, Trust> = settings
        .projects
        .into_iter()
        .filter_map(|(folder, project)| {
            let trust = match project.trust_level?.as_str() {
                "trusted" => Trust::Trusted,
                _ => Trust::Untrusted,
            };
            Some((resolved(&folder), trust))
        })
        .collect();
    Ok(candidates
        .iter()
        .find_map(|candidate| levels.get(&resolved(candidate)).copied()))
}

/// `folder` with its links resolved, or as given when it can't be.
fn resolved(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// A profile whose settings record `levels`, each a folder under it and its level, and the
    /// folder, its worktree's root and the main worktree, in that order.
    fn profile(levels: &[(&str, &str)]) -> (TempDir, Vec<PathBuf>) {
        let root = TempDir::new().unwrap();
        let folder = |name: &str| root.path().join(name);
        for name in ["main", "branch", "branch/sub"] {
            fs::create_dir_all(folder(name)).unwrap();
        }
        let text: String = levels
            .iter()
            .map(|(name, level)| {
                let key = toml::Value::from(folder(name).to_str().unwrap());
                [
                    "[projects.",
                    &key.to_string(),
                    "]\ntrust_level = \"",
                    level,
                    "\"\n",
                ]
                .concat()
            })
            .collect();
        fs::write(root.path().join("config.toml"), text).unwrap();
        let candidates = vec![folder("branch/sub"), folder("branch"), folder("main")];
        (root, candidates)
    }

    #[test]
    fn the_nearest_record_decides() {
        for (levels, expected) in [
            (vec![], None),
            (vec![("main", "trusted")], Some(Trust::Trusted)),
            (vec![("main", "untrusted")], Some(Trust::Untrusted)),
            (vec![("branch", "trusted")], Some(Trust::Trusted)),
            (
                vec![("main", "trusted"), ("branch", "untrusted")],
                Some(Trust::Untrusted),
            ),
            (
                vec![("main", "untrusted"), ("branch", "trusted")],
                Some(Trust::Trusted),
            ),
            (
                vec![("branch", "untrusted"), ("branch/sub", "trusted")],
                Some(Trust::Trusted),
            ),
        ] {
            let (root, candidates) = profile(&levels);

            assert_eq!(
                recorded(root.path(), &candidates).unwrap(),
                expected,
                "{levels:?}"
            );
        }
    }

    #[test]
    fn a_profile_without_settings_records_nothing() {
        let root = TempDir::new().unwrap();

        assert_eq!(
            recorded(root.path(), &[root.path().to_path_buf()]).unwrap(),
            None
        );
    }

    #[test]
    fn settings_that_are_not_toml_are_refused_naming_the_file() {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join("config.toml"), "projects = [").unwrap();

        let error = recorded(root.path(), &[root.path().to_path_buf()]).unwrap_err();

        assert!(error.to_string().contains("config.toml"), "{error}");
    }
}
