use std::{
    collections::HashSet,
    error::Error,
    num::NonZeroU32,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use itertools::Itertools as _;

use super::{Commit, Folder, HeadMove, State, Worktree};
use crate::domain::{
    forge::{self, Oid, PullRef},
    session::{Handle, Launch, LaunchState, Link, Session},
};

/// A repository on this machine: its common Git folder, which every checkout of it shares, and a
/// folder to run Git in: a checkout of it, or the common folder itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repository {
    /// The common Git folder.
    pub common_dir: PathBuf,
    /// A checkout of it, or its common Git folder when no checkout is known.
    pub root: PathBuf,
}

/// What Git says about one checkout now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// Its top folder.
    pub root: PathBuf,
    /// Its Git folder, its repository's, and when Git made it.
    pub folder: Folder,
    /// The branch checked out, or none for a detached `HEAD`.
    pub branch: Option<String>,
    /// Its `HEAD`, or none before the first commit.
    pub head: Option<Oid>,
    /// Its whole `HEAD` log, oldest first, each entry with the branch checked out after it.
    pub moves: Vec<HeadMove>,
    /// When Git's time to read it ends, its changes included.
    pub deadline: Instant,
}

/// One change in a checkout: a path and the hash of its content, or what is in progress.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    /// The path, relative to the checkout, or the operation in progress. A path that isn't
    /// UTF-8 is `/` and its bytes percent-encoded, which no relative path starts with, so two
    /// paths never share a record.
    pub path: String,
    /// The hash of its content now, or `deleted`.
    pub content: String,
}

/// A change a snapshot of a checkout recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedChange {
    /// The change.
    pub change: Change,
    /// When the snapshot that first saw it was taken.
    pub seen_at: DateTime<Utc>,
    /// The session alone in the checkout since the snapshot before, to whom it is dated, if one
    /// was.
    pub by: Option<Handle>,
}

/// Where a commit is still reached from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reach {
    /// A local branch or a worktree's `HEAD` reaches it.
    pub local: bool,
    /// A remote-tracking branch reaches it.
    pub remote: bool,
}

/// Git failed or its answer could not be read. Nothing is decided from it.
#[derive(Debug, Error)]
#[error("Git could not answer")]
pub struct WorktreeError(#[source] pub Box<dyn Error + Send + Sync>);

/// Git could not read a checkout. Nothing is decided from it.
#[derive(Debug, Error)]
pub enum CheckoutError {
    /// Git failed or its answer could not be read.
    #[error(transparent)]
    Git(#[from] WorktreeError),
    /// The checkout went while it was being read.
    #[error("{} is gone", .0.display())]
    Gone(PathBuf),
    /// A file of the checkout couldn't be read.
    #[error("cannot read {}", .0.display())]
    File(PathBuf, #[source] Box<dyn Error + Send + Sync>),
    /// Git didn't finish reading the checkout by the reading's deadline, and was stopped.
    #[error("Git took too long to read {}", .0.display())]
    Late(PathBuf),
}

/// Git, as a look reads checkouts and commits.
pub trait Worktrees {
    /// The repository `folder` is in, or `None` when the folder is missing or neither it nor a
    /// folder above it holds `.git`. Git failing where one does, as for a broken `.git` file or
    /// configuration or a repository of another owner, is an error.
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, WorktreeError>;

    /// The repository whose common Git folder is `common_dir`, or `None` when that folder is
    /// gone. Git failing to read it is an error.
    fn repository_at(&self, common_dir: &Path) -> Result<Option<Repository>, WorktreeError>;

    /// What Git says about the checkout at `path` now, or `None` when no checkout is there,
    /// read within `time`, which also bounds reading its [`Self::changes`].
    fn checkout(&self, path: &Path, time: Duration) -> Result<Option<Checkout>, CheckoutError>;

    /// The top folder of each checkout Git lists for `repository`.
    fn checkouts(&self, repository: &Repository) -> Result<Vec<PathBuf>, WorktreeError>;

    /// The checkout's changes: anything `git status` shows, untracked files whatever the
    /// configuration says, files a hidden index flag keeps from it that are present, and an
    /// operation in progress, read by its deadline.
    fn changes(&self, checkout: &Checkout) -> Result<Vec<Change>, CheckoutError>;

    /// The GitHub repositories the URLs of `repository`'s remotes name, as Git resolves them
    /// with its `insteadOf` rewrites, each once.
    fn named(&self, repository: &Repository) -> Result<Vec<forge::Repository>, WorktreeError>;

    /// Fetch the remote that is the GitHub repository known by `names`, its name now first,
    /// pruning branches it no longer has, the heads GitHub holds for `pulls`, and `commits` by
    /// object name. A remote whose URL names another GitHub repository is never fetched in its
    /// place.
    fn fetch(
        &self,
        repository: &Repository,
        names: &[forge::Repository],
        pulls: &[NonZeroU32],
        commits: &[Oid],
    ) -> Result<(), WorktreeError>;

    /// The default branch of the remote that is the GitHub repository known by `names`, as
    /// last fetched, or `None` when Git doesn't know which branch it is, as without the
    /// remote's `HEAD`.
    fn default_head(
        &self,
        repository: &Repository,
        names: &[forge::Repository],
    ) -> Result<Option<Oid>, WorktreeError>;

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

    /// Which refs, and which checkouts' `HEAD`, still reach `commit`. A commit Git no longer
    /// has, as after garbage collection, is reached by none.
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
    /// Its changes now.
    pub changes: Vec<Change>,
    /// The session alone there since the last reading, if one was, to whom the changes first
    /// seen now are dated.
    pub alone: Option<Handle>,
    /// What it was read from: the launches there and when TJ last read it. The store records
    /// it only while that is still recorded.
    pub basis: Occupancy,
}

/// What a reading of one checkout credited its commits and changes from: the launches at its
/// path and every launch of their sessions, each with its session and state, and when TJ last
/// read it before. A launch that opened, bound or ended since, there or in a session there, or
/// another reading recorded meanwhile, changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occupancy {
    launches: Vec<(TypedUuid<Launch>, Option<Handle>, LaunchState)>,
    last_seen: Option<DateTime<Utc>>,
}

impl Occupancy {
    /// The occupancy of `tree`, at the path Git reports it at now, last read at `last_seen`,
    /// from `launches`, every launch recorded. The look's reading and the store's check both
    /// build it here, from the reading's worktree.
    pub fn of(tree: &Worktree, last_seen: Option<DateTime<Utc>>, launches: &[Launch]) -> Self {
        let path = tree.path();
        let here = |l: &Launch| l.placement().worktree.as_deref() == Some(path);
        let sessions: HashSet<Handle> = launches
            .iter()
            .filter(|l| here(l))
            .filter_map(Launch::session)
            .collect();
        Self {
            launches: states(
                launches
                    .iter()
                    .filter(|l| here(l) || l.session().is_some_and(|s| sessions.contains(&s))),
            ),
            last_seen,
        }
    }
}

/// A reading of a checkout whose [`Occupancy`] changed before it could be recorded.
#[derive(Debug, Error)]
#[error("launches came to or left the checkout, or another reading recorded it, while Git read it")]
pub struct StaleReading;

/// Each launch's id, session and state, by id.
fn states<'l>(
    launches: impl Iterator<Item = &'l Launch>,
) -> Vec<(TypedUuid<Launch>, Option<Handle>, LaunchState)> {
    let mut found: Vec<_> = launches
        .map(|l| (l.id(), l.session(), l.state().clone()))
        .collect();
    found.sort_by_key(|(id, _, _)| *id);
    found
}

/// A commit a session made in a checkout, with where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCommit {
    /// The checkout.
    pub path: PathBuf,
    /// Its Git folder.
    pub folder: Folder,
    /// The commit.
    pub commit: Commit,
    /// When the reading that found it was taken.
    pub recorded_at: DateTime<Utc>,
}

impl RecordedCommit {
    /// Whether it was found after `since`, or with none, at all. The look that finishes work
    /// first records every commit there is, so one found after is new work.
    pub fn found_after(&self, since: Option<DateTime<Utc>>) -> bool {
        since.is_none_or(|since| self.recorded_at > since)
    }
}

/// What TJ records about sessions' work.
pub trait Store {
    /// Every session, launch and checkout.
    fn records(&mut self) -> Result<Records, StoreError>;

    /// Record a reading of one checkout taken at `now`, in one transaction, if what it was
    /// read from, its [`Occupancy`], is still recorded. Returns whether it was recorded: a
    /// launch that came, bound or left meanwhile, or another reading of it, wins, and the next
    /// look reads it again, so its read position and `seen_at` only move forward.
    fn record(&mut self, reading: &Reading, now: DateTime<Utc>) -> Result<bool, SaveError>;

    /// The commits `session` made, wherever.
    fn commits(&mut self, session: Handle) -> Result<Vec<RecordedCommit>, StoreError>;

    /// The branches `session` had checked out in the checkout with Git folder `folder`.
    fn branches(&mut self, session: Handle, folder: &Folder) -> Result<Vec<String>, StoreError>;

    /// The changes recorded in the checkout with Git folder `folder`.
    fn changes(&mut self, folder: &Folder) -> Result<Vec<RecordedChange>, StoreError>;

    /// The commits of the repository with common Git folder `common_dir` recorded merged.
    fn merged(&mut self, common_dir: &Path) -> Result<HashSet<Oid>, StoreError>;

    /// Record `commits` of the repository with common Git folder `common_dir` merged, so no
    /// look asks about them again.
    fn record_merged(&mut self, common_dir: &Path, commits: &[Oid]) -> Result<(), SaveError>;

    /// The pull requests `watch_pull_request` recorded for `session`.
    fn watched(&mut self, session: Handle) -> Result<Vec<PullRef>, StoreError>;

    /// One session, as now recorded.
    fn session(&mut self, handle: Handle) -> Result<Option<Session>, StoreError>;

    /// Record `session`'s work, pull requests and item states, its `crew`'s item states, and
    /// the events it raised, in one transaction, if what the caller decided from is still
    /// recorded: the [`Basis`] it read. A subagent's session is never recorded on its own.
    /// Returns whether it was recorded: anything recorded meanwhile, a declaration, another
    /// look's result, a new link or a launch of the session, wins, and the next look decides
    /// again. A `Finished` event raised while no launch of it is `running` is marked taken by
    /// its session process at once, so resuming it later to read it never ends it.
    fn save_work(
        &mut self,
        session: &mut Session,
        crew: &[&Session],
        read: &Basis,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, SaveError>;
}

/// What a decision about one session read: its work, its links and its crew's, with the state
/// each item was seen in, and its launches and its crew's with their endings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    work: State,
    links: Vec<Link>,
    launches: Vec<(TypedUuid<Launch>, Option<Handle>, LaunchState)>,
}

impl Basis {
    /// What deciding about `session` reads of it, of its `crew`, every session opened with
    /// `--parent` it however deep, and of `launches`, which holds at least theirs.
    pub fn of(session: &Session, crew: &[&Session], launches: &[Launch]) -> Self {
        let crew: Vec<&Session> = crew
            .iter()
            .copied()
            .sorted_by_key(|s| s.id().to_string())
            .collect();
        let ids: HashSet<Handle> = std::iter::once(session.id())
            .chain(crew.iter().map(|s| s.id()))
            .collect();
        Self {
            work: session.work().clone(),
            links: session.held_links(&crew).cloned().collect(),
            launches: states(
                launches
                    .iter()
                    .filter(|l| l.runs_for().is_some_and(|h| ids.contains(&h))),
            ),
        }
    }
}

/// TJ's records of sessions' work couldn't be read.
#[derive(Debug, Error)]
pub enum StoreError {
    /// No session is recorded with this handle.
    #[error("session {0} is not recorded")]
    NotFound(Handle),
    /// The records couldn't be read.
    #[error("cannot read TJ's records of sessions' work")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// TJ's records of sessions' work refused a write.
#[derive(Debug, Error)]
pub enum SaveError {
    /// No session is recorded with this handle.
    #[error("session {0} is not recorded")]
    NotFound(Handle),
    /// The write conflicts with what is recorded.
    #[error("TJ's records of sessions' work refused a conflicting change")]
    Conflict(#[source] Box<dyn Error + Send + Sync>),
    /// The records couldn't be read or written.
    #[error("cannot write TJ's records of sessions' work")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

impl From<StoreError> for SaveError {
    /// A read the write needed failed.
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(handle) => Self::NotFound(handle),
            StoreError::Unavailable(source) => Self::Unavailable(source),
        }
    }
}
