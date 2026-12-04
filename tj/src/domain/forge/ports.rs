use std::{collections::HashMap, num::NonZeroU32, path::Path};

use itertools::Itertools;
use thiserror::Error;

use super::{Oid, Repository, RepositoryId, State};

/// A repository as GitHub knows it: its ID, which survives renames, and its name now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hosted {
    /// GitHub's ID for it.
    pub id: RepositoryId,
    /// Its `owner/name` now, following renames.
    pub name: Repository,
}

/// One pull request as GitHub described it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Observed {
    /// The repository it would merge into, by GitHub's ID.
    pub repository: RepositoryId,
    /// Its number in that repository.
    pub number: NonZeroU32,
    /// Its state.
    pub state: State,
    /// The head GitHub holds for it.
    pub head: Oid,
    /// Its head branch's name.
    pub branch: String,
    /// The repository its head branch is in, by GitHub's ID; none when that repository is gone.
    pub origin: Option<RepositoryId>,
    /// Its base branch's commit as GitHub last recorded it.
    pub base: Oid,
}

/// What one look asks GitHub about one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Question {
    /// Branches whose pull requests are wanted, by head branch name.
    pub branches: Vec<String>,
    /// Pull requests wanted by number.
    pub numbers: Vec<NonZeroU32>,
    /// Issues whose state is wanted, by number.
    pub issues: Vec<NonZeroU32>,
    /// Commits whose pull requests are wanted: those not yet known merged.
    pub commits: Vec<Oid>,
    /// Whether the commit the default branch names is wanted, as when Git doesn't know which
    /// branch is the default.
    pub default_head: bool,
}

impl Question {
    /// Whether it asks nothing.
    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    /// How many things it asks about.
    pub fn size(&self) -> usize {
        self.branches.len()
            + self.numbers.len()
            + self.issues.len()
            + self.commits.len()
            + usize::from(self.default_head)
    }

    /// This question in parts that each ask about at most `most` things, in order.
    pub fn parts(&self, most: usize) -> Vec<Question> {
        let mut parts = Vec::new();
        if self.default_head {
            Self::room(&mut parts, most).default_head = true;
        }
        for branch in &self.branches {
            Self::room(&mut parts, most).branches.push(branch.clone());
        }
        for number in &self.numbers {
            Self::room(&mut parts, most).numbers.push(*number);
        }
        for issue in &self.issues {
            Self::room(&mut parts, most).issues.push(*issue);
        }
        for commit in &self.commits {
            Self::room(&mut parts, most).commits.push(commit.clone());
        }
        parts
    }

    /// The last of `parts`, or a new one when it already asks about `most` things.
    fn room(parts: &mut Vec<Question>, most: usize) -> &mut Question {
        if parts.last().is_none_or(|part| part.size() >= most) {
            parts.push(Question::default());
        }
        parts
            .last_mut()
            .expect("a part was just added if none had room")
    }
}

/// GitHub's answer to a [`Question`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// The pull requests from each branch asked about.
    pub branches: HashMap<String, Vec<Observed>>,
    /// Each pull request asked about by number that exists.
    pub numbers: HashMap<NonZeroU32, Observed>,
    /// Whether each issue asked about that exists is open.
    pub issues: HashMap<NonZeroU32, bool>,
    /// The pull requests that carry each commit asked about, as GitHub associates them.
    pub commits: HashMap<Oid, Vec<Observed>>,
    /// Branches with more pull requests than GitHub listed in one answer.
    pub cut_branches: Vec<String>,
    /// Commits with more pull requests than GitHub listed in one answer.
    pub cut_commits: Vec<Oid>,
    /// The commit the default branch names, when asked for and the repository has one.
    pub default_head: Option<Oid>,
}

impl Answer {
    /// Add `part`, the answer to another part of the same question.
    pub fn absorb(&mut self, part: Answer) {
        self.branches.extend(part.branches);
        self.numbers.extend(part.numbers);
        self.issues.extend(part.issues);
        self.commits.extend(part.commits);
        self.cut_branches.extend(part.cut_branches);
        self.cut_commits.extend(part.cut_commits);
        self.default_head = self.default_head.take().or(part.default_head);
    }

    /// Every pull request the answer names, once each, by repository and number.
    pub fn pulls(&self) -> Vec<&Observed> {
        self.branches
            .values()
            .flatten()
            .chain(self.numbers.values())
            .chain(self.commits.values().flatten())
            .unique_by(|pull| (&pull.repository, pull.number))
            .collect()
    }
}

/// GitHub could not be asked, or its answer could not be read. Nothing is decided from it.
#[derive(Debug, Error)]
pub enum PullsError {
    /// The GitHub CLI could not be run.
    #[error("cannot run the GitHub CLI")]
    Run(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// GitHub or the GitHub CLI could not be reached or refused.
    #[error("cannot ask GitHub: {0}")]
    Unavailable(String),
    /// The GitHub CLI is signed out.
    #[error("the GitHub CLI is signed out")]
    SignedOut,
    /// The GitHub CLI didn't answer in time, and was stopped.
    #[error("the GitHub CLI did not answer within {minutes} minutes")]
    Timeout {
        /// How long it was given.
        minutes: u64,
    },
    /// GitHub's answer was incomplete or not what was asked for.
    #[error("GitHub's answer could not be read: {0}")]
    Malformed(String),
}

/// GitHub's pull requests and issues for one repository.
pub trait Pulls {
    /// The repository a checkout's remotes name, as GitHub knows it.
    fn identify(&self, checkout: &Path) -> Result<Hosted, PullsError>;

    /// Everything `question` asks about `repository`, in as few requests as GitHub's limits
    /// allow. A pull request into another repository of its fork network is left out, and one
    /// GitHub has no record of is absent rather than an error.
    fn ask(&self, repository: &Hosted, question: &Question) -> Result<Answer, PullsError>;

    /// Which of `others`, the repositories a checkout's remotes name, GitHub says are
    /// `repository` by an earlier name, as after a rename, which GitHub follows: those whose ID
    /// is its ID. One GitHub has no record of is another repository. Asked in one request per
    /// [`Question::parts`]' bound.
    fn known_as(
        &self,
        repository: &Hosted,
        others: &[Repository],
    ) -> Result<Vec<Repository>, PullsError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_splits_into_parts_of_at_most_so_many_things_in_order() {
        let number = |n| NonZeroU32::new(n).unwrap();
        let question = Question {
            branches: vec!["a".into(), "b".into()],
            numbers: (1..=4).map(number).collect(),
            issues: vec![number(9)],
            commits: vec![Oid::parse(&"c".repeat(40)).unwrap()],
            default_head: false,
        };
        let parts = question.parts(3);
        assert_eq!(
            parts.iter().map(Question::size).collect::<Vec<_>>(),
            [3, 3, 2]
        );
        assert_eq!(parts[0].branches, ["a", "b"]);
        assert_eq!(parts[0].numbers, [number(1)]);
        assert_eq!(parts[2].issues, [number(9)]);
        assert_eq!(parts[2].commits.len(), 1);
        assert_eq!(Question::default().parts(3), Vec::<Question>::new());
    }
}
