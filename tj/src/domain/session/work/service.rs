use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use itertools::Itertools;
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    Commit, Declarer, FinishError, Folder, Left, Leftover, Lineage, Link, Outcome, Presence, Pull,
    State, Stay, Summary, Tool, Visit, Worktree, all_finished,
    ports::{
        Basis, Checkout, CheckoutError, Occupancy, Reading, RecordedCommit, Records, Repository,
        SaveError, StaleReading, Store, StoreError, WorktreeError, Worktrees,
    },
};
use crate::domain::{
    forge::{
        self, Oid, PullRef,
        ports::{Answer, Hosted, Observed, Pulls, PullsError, Question},
    },
    session::{
        Handle, Launch, LaunchState, Session, SystemBoot,
        ports::{ProcessTableError, Processes},
    },
    tracker::Reference,
};

/// The look could not be made.
#[derive(Debug, Error)]
pub enum LookError {
    /// The folder is in no Git repository.
    #[error("{} is not in a Git repository", .0.display())]
    NoRepository(PathBuf),
    /// Git couldn't say which repository the folder is in.
    #[error("cannot find the repository of {}", .0.display())]
    Repository(PathBuf, #[source] WorktreeError),
    /// TJ's records of sessions, launches and checkouts couldn't be read.
    #[error("cannot read TJ's records of sessions and checkouts")]
    Records(#[source] StoreError),
    /// What the look read in a checkout couldn't be recorded.
    #[error("cannot record what the look read in a checkout")]
    Reading(#[source] SaveError),
    /// What TJ recorded of one session's work couldn't be read.
    #[error("cannot read TJ's records of session {0}'s work")]
    Session(Handle, #[source] StoreError),
    /// The commits known merged couldn't be read.
    #[error("cannot read the commits known merged")]
    KnownMerged(#[source] StoreError),
    /// The commits found merged couldn't be recorded.
    #[error("cannot record the commits found merged")]
    FoundMerged(#[source] SaveError),
    /// One session's work couldn't be recorded.
    #[error("cannot record session {0}'s work")]
    Save(Handle, #[source] SaveError),
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped the look. What it had recorded stays, each part
    /// whole.
    #[error("the look was stopped")]
    Interrupted,
}

/// Why GitHub or the remote couldn't be asked, so that nothing finished.
#[derive(Debug, Error)]
pub enum Offline {
    /// GitHub couldn't say which of its repositories this is.
    #[error("cannot tell which GitHub repository this is")]
    Identify(#[source] PullsError),
    /// GitHub couldn't be asked about the sessions' work, or its answer couldn't be read.
    #[error("cannot ask GitHub about the sessions' work")]
    Ask(#[source] PullsError),
    /// The remote couldn't be fetched.
    #[error("cannot fetch the remote")]
    Fetch(#[source] WorktreeError),
    /// The remote's default branch couldn't be read once fetched.
    #[error("cannot read the remote's default branch")]
    DefaultBranch(#[source] WorktreeError),
    /// The heads GitHub holds for the pull requests couldn't be fetched.
    #[error("cannot fetch the pull requests' heads")]
    PullHeads(#[source] WorktreeError),
}

/// What one look found about one session.
#[derive(Debug)]
pub struct Verdict {
    /// The session, as now recorded.
    pub session: Session,
    /// What is left of its work, for work the look checked; `None` for work it doesn't check,
    /// or whose record changed while it looked.
    pub left: Option<Left>,
    /// Why its work, unfinished with nothing left, didn't finish.
    pub waiting: Option<Waiting>,
}

/// Why unfinished work with nothing left didn't finish, and so what would finish it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// Its pull requests all closed, and none merged.
    Unmerged,
    /// It has no pull request, and some of the items it holds are open, closed before a look
    /// saw them open, which says nothing of whether its work did it, or can't be checked.
    Items {
        /// Its items GitHub says are open.
        open: Vec<Reference>,
        /// Its items that closed before a look saw them open.
        unseen: Vec<Reference>,
        /// Its items TJ can't ask about, such as another tracker's or another repository's,
        /// which hold it as unknowns do.
        unchecked: Vec<Reference>,
    },
    /// It has no pull request and no item, so only a declaration finishes it.
    Unlinked,
}

/// What one look over a repository found.
#[derive(Debug)]
pub struct Report {
    /// The repository as GitHub knows it, when GitHub answered.
    pub repository: Option<Hosted>,
    /// Why GitHub or the remote couldn't be asked, in which case nothing finished.
    pub offline: Option<Offline>,
    /// Each session of the repository TJ tracks, oldest first.
    pub sessions: Vec<Verdict>,
    /// Open items whose linked sessions have all finished.
    pub open_items: Vec<Reference>,
    /// Sessions TJ has no record of that launches were credited to, whose visits it left out.
    pub unrecorded: Vec<Handle>,
    /// The items this look saw open.
    seen_open: Vec<Reference>,
    /// The items GitHub gave this look a state of.
    answered: Vec<Reference>,
}

impl Report {
    /// Whether GitHub gave this look a state of `item`.
    pub fn answered(&self, item: &Reference) -> bool {
        self.answered.contains(item)
    }

    /// The items this look saw open that every session of `sessions` holding them has
    /// finished, whichever repository each ran in.
    pub fn left_open(&self, sessions: &[&Session]) -> Vec<Reference> {
        self.seen_open
            .iter()
            .filter(|item| all_finished(item, sessions))
            .cloned()
            .collect()
    }
}

/// `tj finish` couldn't record the declaration.
#[derive(Debug, Error)]
pub enum DeclareError {
    /// No session has this handle.
    #[error("session {0} is not recorded")]
    NotRecorded(Handle),
    /// No session was named, and no TJ launch with a session runs this command.
    #[error(
        "this runs in no TJ session, so name the session to finish: `tj finish <host:session-id>`"
    )]
    Outside,
    /// The process table couldn't be read to find the session this command runs in.
    #[error("cannot read the process table to find the session this runs in")]
    Processes(#[source] ProcessTableError),
    /// It is a subagent's session, whose work is its main session's.
    #[error("{0} is a subagent of {1}: finish {1}")]
    Subagent(Handle, Handle),
    /// A subagent of it still runs, and may leave more work.
    #[error("{1}, a subagent of {0}, still runs")]
    SubagentRuns(Handle, Handle),
    /// No look could tell what is left of its work.
    #[error("TJ couldn't check what is left of session {0}'s work")]
    Unchecked(Handle),
    /// Abandoning was asked for under a running TJ launcher, from a session's own shell.
    #[error(
        "a TJ session runs this, so it can't abandon work: only you can, from a shell outside \
         every TJ session"
    )]
    AbandonInSession,
    /// Its work can't be finished.
    #[error(transparent)]
    Finish(#[from] FinishError),
    /// Its record kept changing while the declaration was written.
    #[error("session {0}'s work kept changing while it was declared finished; try again")]
    Busy(Handle),
    /// TJ's records of sessions and launches couldn't be read.
    #[error("cannot read TJ's records of sessions and launches")]
    Records(#[source] StoreError),
    /// The session's record couldn't be read.
    #[error("cannot read TJ's record of session {0}")]
    Session(Handle, #[source] StoreError),
    /// The declaration couldn't be recorded.
    #[error("cannot record session {0}'s work")]
    Save(Handle, #[source] SaveError),
}

/// A snapshot of a checkout couldn't be taken.
#[derive(Debug, Error)]
pub enum SnapshotError {
    /// Git couldn't read the checkout.
    #[error("cannot read the checkout")]
    Checkout(#[source] CheckoutError),
    /// Git couldn't read the checkout's changes.
    #[error("cannot read the checkout's changes")]
    Changes(#[source] CheckoutError),
    /// TJ's records of sessions, launches and checkouts couldn't be read.
    #[error("cannot read TJ's records of sessions and checkouts")]
    Records(#[source] StoreError),
    /// What the snapshot read couldn't be recorded.
    #[error("cannot record what the snapshot read")]
    Reading(#[source] SaveError),
    /// The checkout is a worktree TJ read at another path, which `git worktree move` moved.
    /// TJ doesn't follow it, so nothing of it is recorded.
    #[error("the worktree TJ read at {} moved here, so TJ doesn't read it", .0.display())]
    Moved(PathBuf),
    /// Another launch in the checkout runs with no session yet, so nothing of it is recorded
    /// until that launch binds.
    #[error("a launch in {} hasn't bound its session yet, so TJ doesn't read it", .0.display())]
    Unbound(PathBuf),
    /// What the snapshot was read from changed before it could be recorded. The next snapshot
    /// or look reads the checkout again.
    #[error("cannot record what the snapshot read")]
    Stale(#[source] StaleReading),
}

/// How many times a declaration is written again when a look recorded the session meanwhile.
const DECLARE_ATTEMPTS: usize = 3;

/// How long Git has to read one checkout, after which it is stopped and the checkout is unknown
/// for the sessions that were in it.
const READING_TIME: Duration = Duration::from_secs(10);

/// The session the process `pid` runs in: that of the latest running launch, with a session,
/// whose launcher is `pid` or one of its ancestors, as `tj finish` with no session finishes.
pub fn running_in(
    store: &mut impl Store,
    processes: &impl Processes,
    pid: u32,
) -> Result<Handle, DeclareError> {
    let launches = store.records().map_err(DeclareError::Records)?.launches;
    nearest_launch(&launches, processes, pid, |l| l.session().is_some())?
        .and_then(Launch::session)
        .ok_or(DeclareError::Outside)
}

/// The latest of `launches` that `wanted` accepts, not ended, whose launcher still runs as the
/// process `pid` or its nearest ancestor that is one.
fn nearest_launch<'l>(
    launches: &'l [Launch],
    processes: &impl Processes,
    pid: u32,
    wanted: impl Fn(&Launch) -> bool,
) -> Result<Option<&'l Launch>, DeclareError> {
    let mut seen = HashSet::new();
    let mut at = Some(pid);
    while let Some(pid) = at.filter(|pid| seen.insert(*pid)) {
        let mut here = Vec::new();
        for launch in launches.iter().filter(|l| {
            l.wrapper().pid() == pid && !matches!(l.state(), LaunchState::Ended { .. }) && wanted(l)
        }) {
            if launch
                .wrapper()
                .is_running(processes)
                .map_err(DeclareError::Processes)?
            {
                here.push(launch);
            }
        }
        if let Some(launch) = here.into_iter().max_by_key(|l| l.created_at()) {
            return Ok(Some(launch));
        }
        at = processes.parent(pid).map_err(DeclareError::Processes)?;
    }
    Ok(None)
}

/// How `tj finish` declares a session's work finished.
#[derive(Debug, Clone, Copy)]
pub enum Declaration<'l> {
    /// Checked: once a look found what is left of it, `None` when it couldn't tell, it finishes
    /// only when nothing left holds it and no subagent of it runs.
    Checked(Option<&'l Left>),
    /// With whatever is left, unchecked, asked for by the process `caller`, which no running TJ
    /// launcher may be above: only you, outside every session, abandon work.
    Abandoned {
        /// The PID of the process asking.
        caller: u32,
    },
}

/// Record `session`'s work finished, declared by you, as `declaration` allows.
pub fn declare(
    store: &mut impl Store,
    processes: &impl Processes,
    session: Handle,
    declaration: Declaration<'_>,
    summary: Option<&Summary>,
    now: DateTime<Utc>,
) -> Result<Session, DeclareError> {
    for _ in 0..DECLARE_ATTEMPTS {
        let records = store.records().map_err(DeclareError::Records)?;
        let launches = records.launches;
        let mut found = store
            .session(session)
            .map_err(|e| DeclareError::Session(session, e))?
            .ok_or(DeclareError::NotRecorded(session))?;
        let main = Lineage::of(&records.sessions).main(session);
        if main != session {
            return Err(DeclareError::Subagent(session, main));
        }
        let everyone: Vec<&Session> = records.sessions.iter().collect();
        let crew = found.crew(&everyone);
        let read = Basis::of(&found, &crew, &launches);
        let running = found.runs(&launches, processes);
        match declaration {
            Declaration::Abandoned { caller } => {
                if nearest_launch(&launches, processes, caller, |_| true)?.is_some() {
                    return Err(DeclareError::AbandonInSession);
                }
                found.abandon(summary.cloned(), now)?;
            }
            Declaration::Checked(left) => {
                if let State::Finished { .. } = found.work() {
                    return Err(FinishError::AlreadyFinished(session).into());
                }
                if let Some(subagent) = crew
                    .iter()
                    .find(|s| s.id() != session && s.runs(&launches, processes))
                {
                    return Err(DeclareError::SubagentRuns(session, subagent.id()));
                }
                found.finish(
                    Outcome::Declared {
                        by: Declarer::You,
                        summary: summary.cloned(),
                    },
                    left.ok_or(DeclareError::Unchecked(session))?,
                    now,
                )?;
            }
        }
        if store
            .save_work(&mut found, &crew, &read, running, now)
            .map_err(|e| DeclareError::Save(session, e))?
        {
            return Ok(found);
        }
    }
    Err(DeclareError::Busy(session))
}

/// What a snapshot of the checkout a launch opens in found, for the store to record with the
/// launch.
#[derive(Debug)]
pub struct Opening {
    /// What is new in the checkout, with the opening launch there.
    pub reading: Reading,
    /// The sessions TJ has no record of that launches there were credited to.
    pub unrecorded: Vec<Handle>,
}

/// Read the checkout `launch` opens in before the launch is recorded, crediting it as if it
/// were, bound to `session` on `branch` when given. The store records the reading in the
/// transaction that records the launch, so a launcher stopped while Git reads leaves nothing.
/// `None` when the launch is in no checkout, or it can't be bound, which recording it refuses
/// too. Git has [`READING_TIME`] to read it.
pub fn opening(
    git: &impl Worktrees,
    processes: &impl Processes,
    store: &mut impl Store,
    launch: &Launch,
    session: Option<Handle>,
    branch: Option<String>,
    now: DateTime<Utc>,
) -> Result<Option<Opening>, SnapshotError> {
    let Some(path) = launch.placement().worktree.as_deref() else {
        return Ok(None);
    };
    let Some(checkout) = git
        .checkout(path, READING_TIME)
        .map_err(SnapshotError::Checkout)?
    else {
        return Ok(None);
    };
    let mut records = store.records().map_err(SnapshotError::Records)?;
    if let Some(recorded) = records.moved(&checkout) {
        return Err(SnapshotError::Moved(recorded.path().to_path_buf()));
    }
    // The store checks the reading before it records the launch, so against what is recorded
    // now.
    let last_seen = records
        .worktrees
        .iter()
        .find(|w| *w.folder() == checkout.folder)
        .and_then(Worktree::seen_at);
    let before = records.launches.clone();
    let mut opened = launch.clone();
    if let Some(handle) = session {
        if opened.bind(handle, branch).is_err() {
            return Ok(None);
        }
        if !records.sessions.iter().any(|s| s.id() == handle) {
            records.sessions.push(Session::begin(handle, &opened, now));
        }
    }
    records.launches.push(opened);
    let reader = Reader::new(git, processes);
    if reader.unbound(&records, &checkout, Some(launch.id())) {
        return Err(SnapshotError::Unbound(checkout.root));
    }
    let (mut reading, inspection) = reader
        .prepare(
            &records,
            &records.first_launches(),
            Some(launch.id()),
            checkout,
            now,
        )
        .map_err(SnapshotError::Changes)?;
    reading.basis = Occupancy::of(&reading.worktree, last_seen, &before);
    Ok(Some(Opening {
        reading,
        unrecorded: inspection.unrecorded,
    }))
}

/// Snapshot the checkout at `path` as a launch there binds or ends: record what is new
/// in it, its commits and branches, its starter and its changes, and date the changes first seen
/// now to the session alone there since the snapshot before, if one was. Between two snapshots
/// the same sessions were there throughout. A worktree removed before the next look so loses
/// nothing a launch in it had done by its last snapshot. Git has [`READING_TIME`] to read it.
/// Returns the sessions TJ has no record of that launches there were credited to, whose visits
/// it left out.
pub fn snapshot(
    git: &impl Worktrees,
    processes: &impl Processes,
    store: &mut impl Store,
    path: &Path,
    now: DateTime<Utc>,
) -> Result<Vec<Handle>, SnapshotError> {
    let Some(checkout) = git
        .checkout(path, READING_TIME)
        .map_err(SnapshotError::Checkout)?
    else {
        return Ok(Vec::new());
    };
    let records = store.records().map_err(SnapshotError::Records)?;
    let reader = Reader::new(git, processes);
    match reader
        .read(store, &records, &records.first_launches(), checkout, now)
        .map_err(SnapshotError::Reading)?
    {
        Ok(inspection) => Ok(inspection.unrecorded),
        Err(Unread::Git(_, error)) => Err(SnapshotError::Changes(error)),
        Err(Unread::Moved(from, _)) => Err(SnapshotError::Moved(from)),
        Err(Unread::Unbound(path)) => Err(SnapshotError::Unbound(path)),
        Err(_) => Err(SnapshotError::Stale(StaleReading)),
    }
}

/// The adapters one look uses.
pub struct Look<'a, G, F, P> {
    /// Git.
    pub git: &'a G,
    /// GitHub.
    pub forge: &'a F,
    /// The process table.
    pub processes: &'a P,
    /// Set by Ctrl-C, `SIGTERM` or `SIGHUP`: the look stops before it records anything more,
    /// and the adapters kill what they run.
    pub stop: &'a AtomicBool,
}

/// Reads checkouts and records what is new in each.
struct Reader<'a, G, P> {
    git: &'a G,
    processes: &'a P,
    /// The boot the system runs in, when it reports one.
    boot: Option<SystemBoot>,
}

/// The launches in one checkout, as visits.
struct Present {
    /// Their visits, oldest first.
    visits: Vec<Visit>,
    /// Whether one is lost, so TJ can't date what happened since it went.
    lost: bool,
    /// The sessions launches there were credited to that TJ has no record of, such as a
    /// parent a subagent's launch named, whose visits are left out.
    unrecorded: Vec<Handle>,
    /// The visits, by session and start, whose launch began the session they are credited to:
    /// its first launch, or a subagent's, which begins its own conversation for its parent.
    began: HashSet<(Handle, DateTime<Utc>)>,
}

/// One checkout, of any repository, as this look read it.
struct Inspection {
    checkout: Checkout,
    visits: Vec<Visit>,
    /// The unrecorded sessions launches there were credited to.
    unrecorded: Vec<Handle>,
    /// The session that started it, if it is one of TJ's worktrees and TJ knows.
    starter: Option<Handle>,
}

/// Why a look has no reading of a checkout, so what was done there is unknown.
#[derive(Debug, Error)]
enum Unread {
    /// Git couldn't read it.
    #[error("Git couldn't read {}", .0.display())]
    Git(PathBuf, #[source] CheckoutError),
    /// It is gone, and TJ never read it, or a launch stayed after TJ last did.
    #[error("{} is gone", .0.display())]
    Gone(PathBuf),
    /// The worktree TJ read there was removed, another was made at its path, and a launch
    /// stayed in the old one after TJ last read it.
    #[error("the worktree TJ read at {} was removed and another made there", .0.display())]
    Replaced(PathBuf),
    /// The worktree TJ read at the first path is now at the second, as `git worktree move`
    /// leaves it. TJ doesn't follow it: what was done in it is unknown for every session that
    /// ran at either path, and nothing more of it is read or recorded.
    #[error(
        "the worktree TJ read at {} moved to {}: declare its work finished with `tj finish`",
        .0.display(),
        .1.display()
    )]
    Moved(PathBuf, PathBuf),
    /// Launches came or left, or another reading was recorded, while Git read it. The next
    /// look reads it again.
    #[error("launches came to or left {} while the look read it", .0.display())]
    Changed(PathBuf),
    /// A launch there runs with no session yet, as a new Codex session's does until it binds,
    /// so whose its work is can't be told. The first look after it binds reads it.
    #[error("a launch in {} hasn't bound its session yet", .0.display())]
    Unbound(PathBuf),
}

/// A checkout the look has no reading of.
struct Unreadable {
    path: PathBuf,
    why: Unread,
    /// The sessions it leaves unknown, or `None` for every session that was there.
    sessions: Option<HashSet<Handle>>,
}

/// What GitHub and the fetched remote said, once both answered.
struct Online {
    hosted: Hosted,
    /// Every name GitHub gave the repository's ID: its name now first, then those a remote, a
    /// watched pull request or a linked issue named it by, as before a rename.
    names: Vec<forge::Repository>,
    answer: Answer,
    default: Option<Oid>,
    /// The commits known merged: recorded by earlier looks, or found by this one.
    merged: HashSet<Oid>,
}

/// What one look found, for settling each session.
struct Facts<'f> {
    repository: &'f Repository,
    reads: &'f [Inspection],
    unreadable: &'f [Unreadable],
    asked: Result<&'f Online, &'f Offline>,
    launches: &'f [Launch],
    /// The checkouts recorded before this look, with the starter of each worktree no longer
    /// read decided from its launches, so a removed worktree still tracks its session.
    worktrees: &'f [Worktree],
    /// The crews of the repository's sessions.
    crews: Crews<'f>,
}

/// The sessions of a repository's sessions' subagents, however deep, with who opened whom.
#[derive(Clone, Copy)]
struct Crews<'c> {
    subagents: &'c [Session],
    lineage: &'c Lineage,
}

impl<'c> Crews<'c> {
    /// The crew of `session`, whose links count as its own.
    fn of(&self, session: Handle) -> Vec<&'c Session> {
        self.subagents
            .iter()
            .filter(|s| self.lineage.descends(s.id(), session))
            .collect()
    }
}

impl<'f> Facts<'f> {
    /// The sessions of `session`'s crew, whose links count as its own.
    fn crew(&self, session: Handle) -> Vec<&'f Session> {
        self.crews.of(session)
    }
}

/// The pull requests `watch_pull_request` recorded for `session` and for its subagents'
/// sessions, `crew`, which count as its own.
fn watched(
    store: &mut impl Store,
    session: Handle,
    crew: &[&Session],
) -> Result<Vec<PullRef>, StoreError> {
    let mut found = store.watched(session)?;
    for subagent in crew {
        found.extend(store.watched(subagent.id())?);
    }
    Ok(found.into_iter().unique().collect())
}

/// How a look checks a session's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// Not at all: work TJ never tracked, or finished work that nothing ran after.
    Nothing,
    /// All of it: work not finished.
    Whole,
    /// What is new since it finished at this time: finished work that ran again.
    Since(DateTime<Utc>),
    /// Only changes since its merge at this time: work a merge finished, whose worktree may
    /// change though nothing of it ran after.
    Changes(DateTime<Utc>),
}

impl Check {
    /// When finished work finished, for a check of what is new since.
    fn since(self) -> Option<DateTime<Utc>> {
        match self {
            Self::Since(at) | Self::Changes(at) => Some(at),
            Self::Nothing | Self::Whole => None,
        }
    }

    /// Whether the check needs GitHub.
    fn asks(self) -> bool {
        matches!(self, Self::Whole | Self::Since(_))
    }
}

impl Session {
    /// How a look checks its work: all of it until it finishes. Finished work is checked
    /// again for what is new once a launch of it, or of its subagent, ran after it finished;
    /// work a merge finished is checked for changes in any case.
    fn check(
        &self,
        lineage: &Lineage,
        launches: &[Launch],
        processes: &impl Processes,
        boot: Option<SystemBoot>,
    ) -> Check {
        match self.work() {
            State::Untracked | State::Unfinished => Check::Whole,
            State::Finished { at, .. }
                if self.ran_after(lineage, *at, launches, processes, boot) =>
            {
                Check::Since(*at)
            }
            State::Finished {
                at,
                outcome: Outcome::Merged { .. },
            } => Check::Changes(*at),
            State::Unknown | State::Finished { .. } => Check::Nothing,
        }
    }
}

impl Launch {
    /// Whether it was in the checkout at `root` with Git folder `folder`: at its path, and since
    /// Git made its folder, so a worktree
    /// made again at the same path has none of the old one's launches.
    fn was_in(&self, root: &Path, folder: &Folder) -> bool {
        self.did_start()
            && self.placement().worktree.as_deref() == Some(root)
            && folder.holds(self.created_at())
    }
}

impl Checkout {
    /// The launches in it, as visits, as [`present`] tells.
    fn present(
        &self,
        records: &Records,
        first: &HashMap<Handle, DateTime<Utc>>,
        opening: Option<TypedUuid<Launch>>,
        processes: &impl Processes,
        boot: Option<SystemBoot>,
    ) -> Present {
        present(
            &self.root,
            &self.folder,
            records,
            first,
            opening,
            processes,
            boot,
        )
    }
}

/// The launches in the checkout at `root` with Git folder `folder`, as visits. A subagent
/// counts as its parent. A launch ends as [`Launch::stay`] tells; one that is lost is counted
/// as still there, so a stop TJ didn't see never makes another session's commit look like its
/// own.
fn present(
    root: &Path,
    folder: &Folder,
    records: &Records,
    first: &HashMap<Handle, DateTime<Utc>>,
    opening: Option<TypedUuid<Launch>>,
    processes: &impl Processes,
    boot: Option<SystemBoot>,
) -> Present {
    let recorded: HashSet<Handle> = records.sessions.iter().map(Session::id).collect();
    let lineage = Lineage::of(&records.sessions);
    let launches = &records.launches;
    let (mut lost, mut unrecorded) = (false, Vec::new());
    let (mut visits, mut began) = (Vec::new(), HashSet::new());
    for launch in launches.iter().filter(|l| l.was_in(root, folder)) {
        // A subagent's launch, however deep, counts as its main session's.
        let session = lineage.credits(launch);
        if let Some(handle) = session.filter(|h| !recorded.contains(h)) {
            unrecorded.push(handle);
            continue;
        }
        let subagent = session != launch.session();
        // A launch opening now hasn't started its client, so it starts nothing yet.
        if let Some(handle) = session
            && opening != Some(launch.id())
            && (subagent
                || launch.session().and_then(|own| first.get(&own)) == Some(&launch.created_at()))
        {
            began.insert((handle, launch.created_at()));
        }
        let until = match launch.stay(launches, processes, boot) {
            Stay::Still => None,
            Stay::Lost => {
                lost = true;
                None
            }
            Stay::Until(left) => Some(left),
        };
        visits.push(Visit::new(
            session,
            launch.created_at(),
            until,
            launch.branch().map(str::to_owned),
        ));
    }
    visits.sort_by_key(Visit::from);
    Present {
        visits,
        lost,
        unrecorded,
        began,
    }
}

impl Present {
    /// The session alone in the checkout from `since`, TJ's last reading, until `now`, to whom
    /// the changes first seen now are dated: none on the first reading, when anyone else was
    /// there at any time in between, or when a launch there is lost, since TJ can't tell when a
    /// change appeared.
    fn alone(&self, since: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<Handle> {
        let since = since?;
        if self.lost {
            return None;
        }
        match Presence::throughout(&self.visits, since, now) {
            Presence::Alone(session) => Some(session),
            Presence::Nobody | Presence::Several => None,
        }
    }
}

impl Inspection {
    /// Whether this checkout is in `repository`.
    fn is_in(&self, repository: &Repository) -> bool {
        self.checkout.folder.common_dir() == repository.common_dir
    }

    /// The session that came to it last, if a session did, to whom a worktree under
    /// `.worktrees/` leaves its changes and `HEAD`. A launch that never bound is no session's
    /// visit, so it takes nothing from the one before.
    fn last(&self) -> Option<Handle> {
        self.visits
            .iter()
            .filter(|v| v.session().is_some())
            .max_by_key(|v| v.from())
            .and_then(Visit::session)
    }

    /// Whether `session`, or its subagent, was in it.
    fn visited_by(&self, session: Handle) -> bool {
        self.visits.iter().any(|v| v.session() == Some(session))
    }
}

impl Records {
    /// The worktree TJ recorded that `checkout` is, by its Git folder, when TJ read it at
    /// another path: `git worktree move` moved it, and TJ doesn't follow it.
    fn moved(&self, checkout: &Checkout) -> Option<&Worktree> {
        self.worktrees
            .iter()
            .find(|tree| *tree.folder() == checkout.folder && tree.path() != checkout.root)
    }

    /// The main sessions whose launches that started their client ran in the checkout at
    /// `root` with Git folder `folder`.
    fn ran_in(&self, root: &Path, folder: &Folder) -> HashSet<Handle> {
        let lineage = Lineage::of(&self.sessions);
        self.launches
            .iter()
            .filter(|l| l.was_in(root, folder))
            .filter_map(|l| lineage.credits(l))
            .collect()
    }

    /// When each session's first launch began. One that never started its client is none.
    fn first_launches(&self) -> HashMap<Handle, DateTime<Utc>> {
        let mut first: HashMap<Handle, DateTime<Utc>> = HashMap::new();
        for launch in self.launches.iter().filter(|l| l.did_start()) {
            if let Some(session) = launch.session() {
                first
                    .entry(session)
                    .and_modify(|at| *at = (*at).min(launch.created_at()))
                    .or_insert(launch.created_at());
            }
        }
        first
    }
}

impl<'a, G: Worktrees, P: Processes> Reader<'a, G, P> {
    /// A reader with the boot the system runs in, if it can tell. A process table that can't
    /// be read tells none, so no launch is taken for one of an earlier boot.
    fn new(git: &'a G, processes: &'a P) -> Self {
        Self {
            git,
            processes,
            boot: processes.this_boot().unwrap_or(None),
        }
    }

    /// Read every checkout a launch that started its client was in, in any repository, and
    /// record what is new in each, each by its own deadline. Returns those read and those the
    /// look has no reading of: Git couldn't read it, it changed meanwhile, or the worktree TJ
    /// read at its path is gone, removed or made again, so what launches that stayed in it
    /// after TJ last read it did there is unknown. Stops once `stop` is set.
    fn read_all(
        &self,
        store: &mut impl Store,
        records: &Records,
        stop: &AtomicBool,
        now: DateTime<Utc>,
    ) -> Result<(Vec<Inspection>, Vec<Unreadable>), LookError> {
        let paths: Vec<&Path> = records
            .launches
            .iter()
            .filter(|l| l.did_start())
            .filter_map(|l| l.placement().worktree.as_deref())
            .sorted()
            .dedup()
            .collect();
        let first = records.first_launches();
        let lineage = Lineage::of(&records.sessions);
        let checked: HashSet<Handle> = records
            .sessions
            .iter()
            .filter(|s| {
                s.check(&lineage, &records.launches, self.processes, self.boot) != Check::Nothing
            })
            .map(Session::id)
            .collect();
        let (mut inspections, mut unreadable) = (Vec::new(), Vec::new());
        // The Git folders of the moved worktrees found, each reported once.
        let mut moved: Vec<Folder> = Vec::new();
        for path in paths {
            if stop.load(Ordering::SeqCst) {
                return Err(LookError::Interrupted);
            }
            let checkout = match self.git.checkout(path, READING_TIME) {
                Ok(Some(checkout)) => checkout,
                Ok(None) => {
                    if let Some((recorded, now_at)) = self.moved_away(records, &checked, path) {
                        if !moved.contains(recorded.folder()) {
                            moved.push(recorded.folder().clone());
                            unreadable.push(Self::moved(records, recorded, &now_at));
                        }
                        continue;
                    }
                    let sessions = self.stayed_on(records, path, None);
                    if sessions.as_ref().is_none_or(|s| !s.is_empty()) {
                        unreadable.push(Unreadable {
                            path: path.to_path_buf(),
                            why: Unread::Gone(path.to_path_buf()),
                            sessions,
                        });
                    }
                    continue;
                }
                Err(error) => {
                    unreadable.push(Unreadable {
                        path: path.to_path_buf(),
                        why: Unread::Git(path.to_path_buf(), error),
                        sessions: None,
                    });
                    continue;
                }
            };
            if let Some(recorded) = records.moved(&checkout) {
                if !moved.contains(&checkout.folder) {
                    moved.push(checkout.folder.clone());
                    unreadable.push(Self::moved(records, recorded, &checkout.root));
                }
                continue;
            }
            if let Some(sessions) = self
                .stayed_on(records, path, Some(&checkout.folder))
                .filter(|s| !s.is_empty())
            {
                unreadable.push(Unreadable {
                    path: path.to_path_buf(),
                    why: Unread::Replaced(path.to_path_buf()),
                    sessions: Some(sessions),
                });
            }
            match self
                .read(store, records, &first, checkout, now)
                .map_err(LookError::Reading)?
            {
                Ok(inspection) => inspections.push(inspection),
                Err(why) => unreadable.push(Unreadable {
                    path: path.to_path_buf(),
                    why,
                    sessions: None,
                }),
            }
        }
        Ok((inspections, unreadable))
    }

    /// The worktree TJ last read at `path`, where nothing is now, and where Git lists it now,
    /// found by its Git folder among the repository's checkouts, when it holds a session the
    /// look checks: `git worktree move` moved it. `None` when Git lists it nowhere, as when it
    /// was removed, or can't list the repository's checkouts.
    fn moved_away<'r>(
        &self,
        records: &'r Records,
        checked: &HashSet<Handle>,
        path: &Path,
    ) -> Option<(&'r Worktree, PathBuf)> {
        let recorded = records
            .worktrees
            .iter()
            .filter(|tree| tree.path() == path)
            .max_by_key(|tree| tree.seen_at())?;
        if records
            .ran_in(recorded.path(), recorded.folder())
            .is_disjoint(checked)
        {
            return None;
        }
        let repository = self
            .git
            .repository_at(recorded.folder().common_dir())
            .ok()??;
        self.git
            .checkouts(&repository)
            .ok()?
            .into_iter()
            .filter(|listed| listed != path)
            .find(|listed| {
                self.git
                    .checkout(listed, READING_TIME)
                    .ok()
                    .flatten()
                    .is_some_and(|there| there.folder == *recorded.folder())
            })
            .map(|listed| (recorded, listed))
    }

    /// The worktree TJ read as `recorded`, now at `now_at`: unknown for every session that ran
    /// at either path.
    fn moved(records: &Records, recorded: &Worktree, now_at: &Path) -> Unreadable {
        let mut sessions = records.ran_in(recorded.path(), recorded.folder());
        sessions.extend(records.ran_in(now_at, recorded.folder()));
        Unreadable {
            path: recorded.path().to_path_buf(),
            why: Unread::Moved(recorded.path().to_path_buf(), now_at.to_path_buf()),
            sessions: Some(sessions),
        }
    }

    /// The checkouts recorded before this look, each worktree this look didn't read and whose
    /// starter is undecided given the starter its launches decide, as a reading would have:
    /// one removed after only its opening snapshot still tracks the session that started it.
    fn decided(&self, records: &Records, reads: &[Inspection]) -> Vec<Worktree> {
        let first = records.first_launches();
        records
            .worktrees
            .iter()
            .cloned()
            .map(|mut tree| {
                if tree.starter().is_none()
                    && !reads.iter().any(|r| r.checkout.folder == *tree.folder())
                {
                    let present = present(
                        tree.path(),
                        tree.folder(),
                        records,
                        &first,
                        None,
                        self.processes,
                        self.boot,
                    );
                    tree.start(&present.visits, |visit| {
                        visit
                            .session()
                            .is_some_and(|s| present.began.contains(&(s, visit.from())))
                    });
                }
                tree
            })
            .collect()
    }

    /// The sessions whose launches stayed in a worktree TJ read at `path` after it last read
    /// it, when that worktree is no longer there, so what they did there since is unknown.
    /// `there` is the Git folder at `path` now, or `None` when nothing is. A launch was in the
    /// worktree whose folder was the last made before it began; where the file system records
    /// no creation time, one that began after TJ last read a worktree is the next one's.
    /// `None`, every session that was there, when nothing is there and TJ never read it.
    fn stayed_on(
        &self,
        records: &Records,
        path: &Path,
        there: Option<&Folder>,
    ) -> Option<HashSet<Handle>> {
        let trees: Vec<(&Worktree, DateTime<Utc>)> = records
            .worktrees
            .iter()
            .filter(|tree| tree.path() == path)
            .filter_map(|tree| Some((tree, tree.seen_at()?)))
            .sorted_by_key(|(_, at)| *at)
            .collect();
        if trees.is_empty() && there.is_none() {
            return None;
        }
        let lineage = Lineage::of(&records.sessions);
        let mut sessions = HashSet::new();
        for (n, (tree, seen_at)) in trees.iter().enumerate() {
            if Some(tree.folder()) == there {
                continue;
            }
            let later: Vec<&Folder> = trees[n + 1..]
                .iter()
                .map(|(later, _)| later.folder())
                .chain(there)
                .filter(|folder| *folder != tree.folder())
                .collect();
            let in_later = |launch: &Launch| {
                later.iter().any(|folder| match folder.created_at() {
                    Some(made) => launch.created_at() >= made,
                    None => launch.created_at() > *seen_at,
                })
            };
            sessions.extend(
                records
                    .launches
                    .iter()
                    .filter(|launch| {
                        launch.did_start()
                            && launch.placement().worktree.as_deref() == Some(path)
                            && tree.folder().holds(launch.created_at())
                            && !in_later(launch)
                    })
                    .filter(|launch| {
                        match launch.stay(&records.launches, self.processes, self.boot) {
                            Stay::Until(left) => left > *seen_at,
                            Stay::Still | Stay::Lost => true,
                        }
                    })
                    .filter_map(|l| lineage.credits(l)),
            );
        }
        Some(sessions)
    }

    /// Read one checkout and record what is new in it: the commits and branches its `HEAD` log
    /// shows since the last reading, its starter, and its changes, dated to the session alone
    /// there since the last reading. Returns why there is no reading of it: Git couldn't read
    /// its changes, or what it was read from changed before it could be recorded.
    fn read(
        &self,
        store: &mut impl Store,
        records: &Records,
        first: &HashMap<Handle, DateTime<Utc>>,
        checkout: Checkout,
        now: DateTime<Utc>,
    ) -> Result<Result<Inspection, Unread>, SaveError> {
        let path = checkout.root.clone();
        if let Some(recorded) = records.moved(&checkout) {
            return Ok(Err(Unread::Moved(recorded.path().to_path_buf(), path)));
        }
        if self.unbound(records, &checkout, None) {
            return Ok(Err(Unread::Unbound(path)));
        }
        let (reading, inspection) = match self.prepare(records, first, None, checkout, now) {
            Ok(prepared) => prepared,
            Err(error) => return Ok(Err(Unread::Git(path, error))),
        };
        if !store.record(&reading, now)? {
            return Ok(Err(Unread::Changed(path)));
        }
        Ok(Ok(inspection))
    }

    /// What reading `checkout` finds new, to record, and how this look read it. The launch
    /// `opening`, if any, is there but hasn't started its client.
    /// Whether a launch in `checkout` other than `opening`, one that started its client, runs,
    /// or may, with no session yet: whose work is there can't be told until it binds, so
    /// nothing of the checkout is recorded.
    fn unbound(
        &self,
        records: &Records,
        checkout: &Checkout,
        opening: Option<TypedUuid<Launch>>,
    ) -> bool {
        let lineage = Lineage::of(&records.sessions);
        records
            .launches
            .iter()
            .filter(|l| {
                l.was_in(&checkout.root, &checkout.folder)
                    && Some(l.id()) != opening
                    && lineage.credits(l).is_none()
            })
            .any(|l| {
                !matches!(
                    l.stay(&records.launches, self.processes, self.boot),
                    Stay::Until(_)
                )
            })
    }

    fn prepare(
        &self,
        records: &Records,
        first: &HashMap<Handle, DateTime<Utc>>,
        opening: Option<TypedUuid<Launch>>,
        checkout: Checkout,
        now: DateTime<Utc>,
    ) -> Result<(Reading, Inspection), CheckoutError> {
        let changes = self.git.changes(&checkout)?;
        let present = checkout.present(records, first, opening, self.processes, self.boot);
        let mut worktree = records
            .worktrees
            .iter()
            .find(|w| *w.folder() == checkout.folder)
            .cloned()
            .unwrap_or_else(|| Worktree::found(checkout.root.clone(), checkout.folder.clone()));
        let basis = Occupancy::of(&worktree, worktree.seen_at(), &records.launches);
        let unread = worktree.unread(&checkout.moves).to_vec();
        worktree.start(&present.visits, |visit| {
            visit
                .session()
                .is_some_and(|s| present.began.contains(&(s, visit.from())))
        });
        let reading = Reading {
            commits: worktree.commits(&unread, &present.visits),
            branches: worktree.branches(&unread, &present.visits),
            changes,
            alone: present.alone(worktree.seen_at(), now),
            basis,
            worktree: {
                worktree.read(checkout.branch.clone(), checkout.head.clone(), &unread, now);
                worktree
            },
        };
        let inspection = Inspection {
            starter: reading.worktree.starter(),
            checkout,
            visits: present.visits,
            unrecorded: present.unrecorded,
        };
        Ok((reading, inspection))
    }
}

impl<G: Worktrees, F: Pulls, P: Processes> Look<'_, G, F, P> {
    /// Look once over the repository `folder` is in: read each checkout a launch was in and
    /// record what is new, ask GitHub about this repository's sessions, link and finish what
    /// the facts show, and make finished work that gained work unfinished again.
    /// `named`, when given, is looked at too, whether or not a launch of it was in the
    /// repository, as `finish` does for the session it declares.
    pub fn run(
        &self,
        store: &mut impl Store,
        folder: &Path,
        named: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<Report, LookError> {
        let repository = self
            .git
            .repository(folder)
            .map_err(|e| LookError::Repository(folder.to_path_buf(), e))?
            .ok_or_else(|| LookError::NoRepository(folder.to_path_buf()))?;
        self.over(store, &repository, named, now)
    }

    /// As [`Self::run`], over the repository whose common Git folder is `common_dir`, as when
    /// the checkout a session was last in is gone.
    pub fn run_in(
        &self,
        store: &mut impl Store,
        common_dir: &Path,
        named: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<Report, LookError> {
        let repository = self
            .git
            .repository_at(common_dir)
            .map_err(|e| LookError::Repository(common_dir.to_path_buf(), e))?
            .ok_or_else(|| LookError::NoRepository(common_dir.to_path_buf()))?;
        self.over(store, &repository, named, now)
    }

    /// Look once over `repository`.
    fn over(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        named: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<Report, LookError> {
        let records = store.records().map_err(LookError::Records)?;
        let reader = Reader::new(self.git, self.processes);
        let (reads, unreadable) = reader.read_all(store, &records, self.stop, now)?;
        let worktrees = reader.decided(&records, &reads);
        // Its checkouts: those read in it, those recorded in it, removed or not, and those Git
        // lists for it, which it may not be able to read.
        let listed = self.git.checkouts(repository).unwrap_or_default();
        let here: HashSet<&Path> = reads
            .iter()
            .filter(|r| r.is_in(repository))
            .map(|r| r.checkout.root.as_path())
            .chain(
                records
                    .worktrees
                    .iter()
                    .filter(|w| w.folder().common_dir() == repository.common_dir)
                    .map(Worktree::path),
            )
            .chain(listed.iter().map(PathBuf::as_path))
            .collect();
        // Main sessions only: a subagent's launch counts as its main session's.
        let lineage = Lineage::of(&records.sessions);
        let in_repository: HashSet<Handle> = records
            .launches
            .iter()
            .filter(|l| {
                l.did_start()
                    && l.placement()
                        .worktree
                        .as_deref()
                        .is_some_and(|w| here.contains(w))
            })
            .filter_map(|l| lineage.credits(l))
            .chain(named.map(|h| lineage.main(h)))
            .collect();
        let (sessions, others): (Vec<Session>, Vec<Session>) = records
            .sessions
            .into_iter()
            .partition(|s| in_repository.contains(&s.id()));
        // The sessions of its sessions' subagents, however deep, whose items count as their
        // main sessions'.
        let (subagents, others): (Vec<Session>, Vec<Session>) = others
            .into_iter()
            .partition(|s| in_repository.contains(&lineage.main(s.id())));
        let checks: Vec<Check> = sessions
            .iter()
            .map(|s| s.check(&lineage, &records.launches, self.processes, reader.boot))
            .collect();
        let asked = self.ask(
            store,
            repository,
            &sessions,
            &checks,
            Crews {
                subagents: &subagents,
                lineage: &lineage,
            },
            &reads,
        )?;
        self.go_on()?;
        // Its subagents' sessions' items' states, so their main sessions decide from them. They
        // are recorded with their main session's, so later looks ask only about those not known
        // closed, and `finish` lists those recorded open when GitHub can't be asked.
        let recorded = Crews {
            subagents: &subagents,
            lineage: &lineage,
        };
        let mut helpers = subagents.clone();
        if let Ok(online) = &asked {
            for subagent in &mut helpers {
                online.observe(subagent);
            }
        }
        let facts = Facts {
            repository,
            reads: &reads,
            unreadable: &unreadable,
            asked: asked.as_ref(),
            launches: &records.launches,
            worktrees: &worktrees,
            crews: Crews {
                subagents: &helpers,
                lineage: &lineage,
            },
        };
        let mut verdicts = Vec::new();
        for (mut session, check) in sessions.into_iter().zip(checks) {
            self.go_on()?;
            let id = session.id();
            let crew = facts.crew(id);
            let running = session.runs(&records.launches, self.processes);
            // What is recorded, before its crew's items' states were observed.
            let read = Basis::of(&session, &recorded.of(id), &records.launches);
            let pulls = session.pulls().len();
            let (mut left, mut waiting) = if check == Check::Nothing {
                // Its items' states, so later looks ask only about those not known closed.
                if let Ok(online) = facts.asked {
                    online.observe(&mut session);
                }
                (None, None)
            } else {
                self.settle(store, &facts, &mut session, check, now)?
            };
            // Nothing to write when nothing it is recorded with changed: its work, its items'
            // states and its crew's, and its pull requests.
            if Basis::of(&session, &crew, &records.launches) == read
                && session.pulls().len() == pulls
            {
                verdicts.push(Verdict {
                    session,
                    left,
                    waiting,
                });
                continue;
            }
            self.go_on()?;
            let saved = store
                .save_work(&mut session, &crew, &read, running, now)
                .map_err(|e| LookError::Save(id, e))?;
            if !saved {
                // Something it was decided from changed while this look ran: a declaration, another
                // look's result, a link or a launch. The next look decides again.
                if let Some(current) = store.session(id).map_err(|e| LookError::Session(id, e))? {
                    session = current;
                }
                (left, waiting) = (None, None);
            }
            verdicts.push(Verdict {
                session,
                left,
                waiting,
            });
        }
        let mut report = match asked {
            Ok(online) => Report {
                seen_open: online.answered(
                    verdicts.iter().map(|v| &v.session).chain(&helpers),
                    Some(true),
                ),
                answered: online
                    .answered(verdicts.iter().map(|v| &v.session).chain(&helpers), None),
                repository: Some(online.hosted),
                offline: None,
                sessions: Vec::new(),
                open_items: Vec::new(),
                unrecorded: Vec::new(),
            },
            Err(offline) => Report {
                repository: None,
                offline: Some(offline),
                sessions: Vec::new(),
                open_items: Vec::new(),
                unrecorded: Vec::new(),
                seen_open: Vec::new(),
                answered: Vec::new(),
            },
        };
        let everyone: Vec<&Session> = verdicts
            .iter()
            .map(|v| &v.session)
            .chain(&helpers)
            .chain(&others)
            .collect();
        report.open_items = report.left_open(&everyone);
        report.sessions = verdicts;
        report.unrecorded = reads
            .iter()
            .flat_map(|r| r.unrecorded.iter().copied())
            .unique()
            .collect();
        Ok(report)
    }

    /// Whether the look may go on: not once Ctrl-C, `SIGTERM` or `SIGHUP` stopped it.
    fn go_on(&self) -> Result<(), LookError> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(LookError::Interrupted);
        }
        Ok(())
    }

    /// Ask GitHub everything this look needs, after fetching the remote, about the sessions
    /// whose check needs it: never about finished work that isn't checked again, nor about a
    /// commit recorded merged. It also asks about every item of the repository's sessions not
    /// known closed, whatever their work, so an open item whose sessions have all finished is
    /// still listed, and about those of their subagents' sessions, which count as theirs.
    /// Returns why it couldn't. A commit Git can't read is left out, and its session's
    /// leftovers say so: one bad object never stops the look.
    fn ask(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        sessions: &[Session],
        checks: &[Check],
        crews: Crews<'_>,
        reads: &[Inspection],
    ) -> Result<Result<Online, Offline>, LookError> {
        let hosted = match self.forge.identify(&repository.root) {
            Ok(hosted) => hosted,
            Err(error) => return Ok(Err(Offline::Identify(error))),
        };
        let crew = |id: Handle| crews.of(id);
        // The pull requests each checked session watches, with its crew's.
        let mut watches: HashMap<Handle, Vec<PullRef>> = HashMap::new();
        for (session, _) in sessions.iter().zip(checks).filter(|(_, c)| c.asks()) {
            let id = session.id();
            let found = watched(store, id, &crew(id)).map_err(|e| LookError::Session(id, e))?;
            watches.insert(id, found);
        }
        // A remote, a watched pull request or a linked issue may name the repository by a name
        // it had before a rename: GitHub tells by its ID, in one request.
        let named = match self.git.named(repository) {
            Ok(named) => named,
            Err(error) => return Ok(Err(Offline::Fetch(error))),
        };
        let others: Vec<forge::Repository> = named
            .into_iter()
            .chain(watches.values().flatten().map(|w| w.repository().clone()))
            .chain(sessions.iter().flat_map(|s| {
                s.held_links(&crew(s.id()))
                    .filter_map(|link| link.item().github_repository())
                    .collect::<Vec<_>>()
            }))
            .filter(|name| !name.is(&hosted.name))
            .unique_by(|name| name.to_string().to_ascii_lowercase())
            .collect();
        let mut names = vec![hosted.name.clone()];
        if !others.is_empty() {
            match self.forge.known_as(&hosted, &others) {
                Ok(earlier) => names.extend(earlier),
                Err(error) => return Ok(Err(Offline::Ask(error))),
            }
        }
        let issue = |item: &Reference| names.iter().find_map(|name| item.github_issue(name));
        let here = |name: &forge::Repository| names.iter().any(|n| name.is(n));
        if let Err(error) = self.git.fetch(repository, &names, &[], &[]) {
            return Ok(Err(Offline::Fetch(error)));
        }
        let default = match self.git.default_head(repository, &names) {
            Ok(default) => default,
            Err(error) => return Ok(Err(Offline::DefaultBranch(error))),
        };
        let mut merged = store
            .merged(&repository.common_dir)
            .map_err(LookError::KnownMerged)?;
        let unmerged = |oid: &Oid| {
            !merged.contains(oid) && !self.in_default(repository, default.as_ref(), oid)
        };
        let mut question = Question {
            default_head: default.is_none(),
            ..Question::default()
        };
        for (session, check) in sessions.iter().zip(checks) {
            question.issues.extend(
                session
                    .held_links(&crew(session.id()))
                    .filter(|link| check.asks() || link.seen_open() != Some(false))
                    .filter_map(|link| issue(link.item())),
            );
        }
        for (session, check) in sessions.iter().zip(checks).filter(|(_, c)| c.asks()) {
            let id = session.id();
            let after = |at: DateTime<Utc>| check.since().is_none_or(|since| at > since);
            for pull in session
                .pulls()
                .iter()
                .filter(|p| *p.repository() == hosted.id && after(p.linked_at()))
            {
                question.numbers.push(pull.number());
            }
            let recorded = |e| LookError::Session(id, e);
            for watched in watches.get(&id).into_iter().flatten() {
                if here(watched.repository())
                    && let Some(number) = NonZeroU32::new(watched.number())
                {
                    question.numbers.push(number);
                }
            }
            for made in store.commits(id).map_err(recorded)? {
                if made.folder.common_dir() != repository.common_dir {
                    continue;
                }
                if Worktree::is_under_worktrees(&made.path) {
                    question
                        .branches
                        .extend(store.branches(id, &made.folder).map_err(recorded)?);
                }
                let oid = made.commit.oid();
                if made.found_after(check.since())
                    && let Ok(reach) = self.git.reaches(repository, oid)
                    && reach.local
                    && unmerged(oid)
                {
                    question.commits.push(oid.clone());
                }
            }
            // Its worktrees' `HEAD`, which only a whole check reads.
            if *check == Check::Whole {
                for read in reads.iter().filter(|r| {
                    r.is_in(repository)
                        && Worktree::is_under_worktrees(&r.checkout.root)
                        && r.last() == Some(session.id())
                }) {
                    if let Some(head) = read.checkout.head.as_ref().filter(|h| unmerged(h)) {
                        question.commits.push(head.clone());
                    }
                }
            }
        }
        question.branches = question.branches.into_iter().unique().collect();
        question.numbers = question.numbers.into_iter().unique().collect();
        question.issues = question.issues.into_iter().unique().collect();
        question.commits = question.commits.into_iter().unique().collect();
        let answer = if question.is_empty() {
            Answer::default()
        } else {
            match self.forge.ask(&hosted, &question) {
                Ok(answer) => answer,
                Err(error) => return Ok(Err(Offline::Ask(error))),
            }
        };
        // Without the remote's `HEAD`, the default branch is the one GitHub names.
        let default = default.or_else(|| answer.default_head.clone());
        let numbers: Vec<NonZeroU32> = answer.pulls().iter().map(|p| p.number).collect();
        // A merge commit too, as a pull request may have merged since the fetch above. One the
        // remote won't give leaves its pull request's link unknown, not the whole look.
        let merges: Vec<Oid> = answer
            .pulls()
            .iter()
            .filter_map(|p| match &p.state {
                forge::State::Merged { commit, .. } => Some(commit.clone()),
                forge::State::Open | forge::State::Closed => None,
            })
            .unique()
            .collect();
        if !numbers.is_empty()
            && self
                .git
                .fetch(repository, &names, &numbers, &merges)
                .is_err()
            && let Err(error) = self.git.fetch(repository, &names, &numbers, &[])
        {
            return Ok(Err(Offline::PullHeads(error)));
        }
        // A commit a merged pull request's fetched head holds is merged, whichever way it
        // merged, and no look asks about it again.
        let found: Vec<Oid> = answer
            .commits
            .iter()
            .filter(|(commit, pulls)| {
                pulls.iter().any(|pull| {
                    matches!(pull.state, forge::State::Merged { .. })
                        && self
                            .git
                            .contains(repository, &pull.head, commit)
                            .unwrap_or(false)
                })
            })
            .map(|(commit, _)| commit.clone())
            .collect();
        self.go_on()?;
        store
            .record_merged(&repository.common_dir, &found)
            .map_err(LookError::FoundMerged)?;
        merged.extend(found);
        Ok(Ok(Online {
            hosted,
            names,
            answer,
            default,
            merged,
        }))
    }

    /// Whether `oid` is in `default`, the remote's default branch, counting a fact Git can't
    /// read as no.
    fn in_default(&self, repository: &Repository, default: Option<&Oid>, oid: &Oid) -> bool {
        default.is_some_and(|head| self.git.contains(repository, head, oid).unwrap_or(false))
    }

    /// Link, track, finish or reopen one session from what this look found, as `check` says.
    /// Returns what is left of its work, if it checks any, and why it didn't finish with
    /// nothing left.
    fn settle(
        &self,
        store: &mut impl Store,
        facts: &Facts<'_>,
        session: &mut Session,
        check: Check,
        now: DateTime<Utc>,
    ) -> Result<(Option<Left>, Option<Waiting>), LookError> {
        let id = session.id();
        let (made, elsewhere): (Vec<RecordedCommit>, Vec<RecordedCommit>) = store
            .commits(id)
            .map_err(|e| LookError::Session(id, e))?
            .into_iter()
            .partition(|m| m.folder.common_dir() == facts.repository.common_dir);
        let crew = facts.crew(id);
        let unlinked = match facts.asked {
            Ok(online) if check.asks() => {
                self.link(store, facts.repository, session, &crew, &made, online, now)?
            }
            _ => Vec::new(),
        };
        session.track_if_work();
        if crew.iter().any(|s| !s.links().is_empty()) {
            session.track();
        }
        let starts = facts.reads.iter().any(|r| r.starter == Some(id))
            || facts.worktrees.iter().any(|w| {
                w.starter() == Some(id) && w.folder().common_dir() == facts.repository.common_dir
            });
        if starts || made.iter().any(|m| Worktree::is_under_worktrees(&m.path)) {
            session.track();
        }
        let untracked = *session.work() == State::Untracked;
        let since = check.since();
        let mut left = Left::default();
        for fact in unlinked {
            left.unknown(fact);
        }
        for unreadable in facts.unreadable.iter().filter(|u| match &u.sessions {
            Some(sessions) => sessions.contains(&session.id()),
            None => facts.launches.iter().any(|l| {
                l.did_start()
                    && facts.crews.lineage.credits(l) == Some(session.id())
                    && l.placement().worktree.as_deref() == Some(u.path.as_path())
            }),
        }) {
            left.unknown(unreadable.why.to_string_full());
        }
        facts
            .changes_left(store, id, since, &mut left)
            .map_err(|e| LookError::Session(id, e))?;
        if check.asks() {
            self.left_elsewhere(&elsewhere, since, &mut left);
            match facts.asked {
                Ok(online) => {
                    self.leftovers(
                        store, facts, session, &crew, &made, online, since, &mut left,
                    )?;
                }
                Err(offline) => left.unknown(offline.to_string_full()),
            }
        }
        if untracked {
            // No work of its own: what it left is for `tj finish` to check and list, and
            // nothing finishes it.
            return Ok((Some(left), None));
        }
        if let State::Finished { .. } = session.work() {
            // Its items' states, as for every session GitHub answered about.
            if let Ok(online) = facts.asked {
                online.observe(session);
            }
            if left.has_work() {
                session
                    .reopen_work()
                    .expect("only finished work is read again");
            }
            return Ok((Some(left), None));
        }
        let waiting = match facts.asked {
            Ok(online) => online.decide(session, &crew, &left, now),
            Err(_) => None,
        };
        Ok((Some(left), waiting))
    }

    /// Link the pull requests `watch_pull_request` recorded for the session or its subagents'
    /// sessions, `crew`, and those four sources
    /// corroborate: from the repository itself, from a branch the session had checked out in a
    /// worktree under `.worktrees/`, carrying an own commit it made there alone that the base
    /// didn't hold before the pull request merged, as the fetched head shows. Returns the
    /// pull requests it couldn't tell about, as unknown facts: one whose merge commit Git
    /// doesn't have.
    #[allow(clippy::too_many_arguments)]
    fn link(
        &self,
        store: &mut impl Store,
        repository: &Repository,
        session: &mut Session,
        crew: &[&Session],
        made: &[RecordedCommit],
        online: &Online,
        now: DateTime<Utc>,
    ) -> Result<Vec<String>, LookError> {
        let id = session.id();
        let mut unknown = Vec::new();
        let recorded = |e| LookError::Session(id, e);
        // A link dates from its evidence, not from the look that made it, so a look that
        // couldn't link it before a finish never makes it new since. TJ records no time for a
        // watch, so a watched pull request counts from the session's start.
        let started = session.started_at();
        for watched in watched(store, id, crew).map_err(recorded)? {
            if online.is_here(watched.repository())
                && let Some(number) = NonZeroU32::new(watched.number())
            {
                session.link_pull(Pull::new(
                    online.hosted.id.clone(),
                    number,
                    Link::Recorded(Tool::WatchPullRequest),
                    started,
                ));
            }
        }
        let folders: Vec<&Folder> = made
            .iter()
            .filter(|m| !m.commit.is_shared() && Worktree::is_under_worktrees(&m.path))
            .map(|m| &m.folder)
            .unique()
            .collect();
        for folder in folders {
            let own: Vec<&Commit> = made
                .iter()
                .filter(|m| m.folder == *folder && !m.commit.is_shared())
                .map(|m| &m.commit)
                .collect();
            let recorded_at = |commit: &Oid| {
                made.iter()
                    .filter(|m| m.commit.oid() == commit)
                    .map(|m| m.recorded_at)
                    .min()
            };
            for branch in store.branches(id, folder).map_err(recorded)? {
                let candidates = online.answer.branches.get(&branch).into_iter().flatten();
                for pull in candidates {
                    if pull.origin.as_ref() != Some(&online.hosted.id) || pull.branch != branch {
                        continue;
                    }
                    match self.brought(repository, pull, &own) {
                        Ok(Some(commit)) => {
                            let at = recorded_at(&commit).unwrap_or(now);
                            session.link_pull(Pull::new(
                                online.hosted.id.clone(),
                                pull.number,
                                Link::Corroborated { commit },
                                at,
                            ));
                        }
                        Ok(None) => {}
                        Err(merge) => unknown.push(format!(
                            "pull request #{} merged as {merge}, which couldn't be fetched",
                            pull.number
                        )),
                    }
                }
            }
        }
        Ok(unknown)
    }

    /// The first of `own` that `pull` brings: its fetched head holds it, and its base didn't
    /// before it merged. A merged pull request's base is the first parent of its merge commit,
    /// the base as it merged; an open or closed one's is its base now. Both hold at least what
    /// the base held when the pull request was opened. A fact Git can't read links nothing,
    /// but a merge commit Git can't read is the error: whether the pull request is the
    /// session's is unknown.
    fn brought(
        &self,
        repository: &Repository,
        pull: &Observed,
        own: &[&Commit],
    ) -> Result<Option<Oid>, Oid> {
        let base = match &pull.state {
            forge::State::Merged { commit, .. } => {
                match self.git.first_parent(repository, commit) {
                    Ok(Some(base)) => base,
                    Ok(None) => return Ok(None),
                    Err(_) => return Err(commit.clone()),
                }
            }
            forge::State::Open | forge::State::Closed => pull.base.clone(),
        };
        Ok(own.iter().find_map(|commit| {
            let carried = self
                .git
                .contains(repository, &pull.head, commit.oid())
                .ok()?;
            let held = self.git.contains(repository, &base, commit.oid()).ok()?;
            (carried && !held).then(|| commit.oid().clone())
        }))
    }

    /// Add to `left` the commits this look can't check because they are in another
    /// repository: one there that a branch or `HEAD` still reaches, of those that count there,
    /// which that repository's own look decides. With `since`, only those made after it. A
    /// commit Git no longer has is reached by nothing; a repository gone, or one Git can't
    /// read, leaves its commits unknown.
    fn left_elsewhere(
        &self,
        made: &[RecordedCommit],
        since: Option<DateTime<Utc>>,
        left: &mut Left,
    ) {
        let mut repositories: HashMap<&Path, Result<Option<Repository>, WorktreeError>> =
            HashMap::new();
        for m in made.iter().filter(|m| m.found_after(since)) {
            let in_worktree = Worktree::is_under_worktrees(&m.path);
            if !in_worktree && m.commit.is_shared() {
                continue;
            }
            let common_dir = m.folder.common_dir();
            let found = repositories
                .entry(common_dir)
                .or_insert_with(|| self.git.repository_at(common_dir));
            let repository = match found {
                Ok(Some(repository)) => repository,
                Ok(None) => {
                    left.unknown(format!(
                        "commit {} was made in {}, whose repository {} is gone",
                        m.commit.oid().short(),
                        m.path.display(),
                        common_dir.display()
                    ));
                    continue;
                }
                Err(e) => {
                    left.unknown(format!(
                        "Git couldn't read the repository {} of commit {}: {}",
                        common_dir.display(),
                        m.commit.oid().short(),
                        e.to_string_full()
                    ));
                    continue;
                }
            };
            match self.git.reaches(repository, m.commit.oid()) {
                Ok(reach) if !reach.local || (!in_worktree && reach.remote) => {}
                Ok(_) => left.unknown(format!(
                    "commit {} in {} is another repository's, which this look doesn't read",
                    m.commit.oid().short(),
                    m.path.display()
                )),
                Err(e) => left.unknown(format!(
                    "Git couldn't tell what reaches commit {} in {}: {}",
                    m.commit.oid().short(),
                    m.path.display(),
                    e.to_string_full()
                )),
            }
        }
    }

    /// Add to `left` what `session` still has in the repository apart from changes: open pull
    /// requests, commits not merged, the unmerged `HEAD` of worktrees it came to last, and
    /// commits it left alone in checkouts outside `.worktrees/`. With `since`, for finished
    /// work that ran again, only pull requests linked and commits made after it. Pull requests
    /// of other repositories, and branches whose pull requests GitHub listed only in part, are
    /// unknown.
    #[allow(clippy::too_many_arguments)]
    fn leftovers(
        &self,
        store: &mut impl Store,
        facts: &Facts<'_>,
        session: &Session,
        crew: &[&Session],
        made: &[RecordedCommit],
        online: &Online,
        since: Option<DateTime<Utc>>,
        left: &mut Left,
    ) -> Result<(), LookError> {
        let repository = facts.repository;
        let id = session.id();
        let recorded = |e| LookError::Session(id, e);
        let after = |at: DateTime<Utc>| since.is_none_or(|since| at > since);
        for pull in session.pulls().iter().filter(|p| after(p.linked_at())) {
            if *pull.repository() != online.hosted.id {
                left.unknown(format!(
                    "pull request {} of another GitHub repository isn't looked at from {}",
                    pull.number(),
                    online.hosted.name
                ));
                continue;
            }
            match online.observed(pull.number()).map(|p| &p.state) {
                Some(forge::State::Open) => left.open(pull.number()),
                Some(_) => {}
                None => left.unknown(format!(
                    "GitHub has no pull request {} in {}",
                    pull.number(),
                    online.hosted.name
                )),
            }
        }
        for watched in watched(store, id, crew).map_err(recorded)? {
            if !online.is_here(watched.repository()) {
                left.unknown(format!(
                    "{watched} is in another repository, which this look doesn't read"
                ));
            }
        }
        let folders: Vec<&Folder> = made
            .iter()
            .filter(|m| Worktree::is_under_worktrees(&m.path))
            .map(|m| &m.folder)
            .unique()
            .collect();
        for folder in folders {
            for branch in store.branches(id, folder).map_err(recorded)? {
                if online.answer.cut_branches.contains(&branch) {
                    left.unknown(format!(
                        "GitHub lists too many pull requests from branch {branch} to tell which \
                         are its own"
                    ));
                }
            }
        }
        for m in made
            .iter()
            .filter(|m| m.found_after(since) && Worktree::is_under_worktrees(&m.path))
        {
            let oid = m.commit.oid();
            match self.git.reaches(repository, oid) {
                Ok(reach) if !reach.local => {}
                Ok(_) => {
                    if self.unmerged(repository, online, oid, left) {
                        left.commit(oid.clone());
                    }
                }
                Err(e) => left.unknown(format!(
                    "Git couldn't tell what reaches commit {}: {}",
                    oid.short(),
                    e.to_string_full()
                )),
            }
        }
        for read in facts
            .reads
            .iter()
            .filter(|r| r.is_in(repository) && Worktree::is_under_worktrees(&r.checkout.root))
        {
            // Finished work running again leaves only what is new: its HEAD moves only by
            // commits, which are counted above.
            if since.is_none()
                && read.last() == Some(id)
                && let Some(head) = &read.checkout.head
                && self.unmerged(repository, online, head, left)
            {
                left.worktree(read.checkout.root.clone(), Leftover::Head(head.clone()));
            }
        }
        self.commits_left(repository, made, online, since, left);
        Ok(())
    }

    /// Add to `left` the commits a session made alone, `made`, in checkouts of the repository
    /// outside `.worktrees/`: those its branches or `HEAD`s still reach, on no remote and not
    /// merged, by checkout, whether or not the checkout is still there. With `since`, only
    /// those found after it.
    fn commits_left(
        &self,
        repository: &Repository,
        made: &[RecordedCommit],
        online: &Online,
        since: Option<DateTime<Utc>>,
        left: &mut Left,
    ) {
        let mut found: Vec<(&Path, Vec<Oid>)> = Vec::new();
        for m in made.iter().filter(|m| {
            !Worktree::is_under_worktrees(&m.path) && !m.commit.is_shared() && m.found_after(since)
        }) {
            let oid = m.commit.oid();
            match self.git.reaches(repository, oid) {
                Ok(reach) if !reach.local || reach.remote => {}
                Ok(_) => {
                    if self.unmerged(repository, online, oid, left) {
                        match found.iter_mut().find(|(path, _)| *path == m.path) {
                            Some((_, commits)) => commits.push(oid.clone()),
                            None => found.push((&m.path, vec![oid.clone()])),
                        }
                    }
                }
                Err(e) => left.unknown(format!(
                    "Git couldn't tell what reaches commit {}: {}",
                    oid.short(),
                    e.to_string_full()
                )),
            }
        }
        for (path, commits) in found {
            left.checkout(path.to_path_buf(), Leftover::Commits(commits));
        }
    }

    /// Whether `oid` is known not merged: not recorded merged, not in the default branch just
    /// fetched, and in the fetched head of no merged pull request of the repository, whoever's.
    /// When the look can't tell, because Git couldn't answer or GitHub listed the commit's pull
    /// requests only in part, `left` says so and it isn't.
    fn unmerged(
        &self,
        repository: &Repository,
        online: &Online,
        oid: &Oid,
        left: &mut Left,
    ) -> bool {
        if online.merged.contains(oid) {
            return false;
        }
        let held = |head: &Oid| self.git.contains(repository, head, oid);
        let merged = online.default.iter().chain(
            online
                .answer
                .pulls()
                .into_iter()
                .filter(|p| matches!(p.state, forge::State::Merged { .. }))
                .map(|p| &p.head),
        );
        for head in merged {
            match held(head) {
                Ok(true) => return false,
                Ok(false) => {}
                Err(e) => {
                    left.unknown(format!(
                        "Git couldn't tell whether commit {} is merged: {}",
                        oid.short(),
                        e.to_string_full()
                    ));
                    return false;
                }
            }
        }
        if online.answer.cut_commits.contains(oid) {
            left.unknown(format!(
                "GitHub lists too many pull requests carrying commit {} to tell whether one \
                 merged",
                oid.short()
            ));
            return false;
        }
        true
    }
}

impl Facts<'_> {
    /// Add to `left` the changes `session` left in its checkouts, in any repository: all of a
    /// worktree under `.worktrees/` it came to last, and those dated to it in a checkout outside
    /// it. With `since`, only changes first seen after it.
    fn changes_left(
        &self,
        store: &mut impl Store,
        session: Handle,
        since: Option<DateTime<Utc>>,
        left: &mut Left,
    ) -> Result<(), StoreError> {
        let after = |at: DateTime<Utc>| since.is_none_or(|since| at > since);
        for read in self.reads.iter().filter(|r| r.visited_by(session)) {
            let root = &read.checkout.root;
            let under = Worktree::is_under_worktrees(root);
            if under && read.last() != Some(session) {
                continue;
            }
            let changes: Vec<String> = store
                .changes(&read.checkout.folder)?
                .into_iter()
                .filter(|seen| (under || seen.by == Some(session)) && after(seen.seen_at))
                .map(|seen| seen.change.path)
                .collect();
            if changes.is_empty() {
                continue;
            }
            if under {
                left.worktree(root.clone(), Leftover::Changes(changes));
            } else {
                left.checkout(root.clone(), Leftover::Changes(changes));
            }
        }
        Ok(())
    }
}

impl Online {
    /// The repository's pull request `number`, as the answer described it.
    fn observed(&self, number: NonZeroU32) -> Option<&Observed> {
        self.answer
            .pulls()
            .into_iter()
            .find(|p| p.repository == self.hosted.id && p.number == number)
    }

    /// The items of `sessions` GitHub gave a state of, open or not.
    fn answered<'s>(
        &self,
        sessions: impl Iterator<Item = &'s Session>,
        open: Option<bool>,
    ) -> Vec<Reference> {
        sessions
            .flat_map(Session::links)
            .map(crate::domain::session::Link::item)
            .unique()
            .filter(|item| {
                self.issue(item)
                    .and_then(|number| self.answer.issues.get(&number))
                    .is_some_and(|state| open.is_none_or(|open| *state == open))
            })
            .cloned()
            .collect()
    }

    /// Whether `name` is the repository's, by any name GitHub gave its ID.
    fn is_here(&self, name: &forge::Repository) -> bool {
        self.names.iter().any(|n| name.is(n))
    }

    /// The number of `item`, when it is an issue of the repository under any of its names.
    fn issue(&self, item: &Reference) -> Option<NonZeroU32> {
        self.names.iter().find_map(|name| item.github_issue(name))
    }

    /// Each of `links`' items' states as GitHub answered, `None` for one it wasn't asked.
    fn states<'l>(
        &self,
        links: impl IntoIterator<Item = &'l crate::domain::session::Link>,
    ) -> Vec<(Reference, Option<bool>)> {
        links
            .into_iter()
            .map(|link| {
                let open = self
                    .issue(link.item())
                    .and_then(|number| self.answer.issues.get(&number).copied());
                (link.item().clone(), open)
            })
            .collect()
    }

    /// Record on `session` the states GitHub gave of its items. Returns whether one changed.
    fn observe(&self, session: &mut Session) -> bool {
        let before: Vec<Option<bool>> = session
            .links()
            .iter()
            .map(crate::domain::session::Link::seen_open)
            .collect();
        for (item, open) in self.states(session.links()) {
            if let Some(open) = open {
                session.observe_item(&item, open);
            }
        }
        session
            .links()
            .iter()
            .map(crate::domain::session::Link::seen_open)
            .ne(before)
    }

    /// Finish `session`'s work if an outcome holds: its pull requests all merged or closed, at
    /// least one merged, or with none, each item it holds with its subagents' sessions, `crew`,
    /// closed after its link; either with nothing left. An item GitHub wasn't asked about, such
    /// as one of another tracker, holds it. Returns why unfinished work with nothing left
    /// didn't finish.
    fn decide(
        &self,
        session: &mut Session,
        crew: &[&Session],
        left: &Left,
        now: DateTime<Utc>,
    ) -> Option<Waiting> {
        let states = self.states(session.held_links(crew));
        self.observe(session);
        if *session.work() != State::Unfinished || !left.is_nothing() {
            return None;
        }
        let links: Vec<crate::domain::session::Link> = session.held_links(crew).cloned().collect();
        let outcome = if session.pulls().is_empty() {
            let all_closed = !states.is_empty()
                && links
                    .iter()
                    .zip(&states)
                    .all(|(link, (_, open))| link.was_open() == Some(true) && *open == Some(false));
            all_closed
                .then(|| {
                    states
                        .last()
                        .map(|(item, _)| Outcome::ItemClosed { item: item.clone() })
                })
                .flatten()
        } else {
            let own: Option<Vec<&Observed>> = session
                .pulls()
                .iter()
                .map(|p| {
                    (*p.repository() == self.hosted.id)
                        .then(|| self.observed(p.number()))
                        .flatten()
                })
                .collect();
            own.and_then(|states| {
                if states.iter().any(|s| s.state == forge::State::Open) {
                    return None;
                }
                states
                    .iter()
                    .filter_map(|s| match s.state {
                        forge::State::Merged { at, .. } => Some((at, s)),
                        forge::State::Open | forge::State::Closed => None,
                    })
                    .max_by_key(|(at, s)| (*at, s.number))
                    .map(|(_, last)| Outcome::Merged {
                        head: last.head.clone(),
                    })
            })
        };
        let Some(outcome) = outcome else {
            return Some(Self::waiting(session, &links, &states));
        };
        session
            .finish(outcome, left, now)
            .expect("unfinished work with nothing left finishes");
        None
    }

    /// Why `session`, unfinished with nothing left, has no outcome, from the `links` it holds
    /// and their items' `states`.
    fn waiting(
        session: &Session,
        links: &[crate::domain::session::Link],
        states: &[(Reference, Option<bool>)],
    ) -> Waiting {
        if !session.pulls().is_empty() {
            // Nothing left means none is open and every one is this repository's.
            return Waiting::Unmerged;
        }
        if states.is_empty() {
            return Waiting::Unlinked;
        }
        let (mut open, mut unseen, mut unchecked) = (Vec::new(), Vec::new(), Vec::new());
        for (link, (item, state)) in links.iter().zip(states) {
            match state {
                Some(false) if link.was_open() != Some(true) => unseen.push(item.clone()),
                Some(false) => {}
                Some(true) => open.push(item.clone()),
                None => unchecked.push(item.clone()),
            }
        }
        Waiting::Items {
            open,
            unseen,
            unchecked,
        }
    }
}
