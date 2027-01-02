//! A repository's gates: the rules TJ holds its sessions to, each set in the `[gates]` table of
//! the repository's `.tjentic/config.toml`:
//!
//! ```toml
//! [gates.items.ownership]
//! mode = "refuse"   # or "warn", the default of every gate but skills.unread, or "off"
//!
//! [gates.lanes.code]
//! mode = "refuse"
//!
//! [gates.pull-requests.overlap]
//! mode = "refuse"
//!
//! [gates.skills.unread]
//! mode = "warn"     # or "refuse", its default, or "off"
//!
//! [gates.skills.unchecked]
//! mode = "refuse"
//! ```
//!
//! They are read from the main branch, so a branch can't loosen what it is held to. A new gate is
//! a table under its feature in [`Settings`] and a file here that finds what breaks the rule and
//! gives it to [`Mode::hold`].

pub mod items;
pub mod lanes;
pub mod pull_requests;
pub mod skills;

use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    domain::forge::Oid,
    project::{
        review::FILE,
        settings::{self, File},
    },
    worktree::{DiscoverError, Worktree},
};

/// What TJ does when a session breaks a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Stop it, and say what to do instead.
    Refuse,
    /// Let it, and say what it broke.
    #[default]
    Warn,
    /// Let it, and say nothing.
    Off,
}

impl Mode {
    /// The one of the two that lets less through.
    #[must_use]
    pub fn stricter(self, other: Self) -> Self {
        match (self, other) {
            (Self::Refuse, _) | (_, Self::Refuse) => Self::Refuse,
            (Self::Warn, _) | (_, Self::Warn) => Self::Warn,
            (Self::Off, Self::Off) => Self::Off,
        }
    }

    /// Hold a session to the rule it broke: `broken` is the error that stops it, or else the
    /// warning to show it, if any.
    pub fn hold<T>(self, broken: T) -> Result<Option<T>, T> {
        match self {
            Self::Refuse => Err(broken),
            Self::Warn => Ok(Some(broken)),
            Self::Off => Ok(None),
        }
    }
}

/// How a repository sets each gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Settings {
    items: items::Settings,
    lanes: lanes::Settings,
    pull_requests: pull_requests::Settings,
    skills: skills::Settings,
}

/// The settings shared by gates that only need a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Gate {
    mode: Mode,
}

/// The keys this module reads; the file's other keys belong to other settings.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    gates: Settings,
}

/// The repository's gates can't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The settings file can't be read.
    #[error(transparent)]
    File(settings::ReadError),
    /// The file isn't TOML, or its `[gates]` table names a gate or a mode there isn't.
    #[error(
        "{FILE} at {at} has a [gates] table this tj can't use: fix it there, or update tj if a \
         newer one knows it"
    )]
    Parse {
        /// The branch it was read at.
        at: String,
        /// Why.
        #[source]
        source: Box<toml::de::Error>,
    },
}

/// How a repository sets its gates can't be told.
#[derive(Debug, Error)]
pub enum ModeError {
    /// Whether the folder is in a repository, and in which.
    #[error("cannot tell which repository {} is in", folder.display())]
    Worktree {
        /// The folder a session works in.
        folder: PathBuf,
        /// Why.
        #[source]
        source: DiscoverError,
    },
    /// The repository's gates.
    #[error(transparent)]
    Settings(ReadError),
}

/// The gates of the repository `folder` is in. One outside any has none to set them.
fn settings(folder: &Path) -> Result<Settings, ModeError> {
    let worktree = Worktree::discover_if_in_git(folder).map_err(|source| ModeError::Worktree {
        folder: folder.to_path_buf(),
        source,
    })?;
    worktree.map_or(Ok(Settings::default()), |worktree| {
        Settings::read(&worktree).map_err(ModeError::Settings)
    })
}

impl Settings {
    /// The gates `worktree`'s repository sets on its main branch, or in the checkout before it
    /// has one.
    pub fn read(worktree: &Worktree) -> Result<Self, ReadError> {
        let file = File::on_main(worktree).map_err(ReadError::File)?;
        Self::parse(file.text(), file.place())
    }

    /// The gates `commit` sets, which messages name `name`.
    pub fn read_at(worktree: &Worktree, commit: &Oid, name: &str) -> Result<Self, ReadError> {
        let file = File::at(worktree, commit, name).map_err(ReadError::File)?;
        Self::parse(file.text(), file.place())
    }

    /// Whether this `tj` knows every gate and mode the repository of `folder` sets. A repository
    /// or file that can't be read says nothing of that: the gate that reads it says why.
    pub(crate) fn known(folder: &Path) -> bool {
        !matches!(
            settings(folder),
            Err(ModeError::Settings(ReadError::Parse { .. }))
        )
    }

    fn parse(text: &str, at: &str) -> Result<Self, ReadError> {
        toml::from_str(text)
            .map(|document: Document| document.gates)
            .map_err(|source| ReadError::Parse {
                at: at.to_owned(),
                source: Box::new(source),
            })
    }

    /// Whether an item like one already in the tracker may be filed.
    pub fn item_duplicates(self) -> Mode {
        self.items.duplicates.mode
    }

    /// Whether a session may take an item another open session owns.
    pub fn item_ownership(self) -> Mode {
        self.items.ownership.mode
    }

    /// Whether a session whose work was judged for design or review may write code before its
    /// agent judged that.
    pub fn unjudged_code(self) -> Mode {
        self.lanes.code.mode
    }

    /// Whether a pull request that changes the files of an earlier open one may leave out
    /// whether it is stacked on it.
    pub fn pull_request_overlap(self) -> Mode {
        self.pull_requests.overlap.mode
    }

    /// Whether a file may ship that no agent is recorded as having checked against its skills.
    pub fn unchecked_skills(self) -> Mode {
        self.skills.unchecked.mode
    }

    /// Whether an agent may take a step before it has the skills that cover it.
    pub fn unread_skills(self) -> Mode {
        self.skills.unread.mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_warns_until_the_repository_sets_it() {
        let mode = |text| Settings::parse(text, "main").unwrap().item_ownership();
        assert_eq!(mode("merge = \"agents\"\n"), Mode::Warn);
        assert_eq!(mode("[gates]\n"), Mode::Warn);
        assert_eq!(mode("[gates.items]\n"), Mode::Warn);
        assert_eq!(mode("[gates.items.ownership]\n"), Mode::Warn);
        assert_eq!(
            mode("items = \"required\"\n[gates.items]\nownership = { mode = \"warn\" }"),
            Mode::Warn
        );
        assert_eq!(
            mode("[gates.items.ownership]\nmode = \"refuse\"\n"),
            Mode::Refuse
        );
        assert_eq!(mode("[gates.items.ownership]\nmode = \"off\"\n"), Mode::Off);
    }

    #[test]
    fn only_the_gate_on_unread_skills_refuses_until_the_repository_sets_it() {
        let modes = |text| {
            let gates = Settings::parse(text, "main").unwrap();
            (gates.unread_skills(), gates.item_ownership())
        };
        for unset in [
            "",
            "[gates]\n",
            "[gates.skills]\n",
            "[gates.skills.unread]\n",
        ] {
            assert_eq!(modes(unset), (Mode::Refuse, Mode::Warn), "{unset}");
        }
        let warns = "[gates.skills.unread]\nmode = \"warn\"\n";
        assert_eq!(modes(warns), (Mode::Warn, Mode::Warn));
        assert_eq!(Settings::default().unread_skills(), Mode::Refuse);
    }

    #[test]
    fn a_gate_or_mode_there_is_not_is_refused_naming_the_file() {
        for text in [
            "[gates]\nowned-items = \"refuse\"\n",
            "[gates.item.ownership]\nmode = \"refuse\"\n",
            "[gates.items.owner]\nmode = \"refuse\"\n",
            "[gates]\npull_requests = {}\n",
            "[gates.pull-requests.overlaps]\nmode = \"refuse\"\n",
            "[gates.items.ownership]\nmod = \"refuse\"\n",
            "[gates.items.ownership]\nmode = \"block\"\n",
        ] {
            let error = Settings::parse(text, "main").unwrap_err();
            assert!(matches!(error, ReadError::Parse { .. }), "{error}");
            assert!(error.to_string().contains(".tjentic/config.toml at main"));
        }
    }

    /// A pull request that adds a gate this `tj` doesn't know fails here, before it is on main.
    #[test]
    fn this_repository_s_own_gates_are_valid() {
        let text = include_str!("../.tjentic/config.toml");
        let gates = Settings::parse(text, "the checkout").unwrap();
        assert_eq!(gates.item_duplicates(), Mode::Refuse);
        assert_eq!(gates.item_ownership(), Mode::Refuse);
        assert_eq!(gates.pull_request_overlap(), Mode::Refuse);
        assert_eq!(gates.unread_skills(), Mode::Refuse);
        assert_eq!(gates.unjudged_code(), Mode::Refuse);
    }
}
