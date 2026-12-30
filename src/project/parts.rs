//! A repository's parts, and what every change in it needs, as its `.tjentic/config.toml` on
//! the main branch lists them:
//!
//! ```toml
//! parts = ["review", "ci", "items"]   # this repository's parts
//! needs = ["review", "ci"]            # what every change here needs
//! ```
//!
//! They are read from the main branch, as the plugins a repository selects are, so a branch
//! can't loosen its own check.

use serde::Deserialize;
use thiserror::Error;

use crate::{
    domain::{
        forge::Oid,
        part::{self, NameError, Needs, NeedsError, Parts},
    },
    worktree::Worktree,
};

use super::{
    review::FILE,
    settings::{self, File},
};

/// The keys this module reads; the file's other keys belong to other settings.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    parts: Vec<String>,
    #[serde(default)]
    needs: Vec<String>,
}

/// A repository's parts, and the parts every change in it needs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    parts: Parts,
    needs: Needs,
}

/// The repository's parts can't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The settings file can't be read.
    #[error(transparent)]
    File(settings::ReadError),
    /// The file isn't TOML, or `parts` or `needs` isn't a list of names.
    #[error("{FILE} at {at} is not valid settings: `parts` and `needs` are lists of names")]
    Parse {
        /// The branch or commit it was read at.
        at: String,
        /// Why.
        #[source]
        source: Box<toml::de::Error>,
    },
    /// An entry of `parts` isn't a part's name.
    #[error("{FILE} at {at} lists a part TJ can't use")]
    Name {
        /// The branch or commit it was read at.
        at: String,
        /// Why.
        #[source]
        source: NameError,
    },
    /// `needs` names something that isn't one of the parts.
    #[error("{FILE} at {at} says every change needs something that isn't one of its parts")]
    Needs {
        /// The branch or commit it was read at.
        at: String,
        /// Why.
        #[source]
        source: NeedsError,
    },
}

impl Settings {
    /// The parts and needs `worktree`'s repository lists on its main branch, or in the checkout
    /// before the repository has one.
    pub fn read(worktree: &Worktree) -> Result<Self, ReadError> {
        let file = File::on_main(worktree).map_err(ReadError::File)?;
        Self::parse(file.text(), file.place())
    }

    /// The parts and needs `worktree`'s repository lists at `commit`, named `at` in messages,
    /// such as a pull request's base, so a pull request can't change what it is checked
    /// against.
    pub fn read_at(worktree: &Worktree, commit: &Oid, at: &str) -> Result<Self, ReadError> {
        let file = File::at(worktree, commit, at).map_err(ReadError::File)?;
        Self::parse(file.text(), file.place())
    }

    /// The settings `text` lists, read at `at`.
    fn parse(text: &str, at: &str) -> Result<Self, ReadError> {
        let document: Document = toml::from_str(text).map_err(|source| ReadError::Parse {
            at: at.to_owned(),
            source: Box::new(source),
        })?;
        let parts = Parts::new(
            document
                .parts
                .iter()
                .map(|name| part::Name::parse(name))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|source| ReadError::Name {
                    at: at.to_owned(),
                    source,
                })?,
        );
        let needs = if document.needs.is_empty() {
            Needs::none()
        } else {
            parts
                .needs(&document.needs)
                .map_err(|source| ReadError::Needs {
                    at: at.to_owned(),
                    source,
                })?
        };
        Ok(Self { parts, needs })
    }

    /// The repository's parts.
    pub fn parts(&self) -> &Parts {
        &self.parts
    }

    /// The parts every change in the repository needs.
    pub fn needs(&self) -> &Needs {
        &self.needs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_and_needs_are_read_beside_the_other_settings() {
        let settings = Settings::parse(
            "merge = \"agents\"\nparts = [\"review\", \"ci\", \"items\"]\nneeds = [\"review\"]\n\n[review]\ncode = \"a:b\"\n",
            "main",
        )
        .unwrap();
        assert_eq!(settings.parts().names(), ["ci", "items", "review"]);
        assert_eq!(
            settings
                .needs()
                .parts()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["review"]
        );
        assert!(Settings::parse("", "main").unwrap().parts().is_empty());
    }

    #[test]
    fn a_bad_part_or_need_is_refused_naming_the_file() {
        let error = Settings::parse("parts = [\"Review\"]\n", "main").unwrap_err();
        assert!(matches!(error, ReadError::Name { .. }), "{error}");
        assert!(
            error.to_string().contains(".tjentic/config.toml at main"),
            "{error}"
        );
        let error =
            Settings::parse("parts = [\"ci\"]\nneeds = [\"review\"]\n", "main").unwrap_err();
        assert!(matches!(error, ReadError::Needs { .. }), "{error}");
        let error = Settings::parse("parts = \"ci\"\n", "main").unwrap_err();
        assert!(matches!(error, ReadError::Parse { .. }), "{error}");
    }
}
