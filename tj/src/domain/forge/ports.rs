use std::{collections::HashMap, num::NonZeroU32, path::Path};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Oid, Repository, RepositoryId};

/// A repository as GitHub knows it: its ID, which survives renames, and its name now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hosted {
    /// GitHub's ID for it.
    pub id: RepositoryId,
    /// Its `owner/name` now, following renames.
    pub name: Repository,
}

/// What GitHub said a pull request's state is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PullState {
    /// Open.
    Open,
    /// Closed without a merge.
    Closed,
    /// Merged.
    Merged {
        /// The commit the merge made on its base.
        commit: Oid,
        /// When it merged.
        at: DateTime<Utc>,
    },
}

/// One pull request as GitHub described it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Observed {
    /// The repository it would merge into, by GitHub's ID.
    pub repository: RepositoryId,
    /// Its number in that repository.
    pub number: NonZeroU32,
    /// Its state.
    pub state: PullState,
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
}

impl Question {
    /// Whether it asks nothing.
    pub fn is_empty(&self) -> bool {
        self.branches.is_empty()
            && self.numbers.is_empty()
            && self.issues.is_empty()
            && self.commits.is_empty()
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
}

impl Answer {
    /// Every pull request the answer names, once each, by repository and number.
    pub fn pulls(&self) -> Vec<&Observed> {
        let mut found: Vec<&Observed> = Vec::new();
        let all = self
            .branches
            .values()
            .flatten()
            .chain(self.numbers.values())
            .chain(self.commits.values().flatten());
        for pull in all {
            if !found
                .iter()
                .any(|seen| seen.repository == pull.repository && seen.number == pull.number)
            {
                found.push(pull);
            }
        }
        found
    }
}

/// GitHub could not be asked, or its answer could not be read. Nothing is decided from it.
#[derive(Debug, Error)]
pub enum PullsError {
    /// GitHub or the GitHub CLI could not be reached or refused.
    #[error("cannot ask GitHub: {0}")]
    Unavailable(String),
    /// The GitHub CLI is signed out.
    #[error("the GitHub CLI is signed out")]
    SignedOut,
    /// GitHub's answer was incomplete or not what was asked for.
    #[error("GitHub's answer could not be read: {0}")]
    Malformed(String),
}

/// GitHub's pull requests and issues for one repository.
pub trait Pulls {
    /// The repository a checkout's remotes name, as GitHub knows it.
    fn identify(&self, checkout: &Path) -> Result<Hosted, PullsError>;

    /// One request answering everything `question` asks about `repository`. A pull request
    /// into another repository of its fork network is left out, and one GitHub has no record of
    /// is absent rather than an error.
    fn ask(&self, repository: &Hosted, question: &Question) -> Result<Answer, PullsError>;
}
