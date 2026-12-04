use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::TimeDelta;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{
    Handle, Launch, LaunchState, Session, Stop, Tab, Work,
    ports::{
        CheckError, Checkout, Clock, ConversationError, Conversations, Folder, InspectError,
        LockError, OpenError, Opening, ProcessTableError, Processes, RecordError, Records,
        Repositories, Restoration, RestoreError, Tabs, Worktrees,
    },
};

/// Which sessions a form of `tj recover` reopens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Form {
    /// Every session whose tab stopped while open, except one with finished or unknown work.
    Open,
    /// Every session whose work is unfinished, whatever became of its tab.
    Unfinished,
}

/// `tj recover <session>` named no one session.
#[derive(Debug, Error)]
pub enum FindError {
    /// No session has the ID, and none is named so.
    #[error("no session has the ID or the name `{0}`")]
    NoMatch(String),
    /// Several sessions are named so.
    #[error("{} sessions are named `{name}`", .sessions.len())]
    Several {
        /// The name given.
        name: String,
        /// The sessions with it, as recorded.
        sessions: Vec<Handle>,
    },
}

/// The session `text` names: the one whose ID is `text`, as the host's ID or as `host:id`; and,
/// when none has that ID, the one session named `text`. Until sessions have names of their own, a
/// session's name is the title its launch gave its tab.
pub fn find(sessions: &[Session], text: &str) -> Result<Handle, FindError> {
    let has_id = |handle: Handle| match Handle::parse(text) {
        Ok(given) => given == handle,
        Err(_) => Uuid::parse_str(text).is_ok_and(|id| id == handle.native_id()),
    };
    let mut found: Vec<Handle> = sessions
        .iter()
        .map(Session::id)
        .filter(|handle| has_id(*handle))
        .collect();
    if found.is_empty() {
        found = sessions
            .iter()
            .filter(|session| session.title().is_some_and(|title| title.as_str() == text))
            .map(Session::id)
            .collect();
    }
    match found.as_slice() {
        [] => Err(FindError::NoMatch(text.to_owned())),
        [handle] => Ok(*handle),
        _ => Err(FindError::Several {
            name: text.to_owned(),
            sessions: found,
        }),
    }
}

impl Form {
    /// Whether this form can reopen `session` at all, by what doesn't depend on its launches.
    pub fn admits(self, session: &Session) -> bool {
        match self {
            Self::Open => {
                session.parent().is_none()
                    && matches!(session.work(), Work::Untracked | Work::Unfinished)
            }
            Self::Unfinished => session.parent().is_none() && session.work() == Work::Unfinished,
        }
    }
}

/// How long a client must run for its launcher to confirm it started, which `tj`'s launcher waits
/// for before it records that: a run shorter than this is one that started and exited.
const CONFIRMED_AFTER: TimeDelta = TimeDelta::seconds(3);

/// How long to wait for the tabs just opened to start their clients, and how often to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Patience {
    /// The longest to wait for every tab.
    pub timeout: Duration,
    /// The time between looks.
    pub poll: Duration,
}

/// `tj recover` could not go on, so nothing more was opened.
#[derive(Debug, Error)]
pub enum ReopenError {
    /// The recorded sessions could not be read.
    #[error(transparent)]
    Records(#[from] RecordError),
    /// Whether a session still runs could not be told.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
}

/// What TJ saw of a tab that never picked its session up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Saw {
    /// The tab opened, and no launch recorded the session in time.
    NothingBound,
    /// A launch recorded the session, but the client hadn't started in time.
    BoundNotStarted,
    /// A launch recorded the session and ended without its client having been started.
    NeverStarted,
    /// A launch recorded the session, its client started, and the launch ended before TJ saw it
    /// running.
    StartedThenEnded,
    /// TJ was interrupted while it waited, before it saw the session picked up.
    Interrupted,
}

impl fmt::Display for Saw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NothingBound => "the tab opened, but no launch recorded the session in time",
            Self::BoundNotStarted => {
                "its launch recorded the session, but the client had not started in time"
            }
            Self::NeverStarted => "its launch recorded the session, but the client never started",
            Self::StartedThenEnded => "its client started, and then exited",
            Self::Interrupted => "TJ was interrupted before it saw the session picked up",
        })
    }
}

/// A session that was not reopened, and why.
#[derive(Debug, Error)]
pub enum NotOpened {
    /// Its worktree is gone, Git still registers it, and its folder could not be written again.
    #[error("its worktree is gone and cannot be written again")]
    Restore(#[source] Arc<RestoreError>),
    /// Its folder is gone, and in no repository: no Git folder was recorded for it.
    #[error("its folder is gone, and no Git folder was recorded for it, so TJ can't restore it")]
    NoRepository,
    /// Its worktree is gone and Git no longer registers it.
    #[error("its worktree is gone, and Git no longer registers it, so TJ can't restore it")]
    Forgotten,
    /// Git could not say what is in its folder.
    #[error("cannot tell what its folder holds")]
    Unreadable(#[source] InspectError),
    /// Its folder under `.worktrees/` or `<checkout>.worktrees/` is no worktree of the repository
    /// now.
    #[error("its folder is no worktree of this repository now")]
    NotAWorktree,
    /// Its worktree under `.worktrees/` holds a branch it never had there.
    #[error(
        "its worktree holds {}, not {} (TJ records only the branch a launch bound on, not branches a session switched to)",
        .found.as_deref().unwrap_or("a detached HEAD"),
        .expected.join(" or ")
    )]
    OtherBranch {
        /// The branch there now, or `None` for a detached `HEAD`.
        found: Option<String>,
        /// The branches the session had there.
        expected: Vec<String>,
    },
    /// The worktree is there, and the directory the session ran in, inside it, is not.
    #[error("the directory it ran in, {}, is missing from its worktree", .0.display())]
    NoDirectory(PathBuf),
    /// The terminal refused the tab.
    #[error(transparent)]
    Tab(OpenError),
    /// The tab opened and the session was not picked up.
    #[error("it was not picked up: {0}")]
    NotPickedUp(Saw),
    /// The tab opened, and TJ could not read whether the session was picked up.
    #[error("its tab opened, but TJ cannot read whether it was picked up")]
    Unknown(#[source] RecordError),
}

impl NotOpened {
    /// Whether this is a failure of `tj recover --open`, and not a session it leaves as it is: one
    /// whose worktree was removed, which Git no longer registers, or whose folder holds a branch
    /// it never had there.
    pub fn is_failure(&self) -> bool {
        !matches!(
            self,
            Self::Forgotten | Self::NoRepository | Self::OtherBranch { .. }
        )
    }
}

/// Why a session of the repository is neither opened nor counted as failed.
#[derive(Debug, Error)]
pub enum Skip {
    /// The host no longer holds a conversation with a turn in it, as when its terminal stopped
    /// before the first prompt, or the host removed the transcript.
    #[error("nothing to resume: the host holds no conversation with a turn in it")]
    NoConversation,
    /// Whether the host holds its conversation could not be read.
    #[error("cannot tell whether the host still has its conversation")]
    Unreadable(#[source] ConversationError),
}

/// A session of the repository that was left as it is, and why.
#[derive(Debug)]
pub struct Skipped {
    /// The session.
    pub session: Handle,
    /// The folder it ran in.
    pub folder: PathBuf,
    /// Why it was not opened.
    pub why: Skip,
}

/// A branch that differs from the one a session's worktree held.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Switched {
    /// The branch the session had there.
    pub recorded: String,
    /// The branch there now, or `None` for a detached `HEAD`.
    pub now: Option<String>,
}

/// What reopening a session did to its folder, whether or not its tab then opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Changes {
    /// Its worktree was gone, and its folder was written again where Git still registers it.
    pub restored: bool,
    /// The branch its folder outside `.worktrees/` holds now, when it isn't the one recorded.
    pub switched: Option<Switched>,
    /// Its worktree is there and no branch was recorded for the session, so it opens as it is.
    pub branch_not_recorded: bool,
}

/// What became of one session `tj recover` chose.
#[derive(Debug)]
pub struct Outcome {
    /// The session.
    pub session: Handle,
    /// The folder its tab starts in.
    pub folder: PathBuf,
    /// Why its tab counted as stopped while open, when it did.
    pub stop: Option<Stop>,
    /// What was done to its folder, which holds however the tab fared.
    pub changes: Changes,
    /// Whether it was reopened.
    pub result: Result<(), NotOpened>,
}

/// A session whose launch runs, so it is not opened a second time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Running {
    /// The session.
    pub session: Handle,
    /// The folder it runs in.
    pub folder: PathBuf,
}

/// A session that stopped while open, found when no tab could be opened for it.
#[derive(Debug)]
pub struct Stopped {
    /// The session.
    pub session: Handle,
    /// The folder it ran in.
    pub folder: PathBuf,
    /// Why its tab counted as stopped while open, when it did.
    pub stop: Option<Stop>,
}

/// What `tj recover` did in one project.
#[derive(Debug)]
pub struct Report {
    /// The project's sessions the form chose, oldest first.
    pub outcomes: Vec<Outcome>,
    /// The sessions it found that it opened nothing for, because the terminal can't be driven or
    /// it was interrupted first.
    pub stopped: Vec<Stopped>,
    /// Why the terminal can't be driven, when it can't.
    pub terminal: Option<CheckError>,
    /// The project's sessions the form would have reopened, but which run already.
    pub running: Vec<Running>,
    /// The project's sessions it left as they are, with nothing to resume.
    pub skipped: Vec<Skipped>,
    /// Whether TJ was interrupted while it waited for the tabs, so this is what it knew then.
    pub interrupted: bool,
}

/// What became of one project: a repository, or the folders no repository holds.
#[derive(Debug)]
pub struct Project {
    /// A checkout of the repository, or `None` for the folders no repository holds.
    pub checkout: Option<PathBuf>,
    /// What was done there.
    pub visit: Visit,
}

/// What `tj recover` did in a project.
#[derive(Debug)]
pub enum Visit {
    /// Its sessions were chosen, and the tabs opened.
    Done(Report),
    /// Another `tj recover` holds the repository, so it was left for that run.
    Locked(LockError),
    /// TJ was interrupted before it came to the project.
    Interrupted,
}

/// The sessions of one project.
pub struct Group<P, T> {
    /// What holds their folders.
    pub place: P,
    /// What was chosen.
    pub items: Vec<T>,
}

/// Group `items`, each with the session it is about, by the project its folder is in, a
/// repository by the Git folder its worktrees share, and keep what `directory` covers: the
/// sessions that ran in it or below it, and all the sessions of a repository one of whose
/// checkouts is in it or below it, wherever they ran, a checkout being `directory` itself
/// included. A session's worktree is where it ran, so one that ran in a subfolder of a worktree
/// is where that worktree is. Repositories come first, by their checkouts, and the folders no
/// repository holds last.
pub fn group<Rep: Repositories, T>(
    repositories: &Rep,
    items: Vec<T>,
    directory: &Path,
    session: impl Fn(&T) -> &Session,
) -> Vec<Group<Rep::Place, T>> {
    let mut groups: Vec<Group<Rep::Place, T>> = Vec::new();
    // A folder that is gone and in no layout TJ places worktrees in belongs to the repository
    // where Git registered a worktree there, which only a repository can say.
    let mut unplaced = Vec::new();
    for item in items {
        let root = session(&item).root().to_path_buf();
        let place = repositories.holding(&root);
        let key = place.key();
        if key.is_none() && !place.is_dir(&root) {
            unplaced.push(item);
        } else if let Some(group) = groups.iter_mut().find(|group| group.place.key() == key) {
            group.items.push(item);
        } else {
            groups.push(Group {
                place,
                items: vec![item],
            });
        }
    }
    // The repository the directory is in is a candidate for the folders only a repository can
    // place, though none of its own sessions were found.
    let here = repositories.holding(directory);
    if let Some(key) = here.key()
        && !groups
            .iter()
            .any(|group| group.place.key().as_ref() == Some(&key))
    {
        groups.push(Group {
            place: here,
            items: Vec::new(),
        });
    }
    let mut outside = Vec::new();
    for item in unplaced {
        let root = session(&item).root().to_path_buf();
        match groups.iter_mut().find(|group| group.place.contains(&root)) {
            Some(group) => group.items.push(item),
            None => outside.push(item),
        }
    }
    if !outside.is_empty() {
        let place = repositories.holding(session(&outside[0]).root());
        match groups.iter_mut().find(|group| group.place.key().is_none()) {
            Some(group) => group.items.extend(outside),
            None => groups.push(Group {
                place,
                items: outside,
            }),
        }
    }
    let here = repositories.holding(directory);
    for group in &mut groups {
        let covers_all = group.place.has_checkout_under(directory)
            || (here.key().is_some()
                && here.key() == group.place.key()
                && here.has_checkout_under(directory));
        if !covers_all {
            group
                .items
                .retain(|item| repositories.is_under(session(item).root(), directory));
        }
    }
    groups.retain(|group| !group.items.is_empty());
    groups.sort_by_key(|group| (group.place.checkout().is_none(), group.place.checkout()));
    groups
}

/// A session the form reopens, with what its choice rests on.
struct Candidate {
    session: Session,
    /// The launches that bound it, newest first.
    launches: Vec<Launch>,
    /// The branches TJ saw it check out in its worktree, newest first.
    seen: Vec<String>,
    /// Why its tab stopped while open, when it did.
    stop: Option<Stop>,
}

impl Candidate {
    /// The worktree the session ran in: its root, or its directory outside Git.
    fn root(&self) -> &Path {
        self.session.root()
    }

    /// Whether the worktree is one TJ places sessions in: a folder directly under `.worktrees/`,
    /// or under `<checkout>.worktrees/`, which a folder below it is in too.
    fn is_placed(&self) -> bool {
        self.root().ancestors().any(|folder| {
            folder
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".worktrees"))
        })
    }

    /// The branch the last launch whose client started recorded when it bound. When that launch
    /// recorded none, as on a detached `HEAD`, the session has no recorded branch: an older
    /// launch's is not its own, and neither is that of a launch that never started.
    fn recorded_branch(&self) -> Option<&str> {
        self.launches
            .iter()
            .find(|launch| launch.did_start())
            .and_then(Launch::branch)
    }

    /// The branches the session had in its worktree: those TJ saw it check out, newest first, and
    /// then the one its last started launch recorded.
    fn branches(&self) -> Vec<String> {
        let mut branches = self.seen.clone();
        branches.extend(self.recorded_branch().map(str::to_owned));
        branches
    }

    /// Check that the worktree there is the one the session ran in.
    fn check_worktree(
        &self,
        checkout: &Checkout,
        branches: &[String],
        changes: &mut Changes,
    ) -> Result<(), NotOpened> {
        if branches.is_empty() {
            // Nothing says which branch the session had, so it opens as it is.
            changes.branch_not_recorded = true;
            return Ok(());
        }
        if checkout
            .branch
            .as_ref()
            .is_some_and(|held| branches.contains(held))
        {
            return Ok(());
        }
        if self.is_placed() {
            return Err(NotOpened::OtherBranch {
                found: checkout.branch.clone(),
                expected: branches.to_vec(),
            });
        }
        // A folder outside `.worktrees/` is yours too, and switching branch there is normal: it
        // opens as recorded, and the change is reported.
        changes.switched = self.recorded_branch().map(|recorded| Switched {
            recorded: recorded.to_owned(),
            now: checkout.branch.clone(),
        });
        Ok(())
    }

    /// The newest launch, which a new tab must replace.
    fn latest(&self) -> Option<TypedUuid<Launch>> {
        self.launches.first().map(Launch::id)
    }

    /// The tab that reopens the session, running `launcher`'s `recover <session> --pause-on-error`,
    /// which resumes it in the tab.
    fn opening(&self, launcher: &str) -> Opening {
        let handle = self.session.id();
        Opening {
            folder: self.session.cwd().to_path_buf(),
            title: self
                .session
                .title()
                .map_or_else(|| handle.to_string(), |title| title.as_str().to_owned()),
            session: handle,
            command: [
                launcher,
                "recover",
                &handle.native_id().to_string(),
                "--pause-on-error",
            ]
            .map(str::to_owned)
            .to_vec(),
        }
    }
}

/// What was done about a missing folder, once, for every session that ran in it.
enum Remade {
    /// Git still registered it, and its folder was written again.
    Restored,
    /// Git still registered it, and its folder could not be written again.
    Failed(Arc<RestoreError>),
    /// Git no longer registers it.
    Forgotten,
}

/// What a form of `tj recover` chose in a project.
struct Chosen {
    /// The project's sessions to reopen.
    candidates: Vec<Candidate>,
    /// Its sessions that would be reopened, but run already.
    running: Vec<Running>,
    /// Its sessions that cannot be reopened.
    skipped: Vec<Skipped>,
}

/// A session of some form's choice, before the project it ran in is known.
struct Found {
    session: Session,
    /// The launches that bound it, newest first.
    launches: Vec<Launch>,
    /// Why its tab stopped while open, when it did.
    stop: Option<Stop>,
    /// Whether its launch runs.
    running: bool,
}

/// What a session whose tab stopped is to get.
enum Verdict {
    /// A tab.
    Open,
    /// Nothing: a process outside TJ has it open.
    Running,
    /// Nothing: it cannot be resumed.
    Skip(Skip),
}

/// A tab opened for a session, until its launch's client starts.
struct Waiting {
    outcome: usize,
    session: Handle,
    replaces: Option<TypedUuid<Launch>>,
    /// Whether a new launch has recorded the session.
    bound: bool,
}

/// Reopens the sessions a form of `tj recover` chooses, each in a tab of the terminal's window.
pub struct Reopener<'a, R, Rep, T, P, C, H> {
    records: &'a mut R,
    repositories: &'a Rep,
    tabs: &'a T,
    processes: &'a P,
    clock: &'a C,
    hosts: &'a mut H,
    interrupt: Option<&'a AtomicBool>,
}

impl<'a, R: Records, Rep: Repositories, T: Tabs, P: Processes, C: Clock, H: Conversations>
    Reopener<'a, R, Rep, T, P, C, H>
{
    /// Reopen from what `records` holds, finding projects with `repositories`, opening tabs with
    /// `tabs`, telling what still runs with `processes`, waiting by `clock` and asking `hosts`
    /// whether a conversation is still there to resume.
    pub fn new(
        records: &'a mut R,
        repositories: &'a Rep,
        tabs: &'a T,
        processes: &'a P,
        clock: &'a C,
        hosts: &'a mut H,
    ) -> Self {
        Self {
            records,
            repositories,
            tabs,
            processes,
            clock,
            hosts,
            interrupt: None,
        }
    }

    /// Stop waiting for the tabs when `interrupt` is set, and report what is known then.
    #[must_use]
    pub fn interruptible(mut self, interrupt: &'a AtomicBool) -> Self {
        self.interrupt = Some(interrupt);
        self
    }

    /// Whether TJ was asked to stop.
    fn interrupted(&self) -> bool {
        self.interrupt
            .is_some_and(|interrupt| interrupt.load(Ordering::SeqCst))
    }

    /// Reopen the sessions that `form` chooses in `directory` and below it, project by project,
    /// each project's tabs at once, running `launcher`'s `recover <session> --pause-on-error`. A
    /// session is reopened once its launch records that the client started, within `patience`.
    /// A repository is locked while its sessions are
    /// handled, and one that another run holds is left to it. Nothing is opened, and no worktree
    /// restored, unless the terminal's window can be driven.
    pub fn reopen(
        &mut self,
        form: Form,
        directory: &Path,
        launcher: &str,
        patience: Patience,
    ) -> Result<Vec<Project>, ReopenError> {
        let found = self.survey(form)?;
        let groups = group(self.repositories, found, directory, |found| &found.session);
        let mut projects = Vec::with_capacity(groups.len());
        for Group { place, items } in groups {
            let checkout = place.checkout();
            if self.interrupted() {
                projects.push(Project {
                    checkout,
                    visit: Visit::Interrupted,
                });
                continue;
            }
            let visit = match self.repositories.lock(&place) {
                // Held until the project's tabs have started.
                Ok(_lock) => Visit::Done(self.reopen_in(&place, items, launcher, patience)?),
                Err(error) => Visit::Locked(error),
            };
            projects.push(Project { checkout, visit });
        }
        Ok(projects)
    }

    /// The recorded sessions `form` admits, with what their launches say of their tabs. A session
    /// whose tab is neither stopped nor open needs no look at Git, unless the form reopens it
    /// whatever became of its tab.
    fn survey(&mut self, form: Form) -> Result<Vec<Found>, ReopenError> {
        let mut found = Vec::new();
        for session in self.records.sessions()? {
            if !form.admits(&session) {
                continue;
            }
            let launches = self.records.launches(session.id())?;
            let (stop, running) = match session.tab(&launches, self.processes)? {
                Some(Tab::Stopped(stop)) => (Some(stop), false),
                Some(Tab::Open) => (None, true),
                _ if form == Form::Open => continue,
                _ => (None, false),
            };
            found.push(Found {
                session,
                launches,
                stop,
                running,
            });
        }
        Ok(found)
    }

    /// Reopen the sessions `found` in the project `place` holds.
    fn reopen_in(
        &mut self,
        place: &Rep::Place,
        found: Vec<Found>,
        launcher: &str,
        patience: Patience,
    ) -> Result<Report, ReopenError> {
        let Chosen {
            candidates,
            running,
            skipped,
        } = self.choose(found)?;
        if candidates.is_empty() {
            return Ok(Report {
                outcomes: Vec::new(),
                stopped: Vec::new(),
                terminal: None,
                running,
                skipped,
                interrupted: false,
            });
        }
        if let Err(terminal) = self.tabs.check() {
            return Ok(Report {
                outcomes: Vec::new(),
                stopped: candidates
                    .iter()
                    .map(|candidate| Stopped {
                        session: candidate.session.id(),
                        folder: candidate.session.cwd().to_path_buf(),
                        stop: candidate.stop,
                    })
                    .collect(),
                terminal: Some(terminal),
                running,
                skipped,
                interrupted: false,
            });
        }
        let mut outcomes = Vec::with_capacity(candidates.len());
        let mut waiting = Vec::new();
        // A folder is written again once, whichever of its sessions comes first.
        let mut remade: BTreeMap<PathBuf, Remade> = BTreeMap::new();
        // Sessions left unprepared when TJ is asked to stop, which stops it from restoring any
        // more folders or opening any more tabs.
        let mut stopped = Vec::new();
        for candidate in &candidates {
            if self.interrupted() {
                stopped.push(Stopped {
                    session: candidate.session.id(),
                    folder: candidate.session.cwd().to_path_buf(),
                    stop: candidate.stop,
                });
                continue;
            }
            let mut changes = Changes::default();
            let result =
                Self::prepare(place, candidate, &mut changes, &mut remade).and_then(|()| {
                    self.tabs
                        .open(&candidate.opening(launcher))
                        .map_err(NotOpened::Tab)
                });
            if result.is_ok() {
                waiting.push(Waiting {
                    outcome: outcomes.len(),
                    session: candidate.session.id(),
                    replaces: candidate.latest(),
                    bound: false,
                });
            }
            outcomes.push(Outcome {
                session: candidate.session.id(),
                folder: candidate.session.cwd().to_path_buf(),
                stop: candidate.stop,
                changes,
                result,
            });
        }
        let interrupted = self.await_starts(&mut outcomes, waiting, patience) || self.interrupted();
        Ok(Report {
            outcomes,
            stopped,
            terminal: None,
            running,
            skipped,
            interrupted,
        })
    }

    /// Of the sessions `found` in a project, those to reopen, those that run, and those that
    /// cannot be resumed.
    fn choose(&mut self, found: Vec<Found>) -> Result<Chosen, ReopenError> {
        let mut candidates = Vec::new();
        let mut running = Vec::new();
        let mut skipped = Vec::new();
        for Found {
            session,
            launches,
            stop,
            running: runs,
        } in found
        {
            if runs {
                running.push(Running {
                    session: session.id(),
                    folder: session.cwd().to_path_buf(),
                });
                continue;
            }
            let mut candidate = Candidate {
                session,
                launches,
                seen: Vec::new(),
                stop,
            };
            let session_here = (
                candidate.session.id(),
                candidate.session.cwd().to_path_buf(),
            );
            match self.judge(&candidate) {
                Verdict::Open => {
                    candidate.seen = self
                        .records
                        .branches(candidate.session.id(), candidate.root())?;
                    candidates.push(candidate);
                }
                Verdict::Running => running.push(Running {
                    session: session_here.0,
                    folder: session_here.1,
                }),
                Verdict::Skip(why) => skipped.push(Skipped {
                    session: session_here.0,
                    folder: session_here.1,
                    why,
                }),
            }
        }
        Ok(Chosen {
            candidates,
            running,
            skipped,
        })
    }

    /// What a session whose tab stopped is to get: a tab, or a note. A process outside TJ that
    /// has it open means it is open, as `sessions open` would say. Otherwise it cannot be
    /// resumed when its host holds no conversation to resume. A launch that never started its
    /// client, as when a shutdown cut off a reopen, is not looked at: the session is as it was.
    fn judge(&mut self, candidate: &Candidate) -> Verdict {
        let session = candidate.session.id();
        match self.hosts.is_open_outside_tj(session) {
            Ok(false) => {}
            Ok(true) => return Verdict::Running,
            Err(error) => return Verdict::Skip(Skip::Unreadable(error)),
        }
        match self.hosts.is_resumable(session) {
            Ok(true) => Verdict::Open,
            Ok(false) => Verdict::Skip(Skip::NoConversation),
            Err(error) => Verdict::Skip(Skip::Unreadable(error)),
        }
    }

    /// Check the session's worktree, and make it again when it is gone, so it can be opened, and
    /// note in `changes` what was done. A session is never opened in a folder that isn't its own,
    /// or in a directory that isn't there.
    fn prepare(
        place: &Rep::Place,
        candidate: &Candidate,
        changes: &mut Changes,
        remade: &mut BTreeMap<PathBuf, Remade>,
    ) -> Result<(), NotOpened> {
        let root = candidate.root();
        let branches = candidate.branches();
        let mut folder = place.inspect(root).map_err(NotOpened::Unreadable)?;
        let was_missing = matches!(folder, Folder::Missing);
        // A folder in no repository has no registration to restore it from.
        if was_missing && place.key().is_none() {
            return Err(NotOpened::NoRepository);
        }
        if was_missing && !remade.contains_key(root) {
            remade.insert(root.to_path_buf(), Self::remake(place, root));
        }
        // Whatever was done to the folder is reported for each session that ran in it, before
        // anything else can fail.
        match remade.get(root) {
            Some(Remade::Restored) => changes.restored = true,
            Some(Remade::Failed(error)) => return Err(NotOpened::Restore(Arc::clone(error))),
            Some(Remade::Forgotten) => return Err(NotOpened::Forgotten),
            None => {}
        }
        if was_missing {
            folder = place.inspect(root).map_err(NotOpened::Unreadable)?;
        }
        match folder {
            // Written again a moment ago and gone again, or something else's now.
            Folder::Missing => return Err(NotOpened::NotAWorktree),
            Folder::Other if candidate.is_placed() => return Err(NotOpened::NotAWorktree),
            Folder::Other => {}
            Folder::Worktree(checkout) => {
                candidate.check_worktree(&checkout, &branches, changes)?;
            }
        }
        // The worktree holds what Git tracks. A directory the session ran in below its root may
        // have been untracked, or removed since.
        let directory = candidate.session.cwd();
        if directory != root && !place.is_dir(directory) {
            return Err(NotOpened::NoDirectory(directory.to_path_buf()));
        }
        Ok(())
    }

    /// Write the missing folder at `root` again, once for all the sessions that ran in it, where
    /// Git still registers a worktree there: it comes back as it was, whatever branch or commit
    /// it held, and is then judged as a folder never deleted.
    fn remake(place: &Rep::Place, root: &Path) -> Remade {
        match place.restore(root) {
            Ok(Restoration::Restored) => Remade::Restored,
            Ok(Restoration::Forgotten) => Remade::Forgotten,
            Err(error) => Remade::Failed(Arc::new(error)),
        }
    }

    /// Wait until each opened tab's launch has recorded that its client started, or `patience`
    /// runs out or TJ is interrupted, and record what happened to each. Returns whether it was
    /// interrupted. Binding is not enough: a launch that binds
    /// and then fails, as Codex does when it already holds the session, is not a session picked
    /// up.
    fn await_starts(
        &mut self,
        outcomes: &mut [Outcome],
        mut waiting: Vec<Waiting>,
        patience: Patience,
    ) -> bool {
        let deadline = self.clock.now() + patience.timeout;
        loop {
            let mut pending = Vec::new();
            for mut tab in waiting {
                let launches = match self.records.launches(tab.session) {
                    Ok(launches) => launches,
                    Err(error) => {
                        // What the others did is still worth reporting.
                        outcomes[tab.outcome].result = Err(NotOpened::Unknown(error));
                        continue;
                    }
                };
                match launches.first() {
                    Some(launch) if Some(launch.id()) != tab.replaces => {
                        let ended = matches!(launch.state(), LaunchState::Ended { .. });
                        if let Some(started) = launch.client_started_at() {
                            // A client that ran as long as the launcher waits to confirm one was
                            // reopened, whatever happened to it after. A shorter run has its
                            // start written with its ending, in one write, and is not a session
                            // picked up.
                            if let LaunchState::Ended { at, .. } = launch.state()
                                && at.signed_duration_since(started) < CONFIRMED_AFTER
                            {
                                outcomes[tab.outcome].result =
                                    Err(NotOpened::NotPickedUp(Saw::StartedThenEnded));
                            }
                            continue;
                        }
                        if ended {
                            outcomes[tab.outcome].result =
                                Err(NotOpened::NotPickedUp(Saw::NeverStarted));
                            continue;
                        }
                        tab.bound = true;
                        pending.push(tab);
                    }
                    _ => pending.push(tab),
                }
            }
            waiting = pending;
            if waiting.is_empty() {
                return false;
            }
            if self.interrupted() {
                for tab in waiting {
                    outcomes[tab.outcome].result = Err(NotOpened::NotPickedUp(Saw::Interrupted));
                }
                return true;
            }
            if self.clock.now() >= deadline {
                for tab in waiting {
                    let saw = if tab.bound {
                        Saw::BoundNotStarted
                    } else {
                        Saw::NothingBound
                    };
                    outcomes[tab.outcome].result = Err(NotOpened::NotPickedUp(saw));
                }
                return false;
            }
            self.clock.sleep(patience.poll);
        }
    }
}
