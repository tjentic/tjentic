//! The user's own `config.toml`: where it is, and its `[lanes]` table, which overrides TJ's
//! default lanes.

use std::{collections::BTreeMap, ffi::OsString, fs, io, path::PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::domain::{
    client::{self, Client},
    lane::{Ladder, Override, OverrideError},
};

/// The user's `config.toml`, which need not exist.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct File(PathBuf);

/// Neither the settings variable nor the home folder gives an absolute path.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "cannot find your settings folder: set {} to an absolute path",
    File::VARIABLE
)]
pub struct LocateError;

/// Why the user's `config.toml` gives no ladder.
#[derive(Debug, Error)]
pub enum LanesError {
    /// The file exists and cannot be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file is not TOML, or `[lanes]` does not hold tables of `model` and `effort`.
    #[error("cannot parse the lanes in {}", .path.display())]
    Parse {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: toml::de::Error,
    },
    /// A table in `[lanes]` names a client TJ doesn't drive.
    #[error("invalid client in the lanes of {}", .path.display())]
    Client {
        /// The settings file.
        path: PathBuf,
        /// Why the client's name is refused.
        #[source]
        source: client::ParseError,
    },
    /// An override in `[lanes]` is refused.
    #[error("invalid lanes in {}", .path.display())]
    Override {
        /// The settings file.
        path: PathBuf,
        /// Which override, and why.
        #[source]
        source: OverrideError,
    },
}

/// The parts of the file read here. Its other tables belong to other features.
#[derive(Deserialize)]
struct Document {
    /// `[lanes.<client>.<lane>]`, by client name and then lane name.
    #[serde(default)]
    lanes: BTreeMap<String, BTreeMap<String, Entry>>,
}

/// One lane's table: the fields it overrides.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    model: Option<String>,
    effort: Option<String>,
}

impl TryFrom<Document> for Vec<Override> {
    type Error = client::ParseError;

    fn try_from(document: Document) -> Result<Self, client::ParseError> {
        let mut overrides = Vec::new();
        for (name, lanes) in document.lanes {
            // Parsed for each table, so that one holding no lane is checked too.
            let client = Client::parse(&name)?;
            overrides.extend(lanes.into_iter().map(|(lane, entry)| Override {
                client,
                lane,
                model: entry.model,
                effort: entry.effort,
            }));
        }
        Ok(overrides)
    }
}

impl File {
    /// The environment variable that names the folder for the user's settings.
    pub const VARIABLE: &str = if cfg!(windows) {
        "APPDATA"
    } else {
        "XDG_CONFIG_HOME"
    };

    /// `tjentic/config.toml` in the folder that `variable`, the value of [`Self::VARIABLE`],
    /// names, or else in that folder's usual place under `home`. An empty or relative path is
    /// ignored, as the XDG base directory specification asks, so a folder of the current project
    /// is never read as the user's.
    pub fn locate(variable: Option<OsString>, home: Option<PathBuf>) -> Result<Self, LocateError> {
        let folder = variable
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
            .or_else(|| {
                home.filter(|home| home.is_absolute()).map(|home| {
                    if cfg!(windows) {
                        home.join("AppData").join("Roaming")
                    } else {
                        home.join(".config")
                    }
                })
            })
            .ok_or(LocateError)?;
        Ok(Self(folder.join("tjentic").join("config.toml")))
    }

    /// The default ladder with this file's overrides. A missing file gives the defaults.
    pub fn ladder(&self) -> Result<Ladder, LanesError> {
        let text = match fs::read_to_string(&self.0) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Ladder::default()),
            Err(source) => {
                return Err(LanesError::Read {
                    path: self.0.clone(),
                    source,
                });
            }
        };
        let document: Document = toml::from_str(&text).map_err(|source| LanesError::Parse {
            path: self.0.clone(),
            source,
        })?;
        let overrides =
            Vec::<Override>::try_from(document).map_err(|source| LanesError::Client {
                path: self.0.clone(),
                source,
            })?;
        Ladder::default()
            .with_overrides(overrides)
            .map_err(|source| LanesError::Override {
                path: self.0.clone(),
                source,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(name: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" }).join(name)
    }

    #[test]
    fn an_absolute_variable_names_the_settings_folder() {
        let expected = File(absolute("settings").join("tjentic").join("config.toml"));

        for home in [Some(absolute("home")), None] {
            let file = File::locate(Some(absolute("settings").into()), home);

            assert_eq!(file.as_ref(), Ok(&expected));
        }
    }

    #[test]
    fn an_unset_empty_or_relative_variable_gives_the_folder_under_home() {
        let folder = if cfg!(windows) {
            absolute("home").join("AppData").join("Roaming")
        } else {
            absolute("home").join(".config")
        };
        let expected = folder.join("tjentic").join("config.toml");

        for variable in [None, Some(""), Some("relative")] {
            let file = File::locate(variable.map(OsString::from), Some(absolute("home"))).unwrap();

            // As text, because paths that differ only in their separators compare equal.
            assert_eq!(file.0.as_os_str(), expected.as_os_str(), "{variable:?}");
        }
    }

    #[test]
    fn without_an_absolute_variable_or_home_there_is_no_file() {
        for path in [None, Some(""), Some("relative")] {
            let file = File::locate(path.map(OsString::from), path.map(PathBuf::from));

            assert_eq!(file, Err(LocateError), "{path:?}");
        }
        assert!(LocateError.to_string().contains(File::VARIABLE));
    }

    #[test]
    fn an_unknown_client_is_refused_even_when_its_table_holds_no_lane() {
        let document: Document = toml::from_str("[lanes.gemini]\n").unwrap();

        assert_eq!(
            Vec::<Override>::try_from(document),
            Err(Client::parse("gemini").unwrap_err())
        );
    }
}
