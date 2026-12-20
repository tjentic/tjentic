use std::{collections::BTreeSet, fmt};

use thiserror::Error;

/// A part's name, such as `review`: lowercase ASCII letters, digits and `-`, at most
/// [`Name::LIMIT`] characters, and never `none`, which says a work item needs no part.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

/// The text is not a part's name.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NameError {
    /// It is empty, or holds a character a part's name can't.
    #[error("`{0}` is not a part's name: use lowercase letters, digits and `-`")]
    Characters(String),
    /// It is longer than a part's name may be.
    #[error("`{0}` is longer than a part's name may be, {limit} characters", limit = Name::LIMIT)]
    Length(String),
    /// It is the word that says a work item needs no part.
    #[error("`none` can't name a part: it says a work item needs no part")]
    Reserved,
}

impl Name {
    /// The most characters a part's name has, so `needs:PART` and a later `needs:REPO:PART`
    /// fit GitHub's 50-character labels.
    pub const LIMIT: usize = 30;

    /// Accept a part's name.
    pub fn parse(text: &str) -> Result<Self, NameError> {
        if text == Needs::NONE {
            return Err(NameError::Reserved);
        }
        if text.is_empty()
            || !text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(NameError::Characters(text.to_owned()));
        }
        if text.len() > Self::LIMIT {
            return Err(NameError::Length(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One of a repository's parts, such as its review or its CI. Only [`Parts::part`] builds one,
/// so it is always a part the repository lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Part(Name);

impl Part {
    /// The part's name.
    pub fn name(&self) -> &Name {
        &self.0
    }

    /// The part's name as text.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A repository's parts, as its settings list them by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Parts(BTreeSet<Name>);

/// The text is not one of the repository's parts.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LookupError {
    /// It is not a part's name.
    #[error(transparent)]
    Name(NameError),
    /// The repository lists no parts at all.
    #[error(
        "this repository lists no parts: add `parts = [\"...\"]` to .tjentic/config.toml on its main branch"
    )]
    NoneListed,
    /// The repository doesn't list it.
    #[error("`{part}` is not one of this repository's parts: {}", .listed.join(", "))]
    Unlisted {
        /// The part asked for.
        part: String,
        /// The parts the repository lists.
        listed: Vec<String>,
    },
    /// It names another repository's part, which this repository's settings don't name.
    #[error("`{0}` names another repository's part, and this repository names no other repository")]
    Elsewhere(String),
}

/// A list of parts that a work item affects is empty.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a work item affects at least one part")]
pub struct AffectsError;

/// A list of needed parts can't be read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NeedsError {
    /// Nothing was given, though a work item always says what it needs.
    #[error("say which parts the work needs, or `none`")]
    Unstated,
    /// `none` was given beside a part.
    #[error("`none` says the work needs no part, so it can't stand beside one")]
    NoneBeside,
    /// One isn't a part.
    #[error(transparent)]
    Part(LookupError),
}

impl Parts {
    /// The parts named `names`, given once each.
    pub fn new(names: impl IntoIterator<Item = Name>) -> Self {
        Self(names.into_iter().collect())
    }

    /// Whether the repository lists no parts.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each part, by name.
    pub fn iter(&self) -> impl Iterator<Item = Part> + '_ {
        self.0.iter().cloned().map(Part)
    }

    /// The part `text` names, which must be one of these.
    pub fn part(&self, text: &str) -> Result<Part, LookupError> {
        let text = text.trim();
        if text.contains(':') {
            return Err(LookupError::Elsewhere(text.to_owned()));
        }
        let name = Name::parse(text).map_err(LookupError::Name)?;
        if self.0.is_empty() {
            return Err(LookupError::NoneListed);
        }
        if !self.0.contains(&name) {
            return Err(LookupError::Unlisted {
                part: text.to_owned(),
                listed: self.names(),
            });
        }
        Ok(Part(name))
    }

    /// The parts `texts` name, of which there is at least one, marked broken or not.
    pub fn affects<S: AsRef<str>>(&self, texts: &[S], broken: bool) -> Result<Affects, AffectsOf> {
        let parts = texts
            .iter()
            .map(|text| self.part(text.as_ref()))
            .collect::<Result<BTreeSet<_>, _>>()
            .map_err(AffectsOf::Part)?;
        Affects::new(parts, broken).map_err(AffectsOf::Empty)
    }

    /// The parts `texts` name, or none when they are just `none`.
    pub fn needs<S: AsRef<str>>(&self, texts: &[S]) -> Result<Needs, NeedsError> {
        match texts {
            [] => Err(NeedsError::Unstated),
            [only] if only.as_ref().trim() == Needs::NONE => Ok(Needs::none()),
            texts if texts.iter().any(|text| text.as_ref().trim() == Needs::NONE) => {
                Err(NeedsError::NoneBeside)
            }
            texts => texts
                .iter()
                .map(|text| self.part(text.as_ref()))
                .collect::<Result<BTreeSet<_>, _>>()
                .map(Needs)
                .map_err(NeedsError::Part),
        }
    }

    /// Whether `name` is one of these.
    pub fn lists(&self, name: &Name) -> bool {
        self.0.contains(name)
    }

    /// The part `name` names, when it is one of these.
    pub fn named(&self, name: &Name) -> Option<Part> {
        self.lists(name).then(|| Part(name.clone()))
    }

    /// The parts' names, in order.
    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|name| name.as_str().to_owned()).collect()
    }
}

/// The parts a work item affects can't be read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AffectsOf {
    /// One isn't a part.
    #[error(transparent)]
    Part(LookupError),
    /// None was given.
    #[error(transparent)]
    Empty(AffectsError),
}

/// The parts a work item breaks or changes, its blast radius, and whether it says they are
/// broken now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Affects {
    parts: BTreeSet<Part>,
    broken: bool,
}

impl Affects {
    /// `parts`, at least one, marked broken or not.
    pub fn new(parts: BTreeSet<Part>, broken: bool) -> Result<Self, AffectsError> {
        if parts.is_empty() {
            return Err(AffectsError);
        }
        Ok(Self { parts, broken })
    }

    /// The parts, in order.
    pub fn parts(&self) -> &BTreeSet<Part> {
        &self.parts
    }

    /// Whether the work item says its parts are broken now.
    pub fn is_broken(&self) -> bool {
        self.broken
    }
}

/// The parts a work item's work depends on, which may be none.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Needs(BTreeSet<Part>);

impl Needs {
    /// The word that says a work item needs no part.
    pub const NONE: &str = "none";

    /// `parts`, each one of the repository's.
    pub fn new(parts: BTreeSet<Part>) -> Self {
        Self(parts)
    }

    /// No part.
    pub fn none() -> Self {
        Self(BTreeSet::new())
    }

    /// The parts, in order.
    pub fn parts(&self) -> &BTreeSet<Part> {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts::new(["review", "ci", "items"].map(|name| Name::parse(name).unwrap()))
    }

    #[test]
    fn a_parts_name_is_short_lowercase_and_not_none() {
        assert_eq!(Name::parse("review-gate").unwrap().as_str(), "review-gate");
        for text in ["", "Review", "a b", "a_b", "a:b"] {
            assert!(
                matches!(Name::parse(text), Err(NameError::Characters(_))),
                "{text}"
            );
        }
        assert!(matches!(
            Name::parse(&"a".repeat(31)),
            Err(NameError::Length(_))
        ));
        assert!(Name::parse(&"a".repeat(30)).is_ok());
        assert_eq!(Name::parse("none"), Err(NameError::Reserved));
    }

    #[test]
    fn only_a_listed_part_is_a_part() {
        assert_eq!(parts().part(" ci ").unwrap().as_str(), "ci");
        let error = parts().part("pins").unwrap_err();
        assert_eq!(
            error.to_string(),
            "`pins` is not one of this repository's parts: ci, items, review"
        );
        assert!(matches!(
            parts().part("tj:review"),
            Err(LookupError::Elsewhere(_))
        ));
        assert_eq!(Parts::default().part("ci"), Err(LookupError::NoneListed));
    }

    #[test]
    fn a_work_item_affects_at_least_one_part() {
        let affects = parts().affects(&["review", "ci"], true).unwrap();
        assert!(affects.is_broken());
        assert_eq!(affects.parts().len(), 2);
        assert_eq!(
            parts().affects::<&str>(&[], false),
            Err(AffectsOf::Empty(AffectsError))
        );
    }

    #[test]
    fn needs_are_always_stated_and_none_stands_alone() {
        assert!(parts().needs(&["none"]).unwrap().parts().is_empty());
        assert_eq!(parts().needs(&["ci", "ci"]).unwrap().parts().len(), 1);
        assert_eq!(parts().needs::<&str>(&[]), Err(NeedsError::Unstated));
        assert_eq!(parts().needs(&["none", "ci"]), Err(NeedsError::NoneBeside));
        assert!(matches!(
            parts().needs(&["pins"]),
            Err(NeedsError::Part(LookupError::Unlisted { .. }))
        ));
    }
}
