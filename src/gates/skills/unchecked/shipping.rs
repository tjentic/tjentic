//! What an agent lacks before it ships files that no record covers.

use std::{collections::BTreeSet, fmt, path::Path};

use super::{Applied, Unchecked};
use crate::{
    domain::standards::{content::Content, coverage::Listed, step::Step},
    escape::StrExt as _,
    gates::{Mode, skills::unread::Unread},
};

/// How many files an agent is asked to check at once. The rest are asked about after those.
const NAMED: usize = 100;

/// The skills an agent hasn't had that cover what it ships, and the files it doesn't answer for:
/// those it neither wrote, committed nor was asked to check since they were last shipped.
#[derive(Debug)]
pub struct Unready<'a> {
    unread: Option<Unread<'a>>,
    files: Vec<(&'a Content, BTreeSet<String>)>,
}

/// The step that writes each of the files `unchecked` holds, which the skills they need cover.
pub fn step(unchecked: &Unchecked<'_>) -> Step {
    let files = unchecked
        .contents()
        .map(|content| content.path().to_owned());
    Step::new(files, [])
}

impl<'a> Unready<'a> {
    /// What the agent lacks to ship the files of `unchecked`, whose [`step`] is `step`: the skills
    /// of `applied` but for each it `had`, and the files but for each it `answers` for. `None`
    /// when it lacks nothing. The skills that are always on, it has.
    pub fn find(
        unchecked: &Unchecked<'a>,
        step: &'a Step,
        applied: Applied<'a>,
        had: impl Fn(&Listed) -> bool,
        answers: impl Fn(&Content) -> bool,
    ) -> Option<Self> {
        let unread = Unread::find(applied.listed, step, had);
        let files: Vec<_> = unchecked
            .contents()
            .filter(|content| !answers(content))
            .map(|content| {
                let covering = applied.covering(content.path()).map(ToString::to_string);
                (content, covering.collect())
            })
            .collect();
        (unread.is_some() || !files.is_empty()).then_some(Self { unread, files })
    }

    /// The skills.
    pub fn skills(&self) -> impl Iterator<Item = &'a Listed> {
        self.unread.iter().flat_map(Unread::skills)
    }

    /// The files it is asked to check now, which are at most [`NAMED`] of those it doesn't answer
    /// for.
    pub fn named(&self) -> impl Iterator<Item = &'a Content> {
        self.files.iter().take(NAMED).map(|(content, _)| *content)
    }

    /// The text that lists them, each with the skills that cover it, by their paths from `root`.
    pub fn listed(&self, root: &Path) -> Option<String> {
        let files = Files(self);
        (!self.files.is_empty()).then(|| format!("Check these files in {}:{files}", root.display()))
    }

    /// How many more it will be asked to check.
    fn more(&self) -> usize {
        self.files.len().saturating_sub(NAMED)
    }

    /// Only the skills that `skill` keeps and the files that `file` does, or `None` when they keep
    /// nothing.
    pub fn only(
        self,
        skill: impl FnMut(&'a Listed) -> bool,
        file: impl Fn(&Content) -> bool,
    ) -> Option<Self> {
        let unread = self.unread.and_then(|unread| unread.only(skill));
        let mut files = self.files;
        files.retain(|(content, _)| file(content));
        (unread.is_some() || !files.is_empty()).then_some(Self { unread, files })
    }

    /// Hold the step to the gate at `mode`: the refusal, or else the warning, if any.
    pub fn hold(self, mode: Mode) -> Result<Option<Warning<'a>>, Refusal<'a>> {
        mode.hold(self)
            .map(|broken| broken.map(Warning))
            .map_err(Refusal)
    }
}

/// A line for each file to check, with the skills that cover it.
struct Files<'a>(&'a Unready<'a>);

impl fmt::Display for Files<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (content, skills) in self.0.files.iter().take(NAMED) {
            write!(f, "\n- {}", content.path().visible())?;
            if !skills.is_empty() {
                let skills: Vec<&str> = skills.iter().map(String::as_str).collect();
                write!(f, ": {}", skills.join(", "))?;
            }
        }
        match self.0.more() {
            0 => Ok(()),
            more => write!(f, "\n\nTJ names {more} more the next time."),
        }
    }
}

/// The step is stopped. The text of the skills and the list of files go with this.
#[derive(Debug)]
pub struct Refusal<'a>(pub Unready<'a>);

impl fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "TJ stopped this call before it ran, because it ships files that no agent is \
             recorded as having checked against their skills as they are now.",
        )?;
        if let Some(unread) = &self.0.unread {
            write!(
                f,
                "\n\nSkills you haven't read cover them, and their full text comes with this \
                 message:{unread}"
            )?;
        }
        if !self.0.files.is_empty() {
            f.write_str(
                "\n\nYou neither wrote nor committed the files listed with this message since \
                 they were last shipped. Read each one and check it against the skills beside it \
                 and those that are always on.",
            )?;
        }
        f.write_str("\n\nFix and commit what differs, then make the same call again")?;
        if self.0.more() == 0 {
            f.write_str(", and it goes through")?;
        }
        f.write_str(". A pull request with a file nobody checked can't be reviewed or merged.")
    }
}

/// The step goes ahead, and the agent is told what it lacks.
#[derive(Debug)]
pub struct Warning<'a>(pub Unready<'a>);

impl fmt::Display for Warning<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "TJ let this call through, but it ships files that no agent is recorded as having \
             checked against their skills as they are now.",
        )?;
        if let Some(unread) = &self.0.unread {
            write!(
                f,
                "\n\nOpen each of these skills, which cover them:{unread}"
            )?;
        }
        if !self.0.files.is_empty() {
            f.write_str(
                "\n\nCheck these, which you neither wrote nor committed since they were last \
                 shipped, against the skills beside them and those that are always on:",
            )?;
            write!(f, "{}", Files(&self.0))?;
        }
        f.write_str("\n\nThen fix what differs.")
    }
}
