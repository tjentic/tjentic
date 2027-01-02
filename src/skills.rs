//! Which skills some work needs, and which of them an agent has: the one place that decides
//! either, for every way TJ holds an agent to its skills. It knows of no client, hook or gate, and
//! nothing of what a skill is about.

/// Which skills an agent has.
pub mod held;

use crate::domain::standards::coverage::{Listed, Reason, Work};

/// The skills a session selected that aren't always on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selected(Vec<Listed>);

/// A skill some work needs, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need<'a> {
    /// The skill.
    pub skill: &'a Listed,
    /// What of its keys the work matches.
    pub by: Vec<Reason<'a>>,
}

impl Selected {
    /// The skills `skills`.
    pub fn new(skills: Vec<Listed>) -> Self {
        Self(skills)
    }

    /// Each of them.
    pub fn iter(&self) -> impl Iterator<Item = &Listed> {
        self.0.iter()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Those of them that `work` needs.
    pub fn needed<'a>(&'a self, work: &Work<'a>) -> Vec<Need<'a>> {
        self.iter()
            .map(|skill| Need {
                skill,
                by: skill.coverage().covered(work),
            })
            .filter(|need| !need.by.is_empty())
            .collect()
    }

    /// Whether one of them is needed for the file at `path` only while that is new.
    pub fn asks_if_new(&self, path: &str) -> bool {
        self.iter().any(|skill| skill.coverage().asks_if_new(path))
    }

    /// Whether one of them is needed for the file at `path` when some text is added to it.
    pub fn asks_for_text(&self, path: &str) -> bool {
        let mut texts = self.iter().flat_map(|skill| skill.coverage().texts(path));
        texts.next().is_some()
    }

    /// Those an agent that lost their text may never be given by a later step.
    pub fn lost(&self) -> impl Iterator<Item = &Listed> {
        self.iter().filter(|skill| !skill.coverage().returns())
    }

    /// Those a message can bring.
    pub fn heard(&self) -> impl Iterator<Item = &Listed> {
        self.iter().filter(|skill| skill.coverage().hears())
    }

    /// Those that `keep`s.
    pub(crate) fn only(&self, keep: impl Fn(&Listed) -> bool) -> Self {
        Self(self.iter().filter(|skill| keep(skill)).cloned().collect())
    }
}
