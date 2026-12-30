//! The user's own `config.toml`: where it is, its `[lanes]` table, which overrides TJ's
//! default lanes, its `[claude]` table, which sets how TJ starts Claude Code, and its
//! `[terminal]` table, which sets how a handoff opens a tab.
//! Also how TJ reads any settings file that need not exist.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use serde::{Deserialize, de::IgnoredAny};
use thiserror::Error;

use crate::{
    domain::{
        client::{self, Client},
        lane::{self, Ladder, Lane, Override, OverrideError},
    },
    terminal::template::{self, Template},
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

/// Failed reads of a path that may hold nothing.
#[ext(ErrorExt)]
pub(crate) impl io::Error {
    /// Nothing is at the path: it is missing, or a file stands where a folder above it belongs.
    fn is_absent(&self) -> bool {
        matches!(
            self.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    }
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
            Err(error) if error.is_absent() => {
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

/// Why the user's `config.toml` gives no `[claude]` settings.
#[derive(Debug, Error)]
pub enum ClaudeError {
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

/// The file as [`File::claude`] reads it. A misspelled table or a key outside its table is
/// refused, so a mode the user asked for is never dropped unsaid.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaudeDocument {
    #[serde(default)]
    claude: Claude,
    /// Another feature's table, which that feature checks.
    #[serde(default, rename = "lanes")]
    _lanes: IgnoredAny,
    #[serde(default, rename = "terminal")]
    _terminal: IgnoredAny,
}

/// The `[claude]` table: how TJ starts Claude Code, for `tj claude`, `tj recover` and a
/// handoff's recipient. A plain `claude` keeps its own settings.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claude {
    /// The permission mode each session opens in, as Claude's `--permission-mode` takes it,
    /// such as `bypassPermissions`. Claude checks the name, so a mode a later Claude adds
    /// needs no change here. `None` keeps Claude's own default.
    pub permission_mode: Option<String>,
}

/// Why the user's `config.toml` gives no `[terminal]` settings.
#[derive(Debug, Error)]
pub enum TerminalError {
    /// The file is there, or should be, and cannot be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: ReadError,
    },
    /// The file is not TOML, or `[terminal]` holds a field TJ doesn't know, no `command`, or one
    /// that isn't a list of words.
    #[error("cannot parse {} for its [terminal] table, which holds command, a list of words; a newer TJ may know a key this one doesn't", .path.display())]
    Parse {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: toml::de::Error,
    },
    /// `command` can't open a tab.
    #[error("invalid terminal.command in {}", .path.display())]
    Command {
        /// The settings file.
        path: PathBuf,
        /// Why.
        #[source]
        source: template::ParseError,
    },
}

/// The file as [`File::terminal`] reads it, refusing a misspelled table as [`ClaudeDocument`]
/// does.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TerminalDocument {
    terminal: Option<TerminalTable>,
    /// Other features' tables, which those features check.
    #[serde(default, rename = "lanes")]
    _lanes: IgnoredAny,
    #[serde(default, rename = "claude")]
    _claude: IgnoredAny,
}

/// The `[terminal]` table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TerminalTable {
    /// The program that opens a tab, and its arguments.
    command: Vec<String>,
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

impl File {
    /// The `[claude]` table, or its defaults where the file or the table is missing. A link
    /// to nothing or a file where a folder belongs is refused, as [`Self::ladder`] refuses it.
    pub fn claude(&self) -> Result<Claude, ClaudeError> {
        let Some(text) = self
            .0
            .read_if_present()
            .map_err(|source| ClaudeError::Read {
                path: self.0.clone(),
                source,
            })?
        else {
            return Ok(Claude::default());
        };
        let document: ClaudeDocument =
            toml::from_str(text.without_byte_order_mark()).map_err(|source| {
                ClaudeError::Parse {
                    path: self.0.clone(),
                    source,
                }
            })?;
        if document
            .claude
            .permission_mode
            .as_deref()
            .is_some_and(|mode| mode.trim().is_empty())
        {
            return Err(ClaudeError::EmptyMode {
                path: self.0.clone(),
            });
        }
        Ok(document.claude)
    }
}

impl File {
    /// Where the file is, or would be.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The `[terminal]` table's command, or `None` where the file or the table is missing. A
    /// link to nothing or a file where a folder belongs is refused, as [`Self::ladder`] refuses
    /// it.
    pub fn terminal(&self) -> Result<Option<Template>, TerminalError> {
        let path = || self.0.clone();
        let Some(text) = self
            .0
            .read_if_present()
            .map_err(|source| TerminalError::Read {
                path: path(),
                source,
            })?
        else {
            return Ok(None);
        };
        let document: TerminalDocument =
            toml::from_str(text.without_byte_order_mark()).map_err(|source| {
                TerminalError::Parse {
                    path: path(),
                    source,
                }
            })?;
        document
            .terminal
            .map(|table| Template::parse(table.command))
            .transpose()
            .map_err(|source| TerminalError::Command {
                path: path(),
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

    /// The `[claude]` table of a `config.toml` holding `text`.
    fn claude(text: &str) -> Result<Claude, ClaudeError> {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("config.toml"), text).unwrap();
        File::new(folder.path()).claude()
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
        assert_eq!(
            File::new(folder.path()).claude().unwrap(),
            Claude::default()
        );
        // Another feature's table doesn't stand in for it.
        assert_eq!(
            claude("[lanes.claude.L3]\neffort = \"high\"\n").unwrap(),
            Claude::default()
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
                matches!(claude(text), Err(ClaudeError::Parse { .. })),
                "{text}"
            );
        }
        assert!(matches!(
            claude("[claude]\npermission_mode = \" \"\n"),
            Err(ClaudeError::EmptyMode { .. })
        ));
    }

    /// The `[terminal]` command of a `config.toml` holding `text`.
    fn terminal(text: &str) -> Result<Option<Template>, TerminalError> {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("config.toml"), text).unwrap();
        File::new(folder.path()).terminal()
    }

    #[test]
    fn the_terminal_table_gives_its_command_and_no_table_gives_none() {
        let words = ["t", "{command}"].map(str::to_owned).to_vec();
        assert_eq!(
            terminal("[terminal]\ncommand = [\"t\", \"{command}\"]\n").unwrap(),
            Some(Template::parse(words).unwrap())
        );
        assert_eq!(terminal("[claude]\n").unwrap(), None);
    }

    #[test]
    fn a_terminal_table_that_can_t_open_a_tab_is_refused() {
        for text in [
            "[terminal]\n",
            "[terminal]\ncommand = \"t {command}\"\n",
            "[Terminal]\ncommand = [\"t\", \"{command}\"]\n",
        ] {
            assert!(
                matches!(terminal(text), Err(TerminalError::Parse { .. })),
                "{text}"
            );
        }
        assert!(matches!(
            terminal("[terminal]\ncommand = [\"t\"]\n"),
            Err(TerminalError::Command {
                source: template::ParseError::NoCommand,
                ..
            })
        ));
    }
}
