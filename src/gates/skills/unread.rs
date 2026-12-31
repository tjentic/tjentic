//! The `[gates.skills.unread]` gate: an agent doesn't take a step that a selected skill covers before it
//! has that skill's text.
//!
//! TJ's hook asks it before each call that may write a file or run a command, as
//! [`agents::hook`](crate::agents::hook) says.

use std::{fmt, path::Path};

use crate::{
    domain::standards::{coverage::Covered, step::Step},
    escape::StrExt as _,
    gates::{Mode, ModeError, Settings, settings},
};

/// How many of the files a skill covers are named, since a commit can hold hundreds.
const NAMED: usize = 5;

/// The skills that cover a step and that its agent hasn't had, each with what it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread<'a>(Vec<(&'a Covered, Vec<&'a str>)>);

impl<'a> Unread<'a> {
    /// Those of `skills` that cover some of `step`, but for each the agent `had`; `None` when
    /// there are none.
    pub fn find(
        skills: &'a [Covered],
        step: &'a Step,
        had: impl Fn(&Covered) -> bool,
    ) -> Option<Self> {
        let unread: Vec<_> = skills
            .iter()
            .filter(|skill| !had(skill))
            .map(|skill| (skill, skill.coverage().covered(step)))
            .filter(|(_, covered)| !covered.is_empty())
            .collect();
        (!unread.is_empty()).then_some(Self(unread))
    }

    /// The skills.
    pub fn skills(&self) -> impl Iterator<Item = &'a Covered> {
        self.0.iter().map(|(skill, _)| *skill)
    }

    /// Only those that `keep`s, or `None` when it keeps none.
    pub fn only(mut self, mut keep: impl FnMut(&'a Covered) -> bool) -> Option<Self> {
        self.0.retain(|(skill, _)| keep(skill));
        (!self.0.is_empty()).then_some(self)
    }

    /// Hold the step to the gate as the repository `launched` is in sets it: the refusal, or
    /// else the warning, if any. Where TJ can't tell how it is set, it warns, and says why it
    /// can't.
    pub fn hold(
        self,
        launched: &Path,
    ) -> (Result<Option<Warning<'a>>, Refusal<'a>>, Option<ModeError>) {
        let (mode, failure) = match settings(launched) {
            Ok(settings) => (Settings::unread_skills(settings), None),
            Err(error) => (Mode::Warn, Some(error)),
        };
        let held = mode
            .hold(self)
            .map(|broken| broken.map(Warning))
            .map_err(Refusal);
        (held, failure)
    }
}

impl fmt::Display for Unread<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (skill, covered) in &self.0 {
            let (named, rest) = covered.split_at(covered.len().min(NAMED));
            // Whoever put a file on the branch chose its name, which may hold line breaks.
            let named: Vec<String> = named.iter().map(|name| name.visible()).collect();
            write!(f, "\n- {skill} covers {}", named.join(", "))?;
            if !rest.is_empty() {
                write!(f, " and {} more", rest.len())?;
            }
        }
        Ok(())
    }
}

/// The step is stopped until the agent has the skills, whose text goes with this.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal<'a>(pub Unread<'a>);

impl fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TJ stopped this call before it ran, because skills you haven't read cover it:{}\n\n\
             Their full text comes with this message. Read it, then make the same call again with \
             any changes the text asks for, and it goes through. Not every skill says what it \
             covers, so also open any other skill you have listed that matches this work.",
            self.0
        )
    }
}

/// The step goes ahead, and the agent is told which skills to open.
#[derive(Debug, PartialEq, Eq)]
pub struct Warning<'a>(pub Unread<'a>);

impl fmt::Display for Warning<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TJ let this call through, but skills you haven't read cover it:{}\n\n\
             Open each of them now, check what this call did against it, and fix what differs.",
            self.0
        )
    }
}
