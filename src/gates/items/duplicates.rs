//! The `[gates.items.duplicates]` gate: an item whose title says much the same as one already in the
//! tracker, open or recently closed, isn't filed until whoever files it says how it differs.
//!
//! It holds whoever files through TJ, a person in their own shell too. It reads titles alone and
//! asks for a close match, since a refused agent may file with the tracker's own command, which
//! skips every check.

use std::{collections::BTreeSet, fmt, sync::LazyLock};

use chrono::{DateTime, TimeDelta, Utc};
use snowball_stemmers_rs::{Algorithm, Stemmer};
use thiserror::Error;

use crate::{
    domain::{
        item::{
            Item,
            ports::{ListError, Listed, Tracker},
        },
        tracker::Reference,
    },
    worktree::Worktree,
};

use crate::gates::{Mode, Settings};

/// How long after it closed an item is still compared.
const RECENT: TimeDelta = TimeDelta::days(14);

/// How a new item differs from one like it, in its filer's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    item: Reference,
    why: String,
}

/// Nothing says how the new item differs.
#[derive(Debug, Error)]
#[error("say how the new item differs from {0}")]
pub struct DifferenceError(Box<Reference>);

impl Difference {
    /// The new item differs from `item` as `why` says.
    pub fn new(item: Reference, why: &str) -> Result<Self, DifferenceError> {
        let why = why.split_whitespace().collect::<Vec<_>>().join(" ");
        if why.is_empty() {
            return Err(DifferenceError(Box::new(item)));
        }
        Ok(Self { item, why })
    }

    /// The item it differs from.
    pub fn item(&self) -> &Reference {
        &self.item
    }

    /// How it differs, on one line.
    pub fn why(&self) -> &str {
        &self.why
    }
}

/// An item in the tracker whose title is like the new item's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alike {
    listed: Listed,
    closed: bool,
}

impl Alike {
    /// The item.
    pub fn item(&self) -> &Reference {
        self.listed.item.reference()
    }
}

impl fmt::Display for Alike {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = if self.closed { "closed" } else { "open" };
        write!(
            f,
            "{} ({:?}, {state})",
            self.listed.item.url().unwrap_or(&self.item().to_string()),
            self.listed.title
        )
    }
}

/// Why a new item may be a duplicate.
#[derive(Debug, Error)]
pub enum Doubt {
    /// These items are like it, and nobody said how it differs from them.
    #[error("this item looks like {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join(" and "))]
    Alike(Vec<Alike>),
    /// The tracker's items couldn't be listed.
    #[error("TJ can't tell whether this item is already filed")]
    Unsearched(#[source] ListError),
}

/// The item may not be filed.
#[derive(Debug, Error)]
pub enum CheckError {
    /// The gate refuses it.
    #[error(transparent)]
    Refused(Doubt),
    /// The gate's settings can't be read, so TJ can't tell whether it may.
    #[error("TJ can't read whether this repository lets a likely duplicate be filed")]
    Settings(#[source] Box<crate::gates::ReadError>),
}

impl Doubt {
    /// Ask the gate `worktree`'s repository sets whether `item` may be filed in `tracker`, by a
    /// filer who says how it `differs` from the items it is like. Returns what to warn of where
    /// the gate only warns.
    pub fn check(
        item: &Item,
        differs: &[Difference],
        tracker: &dyn Tracker,
        worktree: &Worktree,
        now: DateTime<Utc>,
    ) -> Result<Option<Self>, CheckError> {
        let mode = Settings::read(worktree)
            .map_err(|source| CheckError::Settings(Box::new(source)))?
            .item_duplicates();
        // Listing the tracker takes seconds, so a gate that is off doesn't.
        if mode == Mode::Off {
            return Ok(None);
        }
        let doubt = match Self::search(item, differs, tracker, now) {
            Ok(alike) if alike.is_empty() => return Ok(None),
            Ok(alike) => Self::Alike(alike),
            Err(error) => Self::Unsearched(error),
        };
        mode.hold(doubt).map_err(CheckError::Refused)
    }

    /// The items in `tracker` like `item`, but for those it `differs` from.
    fn search(
        item: &Item,
        differs: &[Difference],
        tracker: &dyn Tracker,
        now: DateTime<Utc>,
    ) -> Result<Vec<Alike>, ListError> {
        let words = Words::of(item.title().as_str());
        let open = tracker.open()?;
        let closed = tracker.closed_since(now - RECENT)?;
        Ok(open
            .into_iter()
            .map(|listed| Alike {
                listed,
                closed: false,
            })
            .chain(closed.into_iter().map(|listed| Alike {
                listed,
                closed: true,
            }))
            .filter(|alike| Words::of(&alike.listed.title).are_like(&words))
            .filter(|alike| !differs.iter().any(|named| named.item() == alike.item()))
            .collect())
    }
}

/// What a title says. Titles are read as English; in another language fewer of them match.
#[derive(Debug)]
struct Words {
    /// The words that say what it is about, in order, each cut to its stem, so that "opens" is
    /// "open".
    telling: Vec<String>,
    /// The common words it uses, such as "the" and "on".
    common: BTreeSet<String>,
}

impl Words {
    /// The fewest words two titles share before they are alike. Tried on this repository's 533
    /// items in December 2026: six refuses no item wrongly, and five refuses two.
    const SHARED: usize = 6;

    /// Common words that turn a title into its opposite.
    const OPPOSITES: [(&str, &str); 6] = [
        ("on", "off"),
        ("before", "after"),
        ("above", "below"),
        ("up", "down"),
        ("in", "out"),
        ("over", "under"),
    ];

    fn of(title: &str) -> Self {
        static STEMMER: LazyLock<Stemmer> = LazyLock::new(|| Stemmer::create(Algorithm::English));
        let title = title.to_lowercase().replace('’', "'");
        let (common, telling): (Vec<&str>, Vec<&str>) = title
            .split_whitespace()
            .flat_map(Self::split)
            .partition(|word| stop_words::lookup("en").is_some_and(|common| common.contains(word)));
        Self {
            telling: telling
                .into_iter()
                .map(|word| {
                    if Self::is_name(word) {
                        word.to_owned()
                    } else {
                        STEMMER.stem(word).into_owned()
                    }
                })
                .collect(),
            common: common.into_iter().map(str::to_owned).collect(),
        }
    }

    /// The words in `text`, which holds no space. An address, a version such as `1.1.0`, a file
    /// name and a language such as `c++` or `c#` each stay one word.
    fn split(text: &str) -> Vec<&str> {
        if text.contains("://") {
            return vec![text.trim_end_matches(|c: char| !c.is_alphanumeric())];
        }
        text.split(|c: char| !c.is_alphanumeric() && !"'.+#".contains(c))
            .map(|word| {
                word.trim_start_matches(|c: char| !c.is_alphanumeric())
                    .trim_end_matches(['\'', '.'])
            })
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// Whether `word` names one thing, as a number, version, address or file name does.
    fn is_name(word: &str) -> bool {
        word.contains(|c: char| !c.is_alphabetic() && c != '\'')
    }

    /// Whether two titles say much the same: the same words in the same order, or
    /// [`Self::SHARED`] in common that are at least half of all the words in either.
    fn are_like(&self, other: &Self) -> bool {
        let words = |title: &Self| title.telling.iter().cloned().collect::<BTreeSet<_>>();
        let (one, two) = (words(self), words(other));
        let shared = one.intersection(&two).count();
        let same = !self.telling.is_empty() && self.telling == other.telling;
        let close = shared >= Self::SHARED && shared * 2 >= one.union(&two).count();
        (same || close) && !self.is_told_apart(other)
    }

    /// Whether the titles name different things, such as two stages or versions, or one says the
    /// opposite of the other.
    fn is_told_apart(&self, other: &Self) -> bool {
        let names = |one: &Self, two: &Self| {
            one.telling
                .iter()
                .any(|word| Self::is_name(word) && !two.telling.contains(word))
        };
        let only = |one: &Self, two: &Self, word: &str| {
            one.common.contains(word) && !two.common.contains(word)
        };
        (names(self, other) && names(other, self))
            || self.is_negated() != other.is_negated()
            || Self::OPPOSITES.iter().any(|(this, that)| {
                (only(self, other, this) && only(other, self, that))
                    || (only(self, other, that) && only(other, self, this))
            })
    }

    fn is_negated(&self) -> bool {
        self.common.iter().chain(&self.telling).any(|word| {
            ["no", "nor", "not", "never"].contains(&word.as_str()) || word.ends_with("n't")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first six pairs are titles of this repository's own items.
    #[test]
    fn titles_are_alike_only_when_they_say_much_the_same() {
        for (one, other, alike) in [
            (
                "tj handoff opens the recipient's tab on Linux, macOS and Windows, not only in \
                 Kitty",
                "tj handoff: open the recipient's tab in any terminal, not only Kitty",
                true,
            ),
            (
                "Core step 2g: process groups and the terminal",
                "Core step 2g: process groups and the terminal",
                true,
            ),
            (
                "Port the C++ standards from plugin-template",
                "Port the Tauri standards from plugin-template",
                false,
            ),
            (
                "Decide how TJ gets Codex's wire types",
                "Decide how TJ gets Claude's wire types",
                false,
            ),
            (
                "tj review reviews a closed or merged pull request",
                "No pull request merges without a TJ review of its exact head",
                false,
            ),
            (
                "Stage 4's non-blocking review findings",
                "Stage 1's non-blocking review findings",
                false,
            ),
            ("Fix the login", "Fixing login", true),
            ("Turn notifications on", "Turn notifications off", false),
            ("Reviews merge", "Reviews don't merge", false),
            (
                "Move items from GitHub to Azure",
                "Move items from Azure to GitHub",
                false,
            ),
            ("Port the C++ standards", "Port the C# standards", false),
            ("Release 1.1.0", "Release 1.0.1", false),
            (
                "Update the Rust crate zbus in the desktop package to 5.1.0",
                "Update the Rust crate zbus in the desktop package to 5.1.1.",
                false,
            ),
            (
                "Review https://example.com/1",
                "Review https://example.com/2",
                false,
            ),
            (
                "Update the Rust crate zbus in the desktop package to v6",
                "Update the Rust crate zbus in the desktop package to v7",
                false,
            ),
        ] {
            assert_eq!(
                Words::of(one).are_like(&Words::of(other)),
                alike,
                "{one:?} and {other:?}"
            );
        }
    }
}
