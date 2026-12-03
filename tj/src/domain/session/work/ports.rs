use std::{
    error::Error,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Commit, Folder, HeadMove, Worktree};
use crate::domain::{
    forge::{Oid, PullRef},
    session::{Handle, Launch, Session},
};

/// A repository on this machine: its common Git folder, which every checkout of it shares, and a
/// checkout to run Git in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repository {
    /// The common Git folder.
    pub common_dir: PathBuf,
    /// A checkout of it.
    pub root: PathBuf,
}

/// What Git says about one checkout now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// Its top folder.
    pub root: PathBuf,
    /// Its Git folder and when Git made it.
    pub folder: Folder,
    /// The repository's common Git folder.
    pub common_dir: PathBuf,
    /// The branch checked out, or none for a detached `HEAD`.
    pub branch: Option<String>,
    /// Its `HEAD`, or none before the first commit.
    pub head: Option<Oid>,
    /// Its whole `HEAD` log, oldest first, each entry with the branch checked out after it.
    pub moves: Vec<HeadMove>,
}

/// One change in a checkout: a path and the hash of its content, or what is in progress.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    /// The path, relative to the checkout, or the operation in progress.
    pub path: String,
    /// The hash of its content now, or `deleted`.
    pub content: String,
}

/// Where a commit is still reached from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reach {
    /// A local branch or a worktree's `HEAD` reaches it.
    pub local: bool,
    /// A remote-tracking branch reaches it.
    pub remote: bool,
}

/// Git could not answer about a checkout or repository. Nothing is decided from it.
#[derive(Debug, Error)]
pub enum WorktreeError {
    /// Git failed or its answer could not be read.
    #[error("Git could not answer: {0}")]
    Git(String),
    /// The checkout went while it was being read.
    #[error("{} is gone", .0.display())]
    Gone(PathBuf),
}

/// Git, as a look reads checkouts and commits.
pub trait Worktrees {
    /// The repository `folder` is in, or `None` outside any.
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, WorktreeError>;

    /// What Git says about the checkout at `path` now, or `None` when no checkout is there.
    fn checkout(&self, path: &Path) -> Result<Option<Checkout>, WorktreeError>;

    /// The checkout's changes, as removal's gate 7 counts them: anything `git status` shows,
    /// untracked files whatever the configuration says, hidden index flags with their file
    /// present, and an operation in progress.
    fn changes(&self, checkout: &Path) -> Result<Vec<Change>, WorktreeError>;

    /// Fetch the repository's remote, and the heads GitHub holds for `pulls`.
    fn fetch(&self, repository: &Repository, pulls: &[NonZeroU32]) -> Result<(), WorktreeError>;

    /// The remote's default branch as just fetched, or `None` when it has none.
    fn default_head(&self, repository: &Repository) -> Result<Option<Oid>, WorktreeError>;

    /// Whether `head` contains `commit`. Either missing is an error, never a no.
    fn contains(
        &self,
        repository: &Repository,
        head: &Oid,
        commit: &Oid,
    ) -> Result<bool, WorktreeError>;

    /// The first parent of `commit`, or `None` for a root commit.
    fn first_parent(
        &self,
        repository: &Repository,
        commit: &Oid,
    ) -> Result<Option<Oid>, WorktreeError>;

    /// Which refs still reach `commit`.
    fn reaches(&self, repository: &Repository, commit: &Oid) -> Result<Reach, WorktreeError>;
}

/// What a look reads TJ's records for.
#[derive(Debug, Default)]
pub struct Records {
    /// Every session.
    pub sessions: Vec<Session>,
    /// Every launch.
    pub launches: Vec<Launch>,
    /// Every checkout TJ has read.
    pub worktrees: Vec<Worktree>,
}

/// What TJ read in one checkout, to record in one transaction.
#[derive(Debug)]
pub struct Reading {
    /// The checkout, as now read.
    pub worktree: Worktree,
    /// Commits sessions made there since the last reading.
    pub commits: Vec<(Handle, Commit)>,
    /// Branches sessions had checked out there since the last reading.
    pub branches: Vec<(Handle, String)>,
    /// Its changes now, for a checkout outside `.worktrees/`, with the session alone there
    /// since the last reading, if one was, to date those first seen now.
    pub changes: Option<(Vec<Change>, Option<Handle>)>,
}

/// A commit a session made in a checkout, with where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The checkout.
    pub path: PathBuf,
    /// Its Git folder.
    pub folder: Folder,
    /// The commit.
    pub commit: Commit,
}

/// What TJ records about sessions' work.
pub trait Store {
    /// Every session, launch and checkout.
    fn records(&mut self) -> Result<Records, StoreError>;

    /// Record a reading of one checkout.
    fn record(&mut self, reading: &Reading) -> Result<(), StoreError>;

    /// The commits `session` made, wherever.
    fn commits(&mut self, session: Handle) -> Result<Vec<Made>, StoreError>;

    /// The branches `session` had checked out in the checkout with Git folder `folder`.
    fn branches(&mut self, session: Handle, folder: &Folder) -> Result<Vec<String>, StoreError>;

    /// The changes recorded in the checkout with Git folder `folder`, with the session each was
    /// dated to.
    fn changes(&mut self, folder: &Folder) -> Result<Vec<(Change, Option<Handle>)>, StoreError>;

    /// The pull requests `watch_pull_request` recorded for `session`.
    fn watched(&mut self, session: Handle) -> Result<Vec<PullRef>, StoreError>;

    /// Record `session`'s work, pull requests and item states, and the events it raised, in one
    /// transaction. A `Finished` event raised while no launch of it is `running` is marked
    /// taken by its session process at once, so resuming it later to read it never ends it.
    fn save_work(
        &mut self,
        session: &mut Session,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError>;
}

/// TJ's records could not be read or written.
#[derive(Debug, Error)]
#[error("cannot {0} TJ's records of sessions' work")]
pub struct StoreError(pub &'static str, #[source] pub Box<dyn Error + Send + Sync>);
