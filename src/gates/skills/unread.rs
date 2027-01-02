//! The `[gates.skills.unread]` gate: an agent doesn't take a step, or start on a message, that
//! needs a selected skill before it has that skill's text.
//!
//! TJ's hook asks it, as [`agents::hook`](crate::agents::hook) says. [`skills`](crate::skills)
//! says which skills those are.

use std::{fmt, path::Path};

use crate::{
    domain::standards::coverage::Listed,
    escape::StrExt as _,
    gates::{Mode, ModeError, Settings, settings},
    skills::Need,
};

/// How many of the reasons for a skill are named, since a commit can hold hundreds of files.
const NAMED: usize = 5;

/// How the repository `launched` is in sets the gate. Where that can't be told it is refused, as
/// it is unless a repository sets it otherwise, and TJ says why it can't.
pub fn mode(launched: &Path) -> (Mode, Option<ModeError>) {
    match settings(launched) {
        Ok(settings) => (Settings::unread_skills(settings), None),
        Err(error) => (Settings::default().unread_skills(), Some(error)),
    }
}

/// The skills some work needs and its agent hasn't had, each with what needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread<'a>(Vec<Need<'a>>);

impl<'a> Unread<'a> {
    /// Those of `needs`, `None` when there are none.
    pub fn new(needs: Vec<Need<'a>>) -> Option<Self> {
        (!needs.is_empty()).then_some(Self(needs))
    }

    /// The skills.
    pub fn skills(&self) -> impl Iterator<Item = &'a Listed> {
        self.0.iter().map(|need| need.skill)
    }

    /// Only those that `keep`s, `None` when it keeps none.
    pub fn only(self, mut keep: impl FnMut(&'a Listed) -> bool) -> Option<Self> {
        let mut needs = self.0;
        needs.retain(|need| keep(need.skill));
        Self::new(needs)
    }
}

impl fmt::Display for Unread<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Need { skill, by } in &self.0 {
            let (named, rest) = by.split_at(by.len().min(NAMED));
            // Whoever put a file on the branch chose its name, which may hold line breaks.
            let named: Vec<String> = named
                .iter()
                .map(|reason| reason.to_string().visible())
                .collect();
            write!(f, "\n- {skill} covers {}", named.join(", "))?;
            if !rest.is_empty() {
                write!(f, " and {} more", rest.len())?;
            }
        }
        Ok(())
    }
}

/// The step is stopped until the agent has the skills.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal<'a> {
    /// The skills.
    pub unread: Unread<'a>,
    /// Where their text is.
    pub text: Text,
}

/// Where the text of the skills a step was stopped for is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// It goes with the refusal.
    Here,
    /// Some goes with the refusal, and the rest with another step of the same reply.
    Partly,
    /// It goes with another step of the same reply.
    Elsewhere,
    /// It can't be read, which the message says too.
    Missing,
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Here => "Their full text comes with this message.",
            Self::Partly => {
                "Their full text comes with this message, or with that of another call you sent \
                 beside this one."
            }
            Self::Elsewhere => {
                "Their full text comes with the message of another call you sent beside this one."
            }
            Self::Missing => "TJ can't read their text, as it says below.",
        })
    }
}

impl fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { unread, text } = self;
        let next = match text {
            Text::Here | Text::Partly | Text::Elsewhere => {
                "Read it, then make the same call again with any changes the text asks for"
            }
            Text::Missing => "Make the same call again",
        };
        write!(
            f,
            "TJ stopped this call before it ran, because skills you haven't read cover it:{unread}\n\n\
             {text} {next}, and it goes through. Not every skill says what it covers, so also open any other \
             skill you have listed that matches this work."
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

/// A message goes to the agent, which is told which skills to open for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Heard<'a>(pub Unread<'a>);

impl fmt::Display for Heard<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Skills you haven't read cover this message:{}\n\nOpen each of them before you answer.",
            self.0
        )
    }
}
