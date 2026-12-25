//! The `overlapping-work` gate: a pull request that changes the files of an earlier open one is
//! stacked on one, or its description says why not.
//!
//! A session is shown what overlaps when it takes an item, by the files the work names, so it can
//! choose before it opens a branch. It is held to the choice when it waits for its pull request,
//! by the files that really changed.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
    path::{Component, Path},
};

use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use crate::{
    domain::{tracker::Reference, wait::Candidate},
    escape::StrExt as _,
    github::open::{self, Issue, ListError, Pull},
    worktree::{GitError, Worktree},
};

use super::{Mode, Settings};

/// The most files shown of one pull request, and the most planned items.
const SHOWN: usize = 5;
/// The most pull requests shown with their files.
const DESCRIBED: usize = 10;

/// How a description starts the line that says why its pull request isn't stacked.
const APART: &str = "Not stacked on #";

/// The files and folders a text names, relative to the repository's root.
struct Named(BTreeSet<String>);

impl Named {
    fn parse(text: &str) -> Self {
        let text = text.replace('\\', "/");
        let words = text.split(|c: char| c.is_whitespace() || "`'\"()[]{}<>,;:*|".contains(c));
        let paths = words
            .map(|word| {
                let word = word.strip_prefix("./").unwrap_or(word);
                word.trim_end_matches(['.', '/', '!', '?'])
            })
            .filter(|word| word.contains(['/', '.']))
            .filter(|word| {
                let mut parts = Path::new(word).components();
                parts.all(|part| matches!(part, Component::Normal(_)))
            });
        Self(paths.map(ToOwned::to_owned).collect())
    }

    /// Whether `path` is one of them, or in a folder that is.
    fn covers(&self, path: &str) -> bool {
        self.0
            .iter()
            .any(|named| Path::new(path).starts_with(named))
    }

    /// Those that name a file or folder below the top of the checkout at `root`, so a word such
    /// as `and/or` counts for nothing.
    fn in_checkout(self, root: &Path) -> Self {
        let mut paths = self.0;
        paths.retain(|path| path.contains('/') && root.join(path).exists());
        Self(paths)
    }

    /// Whether one of them is, holds or is in one of `other`.
    fn meets(&self, other: &Self) -> bool {
        self.0.iter().any(|path| other.covers(path)) || other.0.iter().any(|path| self.covers(path))
    }
}

/// An open pull request and what the work shares with it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Overlap {
    pull: Pull,
    files: Vec<String>,
    /// Whether the checkout already holds its head.
    held: bool,
}

impl Overlap {
    /// `pull` with those of its files that `shared` says the work changes, if any.
    fn of(pull: &Pull, worktree: &Worktree, shared: impl Fn(&str) -> bool) -> Option<Self> {
        let files = pull.files.iter().filter(|file| shared(file));
        let files: Vec<String> = files.cloned().collect();
        (!files.is_empty()).then(|| Self {
            pull: pull.clone(),
            files,
            held: worktree.contains(&pull.head),
        })
    }
}

impl fmt::Display for Overlap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Pull {
            number,
            title,
            branch,
            forked,
            ..
        } = &self.pull;
        let (title, branch) = (title.visible(), branch.visible());
        write!(f, "- #{number} \"{title}\", branch {branch}")?;
        if *forked {
            write!(f, " of a fork")?;
        }
        if self.held {
            write!(f, ", which this checkout already holds")?;
        }
        let shown: Vec<String> = self.files.iter().take(SHOWN).map(|p| p.visible()).collect();
        write!(f, ": {}", shown.join(", "))?;
        match self.files.len().saturating_sub(SHOWN) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// `overlaps`, a line to each, those that share the most files first.
fn listed(overlaps: &[Overlap]) -> String {
    let mut sorted: Vec<&Overlap> = overlaps.iter().collect();
    sorted.sort_by_key(|overlap| Reverse(overlap.files.len()));
    let lines = sorted.iter().take(DESCRIBED).map(ToString::to_string);
    let more = overlaps.len().saturating_sub(DESCRIBED);
    let rest = (more > 0).then(|| format!("- and {more} more"));
    lines.chain(rest).collect::<Vec<_>>().join("\n")
}

/// The line that says why a pull request is stacked on none of `overlaps`, for its author to
/// finish.
fn apart(overlaps: &[Overlap]) -> String {
    let numbers: Vec<String> = overlaps
        .iter()
        .map(|overlap| overlap.pull.number.to_string())
        .collect();
    format!("{APART}{}: WHY", numbers.join(", #"))
}

/// The open work on the files a session's work names.
struct Found {
    pulls: Vec<Overlap>,
    planned: Vec<Issue>,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.pulls.is_empty() {
            writeln!(f, "Open pull requests change files this work names:")?;
            writeln!(f, "{}", listed(&self.pulls))?;
            write!(
                f,
                "Choose before you open a branch. Either start it from one of their branches and \
                 open your pull request against that branch, or put this line in your pull \
                 request's description, with your reason: {}",
                apart(&self.pulls)
            )?;
        }
        if !self.planned.is_empty() {
            if !self.pulls.is_empty() {
                writeln!(f)?;
            }
            write!(
                f,
                "Open items name the same files, so check what they plan:"
            )?;
            for issue in self.planned.iter().take(SHOWN) {
                write!(f, "\n- #{} \"{}\"", issue.number, issue.title.visible())?;
            }
            match self.planned.len().saturating_sub(SHOWN) {
                0 => {}
                more => write!(f, "\n- and {more} more")?,
            }
        }
        Ok(())
    }
}

/// TJ couldn't tell what overlaps.
#[derive(Debug, Error)]
enum FindError {
    #[error(transparent)]
    Settings(super::ReadError),
    #[error("cannot read the repository's remotes")]
    Remotes(#[source] GitError),
    #[error("cannot read what is open on GitHub")]
    List(#[source] ListError),
}

/// What to tell the session that takes `items`, or a `task` in words, in `worktree`, about the
/// open pull requests and items on the files its work names. TJ reads the text of the clone's own
/// GitHub issues.
///
/// It never stops the session, which has no pull request yet to record its choice on.
pub fn on_take(worktree: &Worktree, task: &str, items: &[Reference]) -> Option<String> {
    match find(worktree, task, items) {
        Ok(found) => found.map(|found| found.to_string()),
        Err(error) => Some(format!(
            "TJ couldn't look for open pull requests on the same files, so look before you open \
             a branch: {}",
            error.display_full()
        )),
    }
}

fn find(worktree: &Worktree, task: &str, items: &[Reference]) -> Result<Option<Found>, FindError> {
    if items.is_empty() && Named::parse(task).0.is_empty() {
        return Ok(None);
    }
    if !worktree.is_on_github().map_err(FindError::Remotes)?
        || Settings::read(worktree)
            .map_err(FindError::Settings)?
            .overlapping_work()
            == Mode::Off
    {
        return Ok(None);
    }
    let issues = open::issues(worktree.root()).map_err(FindError::List)?;
    let (own, others): (Vec<_>, Vec<_>) = issues.into_iter().partition(|issue| {
        Reference::parse(&issue.url, None).is_ok_and(|reference| items.contains(&reference))
    });
    let mut text = task.to_owned();
    for issue in own {
        text = [text, issue.title, issue.description].join("\n");
    }
    let named = Named::parse(&text);
    if named.0.is_empty() {
        return Ok(None);
    }
    let pulls = open::pulls(worktree.root())
        .map_err(FindError::List)?
        .iter()
        .filter_map(|pull| Overlap::of(pull, worktree, |file| named.covers(file)))
        .collect();
    let named = named.in_checkout(worktree.root());
    let planned = others.into_iter().filter(|issue| {
        let theirs = Named::parse(&format!("{}\n{}", issue.title, issue.description));
        theirs.in_checkout(worktree.root()).meets(&named)
    });
    let found = Found {
        pulls,
        planned: planned.collect(),
    };
    Ok((!found.pulls.is_empty() || !found.planned.is_empty()).then_some(found))
}

/// A pull request that changes the files of earlier open ones, and doesn't say whether it is
/// stacked on one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unrecorded {
    number: u32,
    overlaps: Vec<Overlap>,
}

impl fmt::Display for Unrecorded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "pull request #{} changes the same files as earlier open ones, and doesn't say \
             whether it is stacked on one:",
            self.number
        )?;
        writeln!(f, "{}", listed(&self.overlaps))?;
        write!(
            f,
            "Change its base to one of their branches, or add this line to its description, with \
             your reason: {}",
            apart(&self.overlaps)
        )
    }
}

/// A session's pull request may not be waited for yet.
#[derive(Debug, Error)]
pub enum CheckError {
    /// The gate refuses it.
    #[error("{0}")]
    Refused(Unrecorded),
    /// The gate's settings can't be read, so TJ can't tell whether it may.
    #[error("cannot read whether this repository lets pull requests overlap unrecorded")]
    Settings(#[source] super::ReadError),
    /// Whether the clone is on GitHub can't be read.
    #[error("cannot read the repository's remotes")]
    Remotes(#[source] GitError),
}

/// Hold the session that waits for `candidate`, the pull request of `worktree`'s branch, to a
/// recorded choice: the warning to show it, if any.
///
/// GitHub failing to say what is open stops no work, so that is a warning too.
pub fn on_wait(worktree: &Worktree, candidate: &Candidate) -> Result<Option<String>, CheckError> {
    if !worktree.is_on_github().map_err(CheckError::Remotes)? {
        return Ok(None);
    }
    let mode = Settings::read(worktree)
        .map_err(CheckError::Settings)?
        .overlapping_work();
    if mode == Mode::Off {
        return Ok(None);
    }
    let pulls = match open::pulls(worktree.root()) {
        Ok(pulls) => pulls,
        Err(error) => {
            return Ok(Some(format!(
                "TJ couldn't check whether the pull request overlaps another: {}",
                error.display_full()
            )));
        }
    };
    let Some(unrecorded) = Unrecorded::find(worktree, candidate, &pulls) else {
        return Ok(None);
    };
    mode.hold(unrecorded)
        .map(|broken| broken.map(|broken| broken.to_string()))
        .map_err(CheckError::Refused)
}

impl Unrecorded {
    /// What `candidate` leaves out, given every open pull request.
    fn find(worktree: &Worktree, candidate: &Candidate, pulls: &[Pull]) -> Option<Self> {
        // A pull request of another repository can have the same number, but not the same head.
        let own = pulls.iter().find(|pull| {
            pull.number == candidate.pr().number() && pull.head == *candidate.revision()
        })?;
        let stacked = pulls.iter().any(|pull| own.is_based_on(pull));
        if stacked || own.says_why_apart() {
            return None;
        }
        let files: BTreeSet<&str> = own.files.iter().map(String::as_str).collect();
        // The later of two is the one that could have been stacked.
        let earlier = pulls.iter().filter(|pull| pull.number < own.number);
        let overlaps: Vec<_> = earlier
            .filter_map(|pull| Overlap::of(pull, worktree, |file| files.contains(file)))
            .collect();
        (!overlaps.is_empty()).then_some(Self {
            number: own.number,
            overlaps,
        })
    }
}

impl Pull {
    fn is_based_on(&self, other: &Self) -> bool {
        !other.forked && self.number != other.number && self.base == other.branch
    }

    /// Whether its description has the line [`apart`] asks for, with a reason in place of `WHY`.
    fn says_why_apart(&self) -> bool {
        self.description.lines().any(|line| {
            let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            line.starts_with(APART)
                && line.split_once(':').is_some_and(|(_, why)| {
                    why.contains(char::is_alphanumeric) && why.trim() != "WHY"
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::forge::Oid;

    #[test]
    fn work_overlaps_the_files_and_folders_its_text_names() {
        for (text, file) in [
            (
                "Starting work on `src/cli/handoff.rs`.",
                "src/cli/handoff.rs",
            ),
            (
                "See src/cli/handoff.rs:120, then stop",
                "src/cli/handoff.rs",
            ),
            ("Move ./src/gates/ out", "src/gates/owned_items.rs"),
            ("Split src/gates/**", "src/gates/owned_items.rs"),
            (r"Fix src\cli.rs", "src/cli.rs"),
            ("Bump Cargo.toml.", "Cargo.toml"),
        ] {
            assert!(Named::parse(text).covers(file), "{text}");
        }
        for (text, file) in [
            ("Tidy the handoff", "src/cli/handoff.rs"),
            ("Tidy src/", "src/cli/handoff.rs"),
            ("Fix src/cli", "src/cli.rs"),
            ("Fix src/cli.rs", "src/cli/handoff.rs"),
            ("Read /etc/hosts and ../src/cli.rs", "src/cli.rs"),
        ] {
            assert!(!Named::parse(text).covers(file), "{text}");
        }
    }

    #[test]
    fn a_description_says_why_only_with_a_reason_of_its_own() {
        let says = |description: &str| {
            Pull {
                number: 9,
                title: String::new(),
                description: description.to_owned(),
                branch: "nine".to_owned(),
                head: Oid::parse(&"a".repeat(40)).unwrap(),
                base: "main".to_owned(),
                forked: false,
                files: Vec::new(),
            }
            .says_why_apart()
        };
        assert!(says(
            "Refs #1\n\nNot stacked on #7, #8: they wait for a design\n"
        ));
        assert!(says("- **Not stacked on #7: it waits**"));
        assert!(!says("Not stacked on #7: WHY"));
        assert!(!says("Not stacked on #7:"));
        assert!(!says("Not stacked on anything"));
        assert!(!says("It is Not stacked on #7: it waits"));
    }
}
