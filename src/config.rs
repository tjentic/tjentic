//! The user's own `config.toml`: where it is, and its `[lanes]` table, which overrides TJ's
//! default lanes. Only that table is read here.
//! Also how TJ reads any settings file that need not exist.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use serde::Deserialize;
use thiserror::Error;

use crate::domain::{
    client::{self, Client},
    lane::{self, Ladder, Lane, Override, OverrideError},
};

/// The user's `config.toml`, which need not exist.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct File(PathBuf);

/// Why a settings file that is there, or should be, cannot be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file exists and cannot be read.
    #[error("cannot read the file")]
    Io(#[source] io::Error),
    /// There is no file because a file is where a folder above it belongs.
    #[error("{} is a file where a folder belongs", .file.display())]
    NotFolder {
        /// The file in the way.
        file: PathBuf,
    },
    /// The file is missing because it or a folder above it is a symbolic link to nothing.
    #[error("{} is a symbolic link to a missing target", .link.display())]
    Link {
        /// The link whose target is missing.
        link: PathBuf,
    },
}

/// Settings files, which need not exist.
#[ext(PathExt)]
pub(crate) impl Path {
    /// This file's text, or `None` where there is no file. A symbolic link to a missing target,
    /// in place of the file or of any folder above it, and a file in place of such a folder are
    /// refused rather than read as no file.
    fn read_if_present(&self) -> Result<Option<String>, ReadError> {
        match fs::read_to_string(self) {
            Ok(text) => Ok(Some(text)),
            // For a file in place of a folder, Linux says so and Windows that nothing is there.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                if let Some(link) = self
                    .ancestors()
                    .find(|path| path.is_symlink() && !path.exists())
                {
                    return Err(ReadError::Link {
                        link: link.to_owned(),
                    });
                }
                if let Some(file) = self.ancestors().skip(1).find(|path| path.is_file()) {
                    return Err(ReadError::NotFolder {
                        file: file.to_owned(),
                    });
                }
                if error.kind() == io::ErrorKind::NotFound {
                    Ok(None)
                } else {
                    Err(ReadError::Io(error))
                }
            }
            Err(source) => Err(ReadError::Io(source)),
        }
    }
}

/// The text of a settings file or manifest.
#[ext(StrExt)]
pub(crate) impl str {
    /// The text after the byte order mark that some Windows editors start a file with.
    fn without_byte_order_mark(&self) -> &str {
        self.strip_prefix('\u{feff}').unwrap_or(self)
    }
}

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
    /// The file is missing because it or a folder above it is a symbolic link to nothing.
    #[error(
        "cannot read {}: {} is a symbolic link to a missing target",
        .path.display(),
        .link.display()
    )]
    Link {
        /// The settings file.
        path: PathBuf,
        /// The link whose target is missing.
        link: PathBuf,
    },
    /// The file is missing because a file is where a folder above it belongs.
    #[error(
        "cannot read {}: {} is a file where a folder belongs",
        .path.display(),
        .file.display()
    )]
    NotFolder {
        /// The settings file.
        path: PathBuf,
        /// The file in the way.
        file: PathBuf,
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
    /// A table in `[lanes]` is refused.
    #[error("invalid lanes in {}", .path.display())]
    Table {
        /// The settings file.
        path: PathBuf,
        /// Which table, and why.
        #[source]
        source: TableError,
    },
}

/// Why a table in `[lanes]` is refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TableError {
    /// The table names a client TJ doesn't drive.
    #[error("invalid client table")]
    Client(#[source] client::ParseError),
    /// The table names no lane.
    #[error("cannot override a {client} lane")]
    Lane {
        /// The client the table addresses.
        client: Client,
        /// Why the lane's name is refused.
        #[source]
        source: lane::ParseError,
    },
    /// The lane's model or effort is refused.
    #[error("invalid lane table")]
    Override(#[source] OverrideError),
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

impl TryFrom<Document> for Ladder {
    type Error = TableError;

    fn try_from(document: Document) -> Result<Self, TableError> {
        let mut overrides = Vec::new();
        for (name, lanes) in document.lanes {
            // Parsed for each table, so that one holding no lane is checked too.
            let client = Client::parse(&name).map_err(TableError::Client)?;
            for (name, entry) in lanes {
                let lane =
                    Lane::parse(&name).map_err(|source| TableError::Lane { client, source })?;
                overrides.push(
                    Override::parse(client, lane, entry.model.as_deref(), entry.effort)
                        .map_err(TableError::Override)?,
                );
            }
        }
        Ok(Ladder::default().with_overrides(overrides))
    }
}

impl File {
    /// `config.toml` in TJ's settings folder, `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.join("config.toml"))
    }

    /// The default ladder with this file's overrides. A missing file gives the defaults, but a
    /// symbolic link to a missing target in its place, or in place of any folder above it, is
    /// refused, as is a file in place of such a folder.
    pub fn ladder(&self) -> Result<Ladder, LanesError> {
        let text = match self.0.read_if_present() {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(Ladder::default()),
            Err(ReadError::Io(source)) => {
                return Err(LanesError::Read {
                    path: self.0.clone(),
                    source,
                });
            }
            Err(ReadError::Link { link }) => {
                return Err(LanesError::Link {
                    path: self.0.clone(),
                    link,
                });
            }
            Err(ReadError::NotFolder { file }) => {
                return Err(LanesError::NotFolder {
                    path: self.0.clone(),
                    file,
                });
            }
        };
        let document: Document = toml::from_str(&text).map_err(|source| LanesError::Parse {
            path: self.0.clone(),
            source,
        })?;
        Ladder::try_from(document).map_err(|source| LanesError::Table {
            path: self.0.clone(),
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why a `config.toml` holding `text` gives no ladder.
    fn refused(text: &str) -> TableError {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("config.toml"), text).unwrap();
        match File::new(folder.path()).ladder() {
            Err(LanesError::Table { source, .. }) => source,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_unknown_client_is_refused_even_when_its_table_holds_no_lane() {
        assert_eq!(
            refused("[lanes.gemini]\n"),
            TableError::Client(Client::parse("gemini").unwrap_err())
        );
    }

    #[test]
    fn a_refused_table_names_what_failed_and_keeps_the_cause_as_its_source() {
        for (text, message, cause) in [
            (
                "[lanes.gemini]\n",
                "invalid client table",
                Client::parse("gemini").unwrap_err().to_string(),
            ),
            (
                "[lanes.codex.L7]\n",
                "cannot override a codex lane",
                Lane::parse("L7").unwrap_err().to_string(),
            ),
            (
                "[lanes.codex.L3]\nmodel = \"opus\"\n",
                "invalid lane table",
                Override::parse(Client::Codex, Lane::L3, Some("opus"), None)
                    .unwrap_err()
                    .to_string(),
            ),
        ] {
            let error = refused(text);

            assert_eq!(error.to_string(), message);
            let source = std::error::Error::source(&error).map(ToString::to_string);
            assert_eq!(source, Some(cause), "{text}");
        }
    }
}
