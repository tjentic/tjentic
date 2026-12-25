//! A repository's gates: the rules TJ holds its sessions to, each set in the `[gates]` table of
//! the repository's `.tjentic/config.toml`:
//!
//! ```toml
//! [gates]
//! owned-items = "refuse"   # or "warn", the default, or "off"
//! unread-skills = "refuse"
//! ```
//!
//! They are read from the main branch, so a branch can't loosen what it is held to. A new gate is
//! a key of [`Settings`] and a file here of the same name, which finds what breaks the rule and
//! gives it to [`Mode::hold`].

pub mod owned_items;
pub mod unread_skills;

use serde::Deserialize;
use thiserror::Error;

use crate::{
    project::{
        review::FILE,
        settings::{self, File},
    },
    worktree::Worktree,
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
    owned_items: Mode,
    unread_skills: Mode,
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

impl Settings {
    /// The gates `worktree`'s repository sets on its main branch, or in the checkout before it
    /// has one.
    pub fn read(worktree: &Worktree) -> Result<Self, ReadError> {
        let file = File::on_main(worktree).map_err(ReadError::File)?;
        Self::parse(file.text(), file.place())
    }

    fn parse(text: &str, at: &str) -> Result<Self, ReadError> {
        toml::from_str(text)
            .map(|document: Document| document.gates)
            .map_err(|source| ReadError::Parse {
                at: at.to_owned(),
                source: Box::new(source),
            })
    }

    /// Whether a session may take an item another open session owns.
    pub fn owned_items(self) -> Mode {
        self.owned_items
    }

    /// Whether an agent may take a step before it has the skills that cover it.
    pub fn unread_skills(self) -> Mode {
        self.unread_skills
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_warns_until_the_repository_sets_it() {
        let gates = |text| Settings::parse(text, "main").unwrap();
        let mode = |text| gates(text).owned_items();
        assert_eq!(mode("merge = \"agents\"\n"), Mode::Warn);
        assert_eq!(mode("[gates]\n"), Mode::Warn);
        assert_eq!(mode("[gates]\nowned-items = \"refuse\"\n"), Mode::Refuse);
        assert_eq!(mode("[gates]\nowned-items = \"off\"\n"), Mode::Off);
        let one = gates("[gates]\nunread-skills = \"refuse\"\n");
        assert_eq!(
            (one.unread_skills(), one.owned_items()),
            (Mode::Refuse, Mode::Warn)
        );
    }

    #[test]
    fn a_gate_or_mode_there_is_not_is_refused_naming_the_file() {
        for text in [
            "[gates]\nowned-item = \"refuse\"\n",
            "[gates]\nowned-items = \"block\"\n",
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
        assert_eq!(gates.owned_items(), Mode::Refuse);
        assert_eq!(gates.unread_skills(), Mode::Refuse);
    }
}
