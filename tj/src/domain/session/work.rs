//! A session's work: whether it is finished and how, which pull requests are its own, each
//! worktree's starter and the commits that are a session's own.

/// The Git boundary a look reads.
pub mod ports;
/// The look over a repository's checkouts and GitHub, and `tj finish`.
pub mod service;

use std::{
    collections::{HashMap, HashSet},
    fmt,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use itertools::Itertools as _;
use thiserror::Error;

use super::{Handle, Launch, LaunchState, Session, SystemBoot, ports::Processes};
use crate::domain::{
    forge::{Oid, RepositoryId},
    tracker::Reference,
};

/// The folder every worktree TJ may own lives in, inside a checkout.
const WORKTREES: &str = ".worktrees";

/// How many changed paths a leftover names before it counts the rest.
const SHOWN_CHANGES: usize = 5;

/// Whether a session's work is finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Recorded before TJ tracked work, and ended before then.
    Unknown,
    /// No work of its own.
    Untracked,
    /// Work of its own, and no outcome holds.
    Unfinished,
    /// An outcome holds.
    Finished {
        /// When TJ recorded it.
        at: DateTime<Utc>,
        /// How it finished.
        outcome: Outcome,
    },
}

impl State {
    /// The name the store and the commands use.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Untracked => "untracked",
            Self::Unfinished => "unfinished",
            Self::Finished { .. } => "finished",
        }
    }
}

/// How a session's work finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Its pull requests merged or closed, at least one merged, and nothing was left.
    Merged {
        /// The head of the last of its pull requests that merged.
        head: Oid,
    },
    /// Its item closed after it was linked, it had no pull request, and nothing was left.
    ItemClosed {
        /// The closed item.
        item: Reference,
    },
    /// You or its agent declared it finished.
    Declared {
        /// Who declared it.
        by: Declarer,
        /// The line given with the declaration.
        summary: Option<Summary>,
    },
}

impl Outcome {
    /// The name the store and the commands use.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Merged { .. } => "merged",
            Self::ItemClosed { .. } => "item-closed",
            Self::Declared { .. } => "declared",
        }
    }
}

/// Who declared a session's work finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Declarer {
    /// You, with `tj finish` once nothing is left, or with `tj finish --abandon`.
    You,
    /// Its agent, with TJ's `finish` tool, once nothing is left.
    Agent,
}

impl Declarer {
    /// The name the store uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::You => "you",
            Self::Agent => "agent",
        }
    }

    /// The declarer the store names.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "you" => Some(Self::You),
            "agent" => Some(Self::Agent),
            _ => None,
        }
    }
}

/// The one line given when work is declared finished: visible text, at most 200 characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Summary(String);

/// A summary must be visible text of at most 200 characters.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "a summary is one line of visible text, at most {} characters",
    Summary::LIMIT
)]
pub struct SummaryError;

impl Summary {
    /// The most characters a summary may have.
    pub const LIMIT: usize = 200;

    /// Accept one line of visible text of at most [`Summary::LIMIT`] characters.
    pub fn parse(text: &str) -> Result<Self, SummaryError> {
        let text = text.trim();
        if text.is_empty()
            || text.chars().any(char::is_control)
            || text.chars().count() > Self::LIMIT
        {
            return Err(SummaryError);
        }
        Ok(Self(text.to_owned()))
    }

    /// Borrow the line.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What changed in a session's work, for those that act on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Event {
    /// Its work finished: its session process ends it, and the runtime queues the removal.
    Finished,
    /// Its finished work is unfinished again: the runtime cancels a removal not yet started.
    Reopened,
}

impl Event {
    /// The name the store uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Reopened => "reopened",
        }
    }
}

/// Which of TJ's tools recorded a pull request for its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    /// TJ's `pull_request` tool, which opened it.
    PullRequest,
    /// `watch_pull_request`, which waits for it.
    WatchPullRequest,
}

/// How a pull request became a session's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Link {
    /// One of TJ's tools recorded it for the session.
    Recorded(Tool),
    /// Four sources agreed: its head carried this commit, the session's own.
    Corroborated {
        /// The session's own commit its head carried.
        commit: Oid,
    },
}

/// A pull request that is a session's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pull {
    repository: RepositoryId,
    number: NonZeroU32,
    link: Link,
    linked_at: DateTime<Utc>,
}

impl Pull {
    /// Pull request `number` of the GitHub repository `repository`, linked by `link`.
    pub fn new(
        repository: RepositoryId,
        number: NonZeroU32,
        link: Link,
        linked_at: DateTime<Utc>,
    ) -> Self {
        Self {
            repository,
            number,
            link,
            linked_at,
        }
    }

    /// The repository, by GitHub's ID.
    pub fn repository(&self) -> &RepositoryId {
        &self.repository
    }

    /// Its number in the repository.
    pub fn number(&self) -> NonZeroU32 {
        self.number
    }

    /// How it was linked.
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// When TJ linked it.
    pub fn linked_at(&self) -> DateTime<Utc> {
        self.linked_at
    }

    /// Whether this is pull request `number` of `repository`.
    pub(crate) fn is(&self, repository: &RepositoryId, number: NonZeroU32) -> bool {
        self.repository == *repository && self.number == number
    }
}

/// One `HEAD` log entry of a checkout, as Git wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HeadMove {
    to: Oid,
    at: DateTime<Utc>,
    committed_at: DateTime<Utc>,
    branch: Option<String>,
}

impl HeadMove {
    /// `HEAD` moved to `to` at `at`, whose committer time is `committed_at`, with `branch`
    /// checked out afterwards, or none for a detached `HEAD`.
    pub fn new(
        to: Oid,
        at: DateTime<Utc>,
        committed_at: DateTime<Utc>,
        branch: Option<String>,
    ) -> Self {
        Self {
            to,
            at,
            committed_at,
            branch,
        }
    }

    /// The commit `HEAD` moved to.
    pub fn to(&self) -> &Oid {
        &self.to
    }

    /// When the entry was written, to the second.
    pub fn at(&self) -> DateTime<Utc> {
        self.at
    }

    /// The branch checked out after the move.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// Whether the entry was written in the same second as its commit's committer time: Git
    /// made that commit here, rather than checking out one made before.
    fn made_here(&self) -> bool {
        self.at.timestamp() == self.committed_at.timestamp()
    }
}

/// A session, or a launch not yet bound to one, in a checkout from one time until another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Visit {
    session: Option<Handle>,
    from: DateTime<Utc>,
    until: Option<DateTime<Utc>>,
    branch: Option<String>,
}

impl Visit {
    /// `session`, or an unbound launch, in the checkout from `from` until `until`, or still,
    /// with `branch` checked out when it bound.
    pub fn new(
        session: Option<Handle>,
        from: DateTime<Utc>,
        until: Option<DateTime<Utc>>,
        branch: Option<String>,
    ) -> Self {
        Self {
            session,
            from,
            until,
            branch,
        }
    }

    /// The session, or `None` for a launch not yet bound.
    pub fn session(&self) -> Option<Handle> {
        self.session
    }

    /// When it began.
    pub fn from(&self) -> DateTime<Utc> {
        self.from
    }

    /// Whether it overlaps the second starting at `second`. A `HEAD` log time has whole
    /// seconds, so any part of that second counts.
    fn covers(&self, second: DateTime<Utc>) -> bool {
        self.overlaps(second, second + TimeDelta::seconds(1))
    }

    /// Whether it lasts the whole second starting at `second`, so its session was there
    /// whenever in that second the entry was written.
    fn holds(&self, second: DateTime<Utc>) -> bool {
        self.from <= second
            && self
                .until
                .is_none_or(|until| until >= second + TimeDelta::seconds(1))
    }

    /// Whether it overlaps the span from `from` up to `until`. A visit runs from its start up
    /// to its end, so one that ended at `from` is not in the span, nor one that began at
    /// `until`.
    fn overlaps(&self, from: DateTime<Utc>, until: DateTime<Utc>) -> bool {
        self.from < until && self.until.is_none_or(|end| end > from)
    }
}

/// How long a launch was in its checkout, as far as TJ can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stay {
    /// It is there still: its wrapper runs, or the process table couldn't be read.
    Still,
    /// It left at this time.
    Until(DateTime<Utc>),
    /// It is lost: its wrapper is gone with no ending, and nothing shows when it went. It counts
    /// as still there, and TJ can't date what happened after it went.
    Lost,
}

impl Launch {
    /// The session it runs: its own, or, before it bound one, the session that opened it with
    /// `--parent`. [`Lineage::credits`] gives the main session it works for.
    pub fn runs_for(&self) -> Option<Handle> {
        self.session().or(self.placement().parent)
    }

    /// How long it stayed in its checkout. It left when it ended, or when a later launch of its
    /// session that started its client took the session over, whether or not its wrapper still
    /// runs. A lost one left
    /// before `boot` began if it is of an earlier boot, since nothing from an earlier boot runs
    /// now: its wrapper's boot ID isn't this boot's, or, where the system names no boots, it
    /// was made before this boot began. One of the cutover, which its old launcher should have
    /// ended, left as it began: TJ can't tell when it went, and it began before TJ's first
    /// snapshot.
    pub fn stay(
        &self,
        launches: &[Launch],
        processes: &impl Processes,
        boot: Option<SystemBoot>,
    ) -> Stay {
        let ended = match self.state() {
            LaunchState::Ended { at, .. } => Some(*at),
            _ => None,
        };
        let taken_over = self.session().and_then(|session| {
            launches
                .iter()
                .filter(|later| {
                    later.did_start()
                        && later.session() == Some(session)
                        && later.created_at() > self.created_at()
                })
                .map(Launch::created_at)
                .min()
        });
        if let Some(left) = ended.into_iter().chain(taken_over).min() {
            return Stay::Until(left);
        }
        if self.wrapper().is_running(processes).unwrap_or(true) {
            return Stay::Still;
        }
        if let Some(boot) = boot {
            let earlier = match (self.wrapper().boot(), boot.id()) {
                (Some(started), Some(now)) => started.id() != now,
                _ => self.created_at() < boot.began(),
            };
            if earlier {
                return Stay::Until(boot.began().max(self.created_at()));
            }
        }
        if self.is_cutover() {
            return Stay::Until(self.created_at());
        }
        Stay::Lost
    }
}

impl Session {
    /// Whether a launch of it, not a subagent's, runs now.
    pub fn runs(&self, launches: &[Launch], processes: &impl Processes) -> bool {
        launches.iter().any(|l| {
            l.session() == Some(self.id())
                && !matches!(l.state(), LaunchState::Ended { .. })
                && l.wrapper().is_running(processes).unwrap_or(true)
        })
    }

    /// Whether a launch of it, or of a subagent of its `lineage` however deep, that started its
    /// client ran after `at`: it began after then, or was still there then, as
    /// [`Launch::stay`] tells. A lost one may have been.
    pub fn ran_after(
        &self,
        lineage: &Lineage,
        at: DateTime<Utc>,
        launches: &[Launch],
        processes: &impl Processes,
        boot: Option<SystemBoot>,
    ) -> bool {
        launches
            .iter()
            .filter(|l| l.did_start() && lineage.credits(l) == Some(self.id()))
            .any(|l| {
                l.created_at() > at
                    || match l.stay(launches, processes, boot) {
                        Stay::Still | Stay::Lost => true,
                        Stay::Until(left) => left > at,
                    }
            })
    }
}

/// Who opened whom with `--parent`, among the recorded sessions: a subagent's session belongs
/// to the main session at the top of its line, whose work its links, watched pull requests and
/// launches count toward. A `--parent` that names no recorded session, as an earlier build
/// allowed, ends the line: the session it opened is a main session.
#[derive(Debug, Default)]
pub struct Lineage {
    parents: HashMap<Handle, Handle>,
}

impl Lineage {
    /// The lineage of `sessions`, as far as their parents are among them.
    pub fn of<'s>(sessions: impl IntoIterator<Item = &'s Session>) -> Self {
        let sessions: Vec<&Session> = sessions.into_iter().collect();
        let recorded: HashSet<Handle> = sessions.iter().map(|s| s.id()).collect();
        Self {
            parents: sessions
                .iter()
                .filter_map(|s| Some((s.id(), s.parent()?)))
                .filter(|(_, parent)| recorded.contains(parent))
                .collect(),
        }
    }

    /// The main session `launch` works for: that of the session it runs, however deep.
    pub fn credits(&self, launch: &Launch) -> Option<Handle> {
        launch.runs_for().map(|h| self.main(h))
    }

    /// The main session `session` belongs to: its furthest ancestor through `--parent`, itself
    /// when it has none. A loop of parents ends the walk at the session it started from.
    pub fn main(&self, session: Handle) -> Handle {
        let mut seen = HashSet::from([session]);
        let mut at = session;
        while let Some(parent) = self.parents.get(&at) {
            if !seen.insert(*parent) {
                return session;
            }
            at = *parent;
        }
        at
    }

    /// Whether `session` descends from `ancestor` through `--parent`, however deep. No session
    /// descends from itself, even where parents loop.
    pub fn descends(&self, session: Handle, ancestor: Handle) -> bool {
        if session == ancestor {
            return false;
        }
        let mut seen = HashSet::from([session]);
        let mut at = session;
        while let Some(parent) = self.parents.get(&at) {
            if *parent == ancestor {
                return true;
            }
            if !seen.insert(*parent) {
                return false;
            }
            at = *parent;
        }
        false
    }
}

impl Session {
    /// Its crew among `sessions`: every session opened with `--parent` it, and theirs, however
    /// deep, in the order of `sessions`. Their links and watched pull requests count as its own.
    pub fn crew<'s>(&self, sessions: &[&'s Session]) -> Vec<&'s Session> {
        let lineage = Lineage::of(sessions.iter().copied());
        sessions
            .iter()
            .copied()
            .filter(|s| lineage.descends(s.id(), self.id()))
            .collect()
    }

    /// The links it holds: its own, and those of its `crew`.
    pub fn held_links<'s>(&'s self, crew: &[&'s Session]) -> impl Iterator<Item = &'s super::Link> {
        self.links()
            .iter()
            .chain(crew.iter().flat_map(|s| s.links()))
    }

    /// The items it holds with its crew among `sessions`, not recorded closed, whose main
    /// sessions of `sessions` have all finished: what `tj finish` lists for items GitHub wasn't
    /// asked about.
    pub fn recorded_open(&self, sessions: &[&Session]) -> Vec<Reference> {
        let crew = self.crew(sessions);
        let mut items: Vec<Reference> = Vec::new();
        for link in self
            .held_links(&crew)
            .filter(|link| link.seen_open() != Some(false))
        {
            if !items.contains(link.item()) && all_finished(link.item(), sessions) {
                items.push(link.item().clone());
            }
        }
        items
    }
}

/// Whether every main session of `sessions` holding `item` has finished. A subagent's session
/// holds none: its links are its main session's.
pub fn all_finished(item: &Reference, sessions: &[&Session]) -> bool {
    let lineage = Lineage::of(sessions.iter().copied());
    let holders: HashSet<Handle> = sessions
        .iter()
        .filter(|s| s.links().iter().any(|l| l.item() == item))
        .map(|s| lineage.main(s.id()))
        .collect();
    sessions
        .iter()
        .filter(|s| holders.contains(&s.id()))
        .all(|s| matches!(s.work(), State::Finished { .. }))
}

/// The sessions present in a span, as visits record them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Nobody.
    Nobody,
    /// This one session and nobody else.
    Alone(Handle),
    /// More than one, or a launch not yet bound.
    Several,
}

impl Presence {
    /// Who the `visits` that pass `present` put there.
    fn of<'v>(visits: impl IntoIterator<Item = &'v Visit>) -> Self {
        let mut found = Self::Nobody;
        for visit in visits {
            found = match (found, visit.session) {
                (Self::Nobody, Some(session)) => Self::Alone(session),
                (Self::Alone(alone), Some(session)) if alone == session => found,
                _ => return Self::Several,
            };
        }
        found
    }

    /// Who was in a checkout throughout the span from `from` up to `until`:
    /// [`Presence::Alone`] only when one session's visits, one after another, cover the whole
    /// span and nobody else was there at any time in it.
    pub fn throughout(visits: &[Visit], from: DateTime<Utc>, until: DateTime<Utc>) -> Self {
        let mut present: Vec<&Visit> = visits.iter().filter(|v| v.overlaps(from, until)).collect();
        present.sort_by_key(|v| v.from);
        match Self::of(present.iter().copied()) {
            Self::Alone(session) if Self::covered(&present, from, until) => Self::Alone(session),
            Self::Alone(_) => Self::Several,
            other => other,
        }
    }

    /// Whether `visits`, by start, cover the span from `from` up to `until` with no gap.
    fn covered(visits: &[&Visit], from: DateTime<Utc>, until: DateTime<Utc>) -> bool {
        let mut reached = from;
        for visit in visits {
            if visit.from > reached {
                return false;
            }
            match visit.until {
                None => return true,
                Some(end) => reached = reached.max(end),
            }
            if reached >= until {
                return true;
            }
        }
        false
    }
}

/// A commit a session made in a checkout, as TJ recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Commit {
    oid: Oid,
    branch: Option<String>,
    committed_at: DateTime<Utc>,
    shared: bool,
}

impl Commit {
    /// Commit `oid`, made on `branch` at `committed_at`, while its session was alone in the
    /// checkout or, if `shared`, one of several.
    pub fn new(
        oid: Oid,
        branch: Option<String>,
        committed_at: DateTime<Utc>,
        shared: bool,
    ) -> Self {
        Self {
            oid,
            branch,
            committed_at,
            shared,
        }
    }

    /// The commit.
    pub fn oid(&self) -> &Oid {
        &self.oid
    }

    /// The branch checked out when it was made.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// Its committer time.
    pub fn committed_at(&self) -> DateTime<Utc> {
        self.committed_at
    }

    /// Whether another session was in the checkout too when it was made.
    pub fn is_shared(&self) -> bool {
        self.shared
    }
}

/// What tells a Git folder from one made again at its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Birth {
    /// When Git made it, as the file system records.
    At(DateTime<Utc>),
    /// On a file system that records no creation time, its device and inode, which a folder
    /// made again gets new.
    Inode {
        /// The device holding it.
        device: u64,
        /// Its inode on that device.
        inode: u64,
    },
}

/// A checkout's Git folder and its [`Birth`], which together identify a worktree: one made again
/// at the same path has a new folder. With them, its repository's common Git folder, which
/// outlives a worktree removed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folder {
    git_dir: PathBuf,
    common_dir: PathBuf,
    birth: Birth,
}

impl Folder {
    /// The Git folder `git_dir` of the repository whose common Git folder is `common_dir`, told
    /// from another at its path by `birth`.
    pub fn new(git_dir: PathBuf, common_dir: PathBuf, birth: Birth) -> Self {
        Self {
            git_dir,
            common_dir,
            birth,
        }
    }

    /// The Git folder.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Its repository's common Git folder.
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    /// What tells it from another folder at its path.
    pub fn birth(&self) -> Birth {
        self.birth
    }

    /// When Git made it, where the file system records it. Without it, every launch at its path
    /// counts as in it.
    pub fn created_at(&self) -> Option<DateTime<Utc>> {
        match self.birth {
            Birth::At(at) => Some(at),
            Birth::Inode { .. } => None,
        }
    }

    /// Whether something that began at `at` began since Git made it, as far as TJ can tell.
    pub fn holds(&self, at: DateTime<Utc>) -> bool {
        self.created_at().is_none_or(|made| at >= made)
    }
}

/// The last `HEAD` log entry TJ read in a checkout, by its time and commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogPosition {
    at: DateTime<Utc>,
    oid: Oid,
}

impl LogPosition {
    /// The entry written at `at`, moving to `oid`.
    pub fn new(at: DateTime<Utc>, oid: Oid) -> Self {
        Self { at, oid }
    }

    /// When it was written.
    pub fn at(&self) -> DateTime<Utc> {
        self.at
    }

    /// The commit it moved to.
    pub fn oid(&self) -> &Oid {
        &self.oid
    }
}

/// A checkout TJ reads: a worktree under `.worktrees/`, which has one starter, or a checkout
/// outside it, which is yours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    path: PathBuf,
    folder: Folder,
    branch: Option<String>,
    head: Option<Oid>,
    starter: Option<Handle>,
    read: Option<LogPosition>,
    seen_at: Option<DateTime<Utc>>,
}

impl Worktree {
    /// A checkout TJ hasn't read before.
    pub fn found(path: PathBuf, folder: Folder) -> Self {
        Self {
            path,
            folder,
            branch: None,
            head: None,
            starter: None,
            read: None,
            seen_at: None,
        }
    }

    /// Rebuild a recorded checkout.
    pub(crate) fn restore(
        path: PathBuf,
        folder: Folder,
        branch: Option<String>,
        head: Option<Oid>,
        starter: Option<Handle>,
        read: Option<LogPosition>,
        seen_at: DateTime<Utc>,
    ) -> Self {
        Self {
            path,
            folder,
            branch,
            head,
            starter,
            read,
            seen_at: Some(seen_at),
        }
    }

    /// Whether `path` is a worktree under a checkout's `.worktrees/`, the only place TJ counts
    /// commits as a session's work.
    pub fn is_under_worktrees(path: &Path) -> bool {
        path.parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == WORKTREES)
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its Git folder, which identifies it.
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// The branch it had checked out when TJ last read it.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// Its `HEAD` when TJ last read it.
    pub fn head(&self) -> Option<&Oid> {
        self.head.as_ref()
    }

    /// The first session TJ launched in it since Git made it, if it is under `.worktrees/`.
    pub fn starter(&self) -> Option<Handle> {
        self.starter
    }

    /// The last `HEAD` log entry TJ read.
    pub fn last_read(&self) -> Option<&LogPosition> {
        self.read.as_ref()
    }

    /// When TJ last read it, or `None` before the first time.
    pub fn seen_at(&self) -> Option<DateTime<Utc>> {
        self.seen_at
    }

    /// Whether it is under `.worktrees/`.
    pub fn is_tjs(&self) -> bool {
        Self::is_under_worktrees(&self.path)
    }

    /// Set its starter from `visits` once: the session of the first launch since Git made the
    /// folder, if that launch began its session (`began`). A first launch still running unbound,
    /// as a new Codex session is until its first conversation, leaves it undecided until it
    /// binds; one that ended without binding is skipped. A worktree outside `.worktrees/`, or
    /// whose first launch resumed a session, has none.
    pub fn start(&mut self, visits: &[Visit], began: impl Fn(&Visit) -> bool) {
        if self.starter.is_some() || !self.is_tjs() {
            return;
        }
        let mut since: Vec<&Visit> = visits
            .iter()
            .filter(|visit| self.folder.holds(visit.from))
            .collect();
        since.sort_by_key(|visit| visit.from);
        for visit in since {
            match visit.session {
                Some(session) => {
                    if began(visit) {
                        self.starter = Some(session);
                    }
                    return;
                }
                None if visit.until.is_none() => return,
                None => {}
            }
        }
    }

    /// The entries of `moves`, oldest first, that TJ hasn't read: those after the last entry it
    /// read, found by its time and commit. If that entry has expired, those written after it.
    pub fn unread<'m>(&self, moves: &'m [HeadMove]) -> &'m [HeadMove] {
        let Some(read) = &self.read else {
            return moves;
        };
        let start = match moves
            .iter()
            .rposition(|m| m.at == read.at && m.to == read.oid)
        {
            Some(found) => found + 1,
            None => moves.partition_point(|m| m.at <= read.at),
        };
        &moves[start..]
    }

    /// Record what TJ read at `now`: its branch and `HEAD`, and the last of `moves`.
    pub fn read(
        &mut self,
        branch: Option<String>,
        head: Option<Oid>,
        moves: &[HeadMove],
        now: DateTime<Utc>,
    ) {
        self.branch = branch;
        self.head = head;
        self.seen_at = Some(now);
        if let Some(last) = moves.last() {
            self.read = Some(LogPosition::new(last.at, last.to.clone()));
        }
    }

    /// The commits `moves` show made here, each with the session that made it: its own when it
    /// was the only session here, shared with each session here otherwise. A commit made while
    /// nobody, or only a launch not yet bound, was here is nobody's. Visits count a subagent as
    /// its parent already.
    pub fn commits(&self, moves: &[HeadMove], visits: &[Visit]) -> Vec<(Handle, Commit)> {
        let mut found = Vec::new();
        for entry in moves.iter().filter(|m| m.made_here()) {
            let present: Vec<&Visit> = visits.iter().filter(|v| v.covers(entry.at)).collect();
            // Alone only if its session was there for the whole second. In a second it began
            // or ended in, the entry may have come before it arrived or after it left, so the
            // commit counts as work but never as its own.
            let shared = match Presence::of(present.iter().copied()) {
                Presence::Nobody => continue,
                Presence::Alone(_) => !present.iter().any(|v| v.holds(entry.at)),
                Presence::Several => true,
            };
            let mut sessions: Vec<Handle> = present.iter().filter_map(|v| v.session).collect();
            sessions.dedup();
            for session in sessions {
                found.push((
                    session,
                    Commit::new(
                        entry.to.clone(),
                        entry.branch.clone(),
                        entry.committed_at,
                        shared,
                    ),
                ));
            }
        }
        found
    }

    /// The branches each session had checked out here while it was here: the one each visit
    /// began on, and each one `moves` checked out during it.
    pub fn branches(&self, moves: &[HeadMove], visits: &[Visit]) -> Vec<(Handle, String)> {
        let mut found = Vec::new();
        for visit in visits {
            let Some(session) = visit.session else {
                continue;
            };
            let during = moves.iter().filter(|m| visit.holds(m.at));
            for branch in visit
                .branch
                .iter()
                .chain(during.filter_map(|m| m.branch.as_ref()))
            {
                if !found.iter().any(|(s, b)| *s == session && b == branch) {
                    found.push((session, branch.clone()));
                }
            }
        }
        found
    }
}

/// What a checkout still holds of a session's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Leftover {
    /// Changes not committed, or a merge, rebase or similar in progress, by path or operation.
    Changes(Vec<String>),
    /// Its `HEAD`, which no merged pull request and not the default branch holds.
    Head(Oid),
    /// Commits made there while the session was alone, on no remote and not merged.
    Commits(Vec<Oid>),
}

impl fmt::Display for Leftover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changes(paths) => {
                let count = paths.len();
                let noun = if count == 1 { "change" } else { "changes" };
                write!(f, "{count} {noun} not committed: ")?;
                write!(f, "{}", paths.iter().take(SHOWN_CHANGES).join(", "))?;
                if count > SHOWN_CHANGES {
                    write!(f, " and {} more", count - SHOWN_CHANGES)?;
                }
                Ok(())
            }
            Self::Head(head) => write!(f, "HEAD {} is not merged", head.short()),
            Self::Commits(commits) if commits.len() == 1 => {
                write!(f, "1 commit on no remote and not merged")
            }
            Self::Commits(commits) => {
                write!(f, "{} commits on no remote and not merged", commits.len())
            }
        }
    }
}

/// Everything "nothing left" checks, each listed. Work finishes by a merge or its item only
/// when this is nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    open: Vec<NonZeroU32>,
    commits: Vec<Oid>,
    worktrees: Vec<(PathBuf, Leftover)>,
    checkouts: Vec<(PathBuf, Leftover)>,
    unknown: Vec<String>,
}

impl Left {
    /// The session's pull request `number` is open.
    pub fn open(&mut self, number: NonZeroU32) {
        self.open.push(number);
    }

    /// Its own or shared commit `oid`, which a branch or `HEAD` still reaches, isn't merged.
    pub fn commit(&mut self, oid: Oid) {
        if !self.commits.contains(&oid) {
            self.commits.push(oid);
        }
    }

    /// A worktree under `.worktrees/` it was in holds `leftover`.
    pub fn worktree(&mut self, path: PathBuf, leftover: Leftover) {
        self.worktrees.push((path, leftover));
    }

    /// A checkout outside `.worktrees/` holds `leftover`, left there while it was alone.
    pub fn checkout(&mut self, path: PathBuf, leftover: Leftover) {
        self.checkouts.push((path, leftover));
    }

    /// A fact couldn't be read, so nothing left can't be proven.
    pub fn unknown(&mut self, fact: String) {
        self.unknown.push(fact);
    }

    /// Whether nothing is left.
    pub fn is_nothing(&self) -> bool {
        !self.has_work() && self.unknown.is_empty()
    }

    /// Whether something left holds a declaration, yours or its agent's: an open pull request,
    /// a commit not merged or a change in a worktree under `.worktrees/`, or a fact that
    /// couldn't be read. What is left in a checkout outside `.worktrees/` is listed, not held.
    pub fn holds_declaration(&self) -> bool {
        !(self.open.is_empty()
            && self.commits.is_empty()
            && self.worktrees.is_empty()
            && self.unknown.is_empty())
    }

    /// Whether work is left, apart from facts that couldn't be read. Only work reopens
    /// finished work: a fact TJ can't read holds an automatic finish, but never undoes one.
    pub fn has_work(&self) -> bool {
        !(self.open.is_empty()
            && self.commits.is_empty()
            && self.worktrees.is_empty()
            && self.checkouts.is_empty())
    }

    /// Its open pull requests, by number.
    pub fn open_pulls(&self) -> &[NonZeroU32] {
        &self.open
    }

    /// Its own and shared commits not yet merged.
    pub fn commits(&self) -> &[Oid] {
        &self.commits
    }

    /// Worktrees under `.worktrees/` holding something of its.
    pub fn worktrees(&self) -> &[(PathBuf, Leftover)] {
        &self.worktrees
    }

    /// Checkouts outside `.worktrees/` holding what it left there.
    pub fn checkouts(&self) -> &[(PathBuf, Leftover)] {
        &self.checkouts
    }

    /// Facts that couldn't be read.
    pub fn unknowns(&self) -> &[String] {
        &self.unknown
    }
}

/// Work could not be recorded finished.
#[derive(Debug, Error)]
pub enum FinishError {
    /// It is already finished.
    #[error("session {0} is already finished")]
    AlreadyFinished(Handle),
    /// Something is left, so a merge or its item can't finish it.
    #[error("session {0} has work left")]
    Left(Handle, Box<Left>),
}

/// Only finished work can be unfinished again.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("session {0} is not finished")]
pub struct NotFinished(pub Handle);

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, second).unwrap()
    }

    fn oid(c: char) -> Oid {
        Oid::parse(&c.to_string().repeat(40)).unwrap()
    }

    #[test]
    fn a_subagent_however_deep_belongs_to_the_main_session_at_the_top_of_its_line() {
        let lineage = Lineage {
            parents: HashMap::from([(session(3), session(2)), (session(2), session(1))]),
        };
        assert_eq!(lineage.main(session(3)), session(1));
        assert_eq!(lineage.main(session(1)), session(1));
        assert!(lineage.descends(session(3), session(1)));
        assert!(lineage.descends(session(3), session(2)));
        assert!(!lineage.descends(session(1), session(3)));
        assert!(!lineage.descends(session(1), session(1)));
    }

    #[test]
    fn a_loop_of_parents_ends_the_walk() {
        let lineage = Lineage {
            parents: HashMap::from([(session(1), session(2)), (session(2), session(1))]),
        };
        assert_eq!(lineage.main(session(1)), session(1));
        assert!(lineage.descends(session(1), session(2)));
        assert!(!lineage.descends(session(1), session(1)));
    }

    fn session(n: u8) -> Handle {
        Handle::parse(&format!("codex:019a0000-0000-7000-8000-0000000000{n:02}")).unwrap()
    }

    fn visit(n: u8, from: u32, until: Option<u32>) -> Visit {
        Visit::new(
            Some(session(n)),
            at(from),
            until.map(at),
            Some("feature/x".into()),
        )
    }

    fn tree() -> Worktree {
        Worktree::found(
            PathBuf::from("/repo/.worktrees/x"),
            Folder::new(
                PathBuf::from("/repo/.git/worktrees/x"),
                PathBuf::from("/repo/.git"),
                Birth::At(at(0)),
            ),
        )
    }

    /// A commit made at `second`, its entry written then.
    fn made(c: char, second: u32) -> HeadMove {
        HeadMove::new(oid(c), at(second), at(second), Some("feature/x".into()))
    }

    #[test]
    fn own_commits_are_those_made_here_while_the_session_was_alone() {
        let moves = [
            made('a', 10),
            // A checkout of a commit made earlier, or one replayed keeping its old times.
            HeadMove::new(oid('b'), at(20), at(5), Some("feature/x".into())),
            made('c', 30),
        ];
        let visits = [visit(1, 5, Some(25)), visit(2, 28, None)];
        let commits = tree().commits(&moves, &visits);
        assert_eq!(
            commits,
            [
                (
                    session(1),
                    Commit::new(oid('a'), Some("feature/x".into()), at(10), false)
                ),
                (
                    session(2),
                    Commit::new(oid('c'), Some("feature/x".into()), at(30), false)
                ),
            ]
        );
    }

    #[test]
    fn a_commit_made_while_two_sessions_were_there_is_shared_by_both() {
        let visits = [visit(1, 5, None), visit(2, 8, Some(12))];
        let commits = tree().commits(&[made('a', 10), made('b', 20)], &visits);
        assert_eq!(commits.len(), 3);
        assert!(
            commits[..2]
                .iter()
                .all(|(_, c)| c.is_shared() && *c.oid() == oid('a'))
        );
        assert_eq!(commits[2].0, session(1));
        assert!(!commits[2].1.is_shared());
    }

    #[test]
    fn a_commit_made_beside_an_unbound_launch_or_by_nobody_belongs_to_no_one_alone() {
        let unbound = Visit::new(None, at(5), None, None);
        let commits = tree().commits(&[made('a', 10)], &[visit(1, 5, None), unbound]);
        assert!(commits.iter().all(|(_, c)| c.is_shared()));
        assert_eq!(tree().commits(&[made('a', 10)], &[]), Vec::new());
    }

    #[test]
    fn a_commit_in_the_second_a_visit_began_or_ended_is_work_but_not_its_own() {
        let late = Visit::new(
            Some(session(1)),
            at(10) + TimeDelta::milliseconds(500),
            None,
            None,
        );
        let early = Visit::new(
            Some(session(2)),
            at(1),
            Some(at(20) + TimeDelta::milliseconds(500)),
            None,
        );
        let commits = tree().commits(&[made('a', 10), made('b', 20)], &[late]);
        assert_eq!(commits.len(), 2);
        assert!(commits[0].1.is_shared(), "it may predate the visit");
        let commits = tree().commits(&[made('b', 20)], &[early]);
        assert!(commits[0].1.is_shared(), "it may come after the visit");
        let commits = tree().commits(&[made('a', 10)], &[visit(1, 10, None)]);
        assert!(!commits[0].1.is_shared(), "a whole second counts");
    }

    #[test]
    fn unread_moves_follow_the_last_entry_read_even_once_older_ones_expired() {
        let moves = [made('a', 10), made('b', 20), made('c', 30)];
        let mut tree = tree();
        assert_eq!(tree.unread(&moves).len(), 3);
        tree.read(None, None, &moves[..2], at(40));
        assert_eq!(tree.unread(&moves), &moves[2..]);
        // The entry read expired with those before it.
        assert_eq!(tree.unread(&moves[2..]), &moves[2..]);
    }

    #[test]
    fn a_folder_without_a_creation_time_holds_every_launch_at_its_path() {
        let made = Folder::new(PathBuf::from("/g"), PathBuf::from("/g"), Birth::At(at(10)));
        assert!(!made.holds(at(5)));
        assert!(made.holds(at(10)));
        let inode = Folder::new(
            PathBuf::from("/g"),
            PathBuf::from("/g"),
            Birth::Inode {
                device: 1,
                inode: 2,
            },
        );
        assert_eq!(inode.created_at(), None);
        assert!(inode.holds(at(0)));
        let again = Folder::new(
            PathBuf::from("/g"),
            PathBuf::from("/g"),
            Birth::Inode {
                device: 1,
                inode: 3,
            },
        );
        assert_ne!(inode, again, "a folder made again is another folder");
    }

    #[test]
    fn the_starter_is_the_first_session_launched_since_git_made_the_worktree() {
        let mut fresh = tree();
        fresh.start(&[visit(2, 20, None), visit(1, 10, None)], |_| true);
        assert_eq!(fresh.starter(), Some(session(1)));
        fresh.start(&[visit(3, 5, None)], |_| true);
        assert_eq!(fresh.starter(), Some(session(1)), "a starter never changes");

        let mut resumed = tree();
        resumed.start(&[visit(1, 10, None)], |_| false);
        assert_eq!(resumed.starter(), None);

        let mut outside = Worktree::found(
            PathBuf::from("/repo"),
            Folder::new(
                PathBuf::from("/repo/.git"),
                PathBuf::from("/repo/.git"),
                Birth::At(at(0)),
            ),
        );
        outside.start(&[visit(1, 10, None)], |_| true);
        assert_eq!(outside.starter(), None);

        let mut unbound_first = tree();
        let never_bound = Visit::new(None, at(5), Some(at(8)), None);
        unbound_first.start(&[never_bound, visit(2, 10, None)], |_| true);
        assert_eq!(
            unbound_first.starter(),
            Some(session(2)),
            "a launch that ended without binding starts nothing"
        );

        let mut waiting = tree();
        let binding = Visit::new(None, at(5), None, None);
        waiting.start(&[binding, visit(2, 10, None)], |_| true);
        assert_eq!(
            waiting.starter(),
            None,
            "undecided until the first launch binds"
        );
        waiting.start(&[visit(1, 5, None), visit(2, 10, None)], |_| true);
        assert_eq!(waiting.starter(), Some(session(1)));
    }

    #[test]
    fn branches_are_those_each_visit_began_on_or_checked_out() {
        let moves = [HeadMove::new(oid('a'), at(12), at(1), Some("fix/y".into()))];
        let branches = tree().branches(&moves, &[visit(1, 10, None)]);
        assert_eq!(
            branches,
            [
                (session(1), "feature/x".to_owned()),
                (session(1), "fix/y".to_owned())
            ]
        );
    }

    #[test]
    fn a_change_dates_to_a_session_only_if_it_was_there_alone_throughout() {
        let visits = [visit(1, 10, None)];
        assert_eq!(
            Presence::throughout(&visits, at(20), at(30)),
            Presence::Alone(session(1))
        );
        assert_eq!(
            Presence::throughout(&visits, at(5), at(30)),
            Presence::Several
        );
        let both = [visit(1, 10, None), visit(2, 25, Some(26))];
        assert_eq!(
            Presence::throughout(&both, at(20), at(30)),
            Presence::Several
        );
        assert_eq!(Presence::throughout(&[], at(20), at(30)), Presence::Nobody);
    }

    #[test]
    fn a_visit_that_ended_as_a_span_began_is_not_in_it() {
        // Session 1 ended at the snapshot that began the span; session 2 was there throughout.
        let visits = [visit(1, 5, Some(20)), visit(2, 10, Some(30))];
        assert_eq!(
            Presence::throughout(&visits, at(20), at(30)),
            Presence::Alone(session(2))
        );
        // One that began as the span ended is not in it either.
        let later = [visit(2, 10, Some(30)), visit(1, 30, None)];
        assert_eq!(
            Presence::throughout(&later, at(20), at(30)),
            Presence::Alone(session(2))
        );
        // Nor in a commit's second that its visit ended at the start of.
        let ended = tree().commits(
            &[made('a', 20)],
            &[visit(1, 5, Some(20)), visit(2, 10, None)],
        );
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].0, session(2));
    }

    #[test]
    fn a_session_resumed_in_the_checkout_was_there_throughout() {
        let resumed = [visit(1, 5, Some(20)), visit(1, 20, None)];
        assert_eq!(
            Presence::throughout(&resumed, at(10), at(30)),
            Presence::Alone(session(1))
        );
        let gap = [visit(1, 5, Some(18)), visit(1, 20, None)];
        assert_eq!(
            Presence::throughout(&gap, at(10), at(30)),
            Presence::Several
        );
    }

    /// A process table where nothing runs.
    struct Empty;

    impl Processes for Empty {
        fn started_at(
            &self,
            _pid: u32,
        ) -> Result<Option<DateTime<Utc>>, super::super::ports::ProcessTableError> {
            Ok(None)
        }
    }

    /// A launch of session `n` created at `second`, its wrapper started in boot `boot`, if the
    /// system reports boots.
    fn launch(n: u8, second: u32, boot: Option<u128>, cutover: bool) -> Launch {
        use super::super::{Boot, Host, Placement, Wrapper};
        use newtype_uuid::{GenericUuid, TypedUuid};
        Launch::restore(
            TypedUuid::from_untyped_uuid(uuid::Uuid::from_u128(u128::from(second))),
            Placement {
                host: Host::Codex,
                cwd: PathBuf::from("/repo"),
                worktree: Some(PathBuf::from("/repo")),
                terminal: None,
                title: None,
                item: None,
                parent: None,
            },
            Wrapper::new(
                7,
                at(second),
                boot.map(|boot| Boot::new(uuid::Uuid::from_u128(boot), 1)),
            ),
            at(second),
            Some((session(n), None)),
            LaunchState::Open,
            cutover,
        )
        .unwrap()
    }

    #[test]
    fn a_lost_launch_counts_as_there_until_something_shows_it_went() {
        let now = Some(SystemBoot::new(Some(uuid::Uuid::from_u128(2)), at(40)));
        let lost = launch(1, 10, Some(2), false);
        assert_eq!(
            lost.stay(std::slice::from_ref(&lost), &Empty, now),
            Stay::Lost
        );
        // A later launch of its session took it over, as resuming after a power cut does.
        let resumed = launch(1, 30, Some(2), false);
        assert_eq!(
            lost.stay(&[lost.clone(), resumed], &Empty, now),
            Stay::Until(at(30))
        );
        // Its wrapper started in an earlier boot, so it went before this one began.
        let earlier = launch(1, 10, Some(1), false);
        assert_eq!(
            earlier.stay(std::slice::from_ref(&earlier), &Empty, now),
            Stay::Until(at(40))
        );
        assert_eq!(
            earlier.stay(std::slice::from_ref(&earlier), &Empty, None),
            Stay::Lost,
            "a system that reports no boot shows nothing"
        );
        let cutover = launch(1, 10, Some(2), true);
        assert_eq!(
            cutover.stay(std::slice::from_ref(&cutover), &Empty, now),
            Stay::Until(at(10))
        );
        // Without boot IDs, as on macOS and Windows, a launch made before this boot began is
        // of an earlier one.
        let unnamed = Some(SystemBoot::new(None, at(40)));
        let before = launch(1, 10, None, false);
        assert_eq!(
            before.stay(std::slice::from_ref(&before), &Empty, unnamed),
            Stay::Until(at(40))
        );
        let since = launch(1, 50, None, false);
        assert_eq!(
            since.stay(std::slice::from_ref(&since), &Empty, unnamed),
            Stay::Lost
        );
    }

    #[test]
    fn nothing_is_left_only_when_every_list_is_empty() {
        let mut left = Left::default();
        assert!(left.is_nothing());
        left.unknown("GitHub".into());
        assert!(!left.is_nothing());
        assert!(!left.has_work(), "an unknown fact is not work");
        left.open(NonZeroU32::new(5).unwrap());
        assert!(left.has_work());
    }

    #[test]
    fn summaries_are_one_visible_line_of_at_most_200_characters() {
        assert_eq!(Summary::parse(" done ").unwrap().as_str(), "done");
        assert!(Summary::parse(" ").is_err());
        for control in ["a\nb", "a\rb", "a\u{1b}[31mb", "a\tb", "a\u{7f}b"] {
            assert!(Summary::parse(control).is_err(), "{control:?}");
        }
        assert!(Summary::parse(&"x".repeat(201)).is_err());
    }
}
