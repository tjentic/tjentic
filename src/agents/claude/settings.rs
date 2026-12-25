//! The `[claude]` table of the user's `config.toml`: how TJ starts Claude Code.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::config::{File, FileTableError, ReadError};

/// How TJ starts Claude Code, for `tj claude`, `tj recover` and a handoff's recipient. A plain
/// `claude` keeps its own settings.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The permission mode each session opens in, as Claude's `--permission-mode` takes it,
    /// such as `bypassPermissions`. Claude checks the name, so a mode a later Claude adds
    /// needs no change here. `None` keeps Claude's own default.
    pub permission_mode: Option<String>,
}

/// Why the user's `config.toml` gives no `[claude]` settings.
#[derive(Debug, Error)]
pub enum LoadError {
    /// The file is there, or should be, and cannot be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: ReadError,
    },
    /// The file is not TOML, or it holds a table, or `[claude]` a key, that TJ doesn't know, or
    /// a value of the wrong kind.
    #[error("cannot parse {} for its [claude] table; a newer TJ may know a key this one doesn't", .path.display())]
    Parse {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: toml::de::Error,
    },
    /// `permission_mode` is empty.
    #[error("claude.permission_mode in {} is empty: give a mode, such as plan, or remove the key", .path.display())]
    EmptyMode {
        /// The settings file.
        path: PathBuf,
    },
}

impl Settings {
    /// The table of `config.toml` in TJ's settings folder, `folder`, or its defaults where the
    /// file or the table is missing.
    pub fn read(folder: &Path) -> Result<Self, LoadError> {
        let file = File::new(folder);
        let path = || file.path().to_path_buf();
        let settings: Self = file
            .table("claude")
            .map_err(|error| match error {
                FileTableError::Read(source) => LoadError::Read {
                    path: path(),
                    source,
                },
                FileTableError::Parse(source) => LoadError::Parse {
                    path: path(),
                    source,
                },
            })?
            .unwrap_or_default();
        if settings
            .permission_mode
            .as_deref()
            .is_some_and(|mode| mode.trim().is_empty())
        {
            return Err(LoadError::EmptyMode { path: path() });
        }
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// The `[claude]` table of a `config.toml` holding `text`.
    fn claude(text: &str) -> Result<Settings, LoadError> {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("config.toml"), text).unwrap();
        Settings::read(folder.path())
    }

    #[test]
    fn the_claude_table_gives_its_permission_mode() {
        let table = claude("[claude]\npermission_mode = \"bypassPermissions\"\n").unwrap();

        assert_eq!(table.permission_mode.as_deref(), Some("bypassPermissions"));
        // Some Windows editors start a file with a byte order mark.
        assert_eq!(
            claude("\u{feff}[claude]\npermission_mode = \"bypassPermissions\"\n").unwrap(),
            table
        );
    }

    #[test]
    fn no_file_or_no_claude_table_keeps_claude_s_own_mode() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Settings::read(folder.path()).unwrap(), Settings::default());
        // Another feature's table doesn't stand in for it.
        assert_eq!(
            claude("[lanes.claude.L3]\neffort = \"high\"\n").unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn an_unknown_field_or_an_empty_mode_is_refused() {
        for text in [
            "[claude]\npermissions = \"bypassPermissions\"\n",
            "[Claude]\npermission_mode = \"plan\"\n",
            "permission_mode = \"plan\"\n",
        ] {
            assert!(
                matches!(claude(text), Err(LoadError::Parse { .. })),
                "{text}"
            );
        }
        assert!(matches!(
            claude("[claude]\npermission_mode = \" \"\n"),
            Err(LoadError::EmptyMode { .. })
        ));
    }
}
