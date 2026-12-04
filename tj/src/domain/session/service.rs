use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    Handle, Launch, LaunchState, Recovery, Session, Stop, Tab,
    ports::{
        CheckError, Checkout, Checkouts, Clock, ConversationError, Conversations, Folder,
        InspectError, OpenError, Opening, ProcessTableError, Processes, RecordError, Records,
        RecreateError, Recreation, RestoreError, Tabs, Worktrees,
    },
};

/// How long to wait for the tabs just opened to start their clients, and how often to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// A launch recorded the session and ended without its client having started.
    NeverStarted,
}

impl fmt::Display for Saw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NothingBound => "the tab opened, but no launch recorded the session in time",
            Self::BoundNotStarted => {
                "its launch recorded the session, but the client had not started in time"
            }
            Self::NeverStarted => "its launch recorded the session, but the client never started",
        })
    }
}

/// A session that was not reopened, and why.
#[derive(Debug, Error)]
pub enum NotOpened {
    /// Its worktree is gone, and no branch was recorded to make it again from.
    #[error("its worktree is gone, and no branch was recorded to recreate it from")]
    NoBranch,
    /// Its worktree is gone, Git still registers it, and its folder could not be written again.
    #[error("its worktree is gone and cannot be written again")]
    Restore(#[source] Arc<RestoreError>),
    /// Its worktree is gone, Git no longer registers it, and it could not be made again.
    #[error("its worktree is gone and cannot be recreated")]
    Recreate(#[source] Arc<RecreateError>),
    /// Its worktree is gone, Git no longer registers it, and TJ has no record of which
    /// repository it was a worktree of, so it is not made again.
    #[error("its worktree is gone, and TJ can't tell which repository it belonged to")]
    Unattributed,
    /// Git could not say what is in its folder.
    #[error("cannot tell what its folder holds")]
    Unreadable(#[source] InspectError),
    /// What TJ recorded about its folder could not be read.
    #[error("cannot read what TJ recorded about its folder")]
    Unrecorded(#[source] RecordError),
    /// Its folder under `.worktrees/` is no worktree of the repository now.
    #[error("its folder is no worktree of this repository now")]
    NotAWorktree,
    /// Its folder under `.worktrees/` is another worktree than the one the session ran in.
    #[error("its folder was made again since the session ran there: it is another worktree now")]
    MadeAgain,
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
    #[error("Kitty could not open its tab")]
    Tab(#[source] OpenError),
    /// The tab opened and the session was not picked up.
    #[error("it was not picked up: {0}")]
    NotPickedUp(Saw),
    /// The tab opened, and TJ could not read whether the session was picked up.
    #[error("its tab opened, but TJ cannot read whether it was picked up")]
    Unknown(#[source] RecordError),
}

/// Why a session of the repository is neither opened nor counted as failed.
#[derive(Debug, Error)]
pub enum Skip {
    /// The host no longer holds a conversation with a turn in it, as when its terminal stopped
    /// before the first prompt, or the host removed the transcript.
    #[error("nothing to resume: the host holds no conversation with a turn in it")]
    NoConversation,
    /// Its last attempt to resume it ended before the client started.
    #[error("nothing to resume: its last attempt ended before its client started")]
    AttemptFailed,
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// How its worktree was made again, when it had to be.
    pub recreated: Option<Recreation>,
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
    /// Why its tab counted as stopped while open.
    pub stop: Stop,
    /// What was done to its folder, which holds however the tab fared.
    pub changes: Changes,
    /// Whether it was reopened.
    pub result: Result<(), NotOpened>,
}

/// Sessions of another repository that the same form would reopen there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    /// A checkout of that repository.
    pub repository: PathBuf,
    /// How many sessions.
    pub sessions: usize,
}

/// A session whose launch runs, so it is not opened a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Why its tab counted as stopped while open.
    pub stop: Stop,
}

/// What `tj recover` did.
#[derive(Debug)]
pub struct Report {
    /// The repository's sessions the form chose, oldest first.
    pub outcomes: Vec<Outcome>,
    /// The sessions it found that it opened nothing for, because the terminal can't be driven.
    pub stopped: Vec<Stopped>,
    /// Why the terminal can't be driven, when it can't.
    pub terminal: Option<CheckError>,
    /// The repository's sessions the form would have reopened, but which run already.
    pub running: Vec<Running>,
    /// The repository's sessions it left as they are, with nothing to resume.
    pub skipped: Vec<Skipped>,
    /// The other repositories with sessions to reopen.
    pub elsewhere: Vec<Elsewhere>,
}

/// A session the form reopens, with what its choice rests on.
struct Candidate {
    session: Session,
    /// The launches that bound it, newest first.
    launches: Vec<Launch>,
    /// The branches TJ saw it check out in its worktree, newest first.
    seen: Vec<String>,
    stop: Stop,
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

    /// The newest launch, which a new tab must replace.
    fn latest(&self) -> Option<TypedUuid<Launch>> {
        self.launches.first().map(Launch::id)
    }

    /// The tab that reopens the session, running `launcher`'s `recover --resume`.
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
                "--resume",
                &handle.native_id().to_string(),
                "--pause-on-error",
            ]
            .map(str::to_owned)
            .to_vec(),
        }
    }
}

/// Why a missing folder could not be made again, shared by the sessions that ran in it.
#[derive(Clone)]
enum Failure {
    /// Git still registers it, and it could not be written again.
    Restore(Arc<RestoreError>),
    /// Git no longer registers it, and it could not be made again.
    Recreate(Arc<RecreateError>),
}

impl Failure {
    fn not_opened(&self) -> NotOpened {
        match self {
            Self::Restore(error) => NotOpened::Restore(Arc::clone(error)),
            Self::Recreate(error) => NotOpened::Recreate(Arc::clone(error)),
        }
    }
}

/// What was done about a missing folder, once, for every session that ran in it.
struct Remade {
    /// What was made of it.
    recreation: Option<Recreation>,
    /// Why that failed, though the folder may be there.
    error: Option<Failure>,
}

/// What a form of `tj recover` chose.
struct Chosen {
    /// The repository's sessions to reopen.
    candidates: Vec<Candidate>,
    /// Its sessions that would be reopened, but run already.
    running: Vec<Running>,
    /// Its sessions that cannot be reopened.
    skipped: Vec<Skipped>,
    /// Other repositories' sessions, which are only named.
    elsewhere: Vec<Elsewhere>,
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
pub struct Reopener<'a, R, W, T, P, C, H> {
    records: &'a mut R,
    worktrees: &'a W,
    tabs: &'a T,
    processes: &'a P,
    clock: &'a C,
    hosts: &'a mut H,
}

impl<'a, R: Records, W: Worktrees, T: Tabs, P: Processes, C: Clock, H: Conversations>
    Reopener<'a, R, W, T, P, C, H>
{
    /// Reopen from what `records` holds, checking folders with `worktrees`, opening tabs with
    /// `tabs`, telling what still runs with `processes`, waiting by `clock` and asking `hosts`
    /// whether a conversation is still there to resume.
    pub fn new(
        records: &'a mut R,
        worktrees: &'a W,
        tabs: &'a T,
        processes: &'a P,
        clock: &'a C,
        hosts: &'a mut H,
    ) -> Self {
        Self {
            records,
            worktrees,
            tabs,
            processes,
            clock,
            hosts,
        }
    }

    /// Reopen every session of the repository that `form` chooses, all tabs at once, running
    /// `launcher`'s `recover --resume`. A session is reopened once its launch records that the client
    /// started, within `patience`. Nothing is opened, and no worktree recreated, unless the terminal's window can
    /// be driven.
    pub fn reopen(
        &mut self,
        form: Recovery,
        launcher: &str,
        patience: Patience,
    ) -> Result<Report, ReopenError> {
        let Chosen {
            candidates,
            running,
            skipped,
            elsewhere,
        } = self.choose(form)?;
        if candidates.is_empty() {
            return Ok(Report {
                outcomes: Vec::new(),
                stopped: Vec::new(),
                terminal: None,
                running,
                skipped,
                elsewhere,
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
                elsewhere,
            });
        }
        let mut outcomes = Vec::with_capacity(candidates.len());
        let mut waiting = Vec::new();
        // A folder is made again once, whichever of its sessions comes first.
        let mut remade: BTreeMap<PathBuf, Remade> = BTreeMap::new();
        for candidate in &candidates {
            let mut changes = Changes::default();
            let result = self
                .prepare(candidate, &mut changes, &mut remade)
                .and_then(|()| {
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
        self.await_starts(&mut outcomes, waiting, patience);
        Ok(Report {
            outcomes,
            stopped: Vec::new(),
            terminal: None,
            running,
            skipped,
            elsewhere,
        })
    }

    /// The repository's sessions `form` reopens, those it would reopen but which run, and the
    /// sessions of other repositories it would reopen there.
    fn choose(&mut self, form: Recovery) -> Result<Chosen, ReopenError> {
        let mut candidates = Vec::new();
        let mut running = Vec::new();
        let mut skipped = Vec::new();
        let mut elsewhere: BTreeMap<PathBuf, usize> = BTreeMap::new();
        for session in self.records.sessions()? {
            if !form.admits(&session) {
                continue;
            }
            let launches = self.records.launches(session.id())?;
            let here = self.worktrees.contains(session.cwd());
            let stop = match session.tab(&launches, self.processes)? {
                Some(Tab::Stopped(stop)) => stop,
                Some(Tab::Open) if here => {
                    running.push(Running {
                        session: session.id(),
                        folder: session.cwd().to_path_buf(),
                    });
                    continue;
                }
                _ => continue,
            };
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
            match (here, self.judge(&candidate)) {
                (true, Verdict::Open) => {
                    candidate.seen = self
                        .records
                        .branches(candidate.session.id(), candidate.root())?;
                    candidates.push(candidate);
                }
                (true, Verdict::Running) => running.push(Running {
                    session: session_here.0,
                    folder: session_here.1,
                }),
                (true, Verdict::Skip(why)) => skipped.push(Skipped {
                    session: session_here.0,
                    folder: session_here.1,
                    why,
                }),
                // Another repository's sessions are counted only as it would reopen them.
                (false, Verdict::Open) => {
                    if let Some(repository) = self.worktrees.repository_of(candidate.root()) {
                        *elsewhere.entry(repository).or_default() += 1;
                    }
                }
                (false, _) => {}
            }
        }
        let elsewhere = elsewhere
            .into_iter()
            .map(|(repository, sessions)| Elsewhere {
                repository,
                sessions,
            })
            .collect();
        Ok(Chosen {
            candidates,
            running,
            skipped,
            elsewhere,
        })
    }

    /// What a session whose tab stopped is to get: a tab, or a note. A process outside TJ that
    /// has it open means it is open, as `sessions open` would say. Otherwise it cannot be
    /// resumed when its last attempt to resume it ended before its client started, which a tab
    /// would only repeat, or when its host holds no conversation to resume.
    fn judge(&mut self, candidate: &Candidate) -> Verdict {
        let session = candidate.session.id();
        match self.hosts.is_open_outside_tj(session) {
            Ok(false) => {}
            Ok(true) => return Verdict::Running,
            Err(error) => return Verdict::Skip(Skip::Unreadable(error)),
        }
        if candidate
            .launches
            .first()
            .is_some_and(Launch::never_started)
        {
            return Verdict::Skip(Skip::AttemptFailed);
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
        &mut self,
        candidate: &Candidate,
        changes: &mut Changes,
        remade: &mut BTreeMap<PathBuf, Remade>,
    ) -> Result<(), NotOpened> {
        let root = candidate.root();
        let branches = candidate.branches();
        let mut folder = self
            .worktrees
            .inspect(root)
            .map_err(NotOpened::Unreadable)?;
        if matches!(folder, Folder::Missing) && !remade.contains_key(root) {
            let done = self.remake(root, candidate.session.id())?;
            remade.insert(root.to_path_buf(), done);
            folder = self
                .worktrees
                .inspect(root)
                .map_err(NotOpened::Unreadable)?;
        }
        // Whatever was done to the folder is reported for each session that ran in it.
        if let Some(done) = remade.get(root) {
            changes.recreated.clone_from(&done.recreation);
            if let Some(error) = &done.error {
                return Err(error.not_opened());
            }
        }
        match folder {
            // Made again a moment ago and gone again, or something else's now.
            Folder::Missing => return Err(NotOpened::NotAWorktree),
            Folder::Other if candidate.is_placed() => return Err(NotOpened::NotAWorktree),
            Folder::Other => {}
            Folder::Worktree(checkout) => {
                self.check_worktree(candidate, &checkout, &branches, changes)?;
            }
        }
        // The worktree holds what Git tracks. A directory the session ran in below its root may
        // have been untracked, or removed since.
        let directory = candidate.session.cwd();
        if directory != root && !self.worktrees.is_dir(directory) {
            return Err(NotOpened::NoDirectory(directory.to_path_buf()));
        }
        Ok(())
    }

    /// Check that the worktree there is the one the session ran in.
    fn check_worktree(
        &mut self,
        candidate: &Candidate,
        checkout: &Checkout,
        branches: &[String],
        changes: &mut Changes,
    ) -> Result<(), NotOpened> {
        if branches.is_empty() {
            // Nothing says which branch the session had, so what the folder is is all there is
            // to check, and then it opens as it is.
            if candidate.is_placed() {
                self.confirm_identity(candidate, checkout)?;
            }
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
        if candidate.is_placed() {
            return Err(NotOpened::OtherBranch {
                found: checkout.branch.clone(),
                expected: branches.to_vec(),
            });
        }
        // A folder outside `.worktrees/` is yours too, and switching branch there is normal: it
        // opens as recorded, and the change is reported.
        changes.switched = candidate.recorded_branch().map(|recorded| Switched {
            recorded: recorded.to_owned(),
            now: checkout.branch.clone(),
        });
        Ok(())
    }

    /// Refuse a folder under `.worktrees/` that is a worktree TJ recorded the session did not use
    /// there: the folder may have been made again for other work at the same path. What TJ has
    /// recorded for the session decides when it has anything, and otherwise what it recorded at
    /// the path. With nothing recorded, the folder is taken as it is.
    fn confirm_identity(
        &mut self,
        candidate: &Candidate,
        checkout: &Checkout,
    ) -> Result<(), NotOpened> {
        let Checkouts {
            linked,
            at_the_path,
        } = self
            .records
            .checkouts(candidate.session.id(), candidate.root())
            .map_err(NotOpened::Unrecorded)?;
        let now = &checkout.identity;
        let differs = if linked.is_empty() {
            at_the_path.iter().any(|recorded| !recorded.is_same_as(now))
        } else {
            !linked.iter().any(|recorded| recorded.is_same_as(now))
        };
        if differs {
            return Err(NotOpened::MadeAgain);
        }
        Ok(())
    }

    /// Make the missing folder at `root` again, once for all the sessions that ran in it. A
    /// worktree Git still registers is written again as it was, whatever branch or commit it
    /// held. Otherwise it is made from the branch of the most recent launch, of any session, that
    /// started there: the first of the branches that exists.
    fn remake(&mut self, root: &Path, session: Handle) -> Result<Remade, NotOpened> {
        match self.worktrees.restore(root) {
            Ok(Some(recreation)) => {
                return Ok(Remade {
                    recreation: Some(recreation),
                    error: None,
                });
            }
            Ok(None) => {}
            Err(error) => {
                return Ok(Remade {
                    recreation: None,
                    error: Some(Failure::Restore(Arc::new(error))),
                });
            }
        }
        // Git has forgotten it, so only a record of this repository's own worktree there says
        // the folder was this repository's: another repository can be checked out where this
        // one's `.worktrees/` is, and a branch of the same name must not replace it.
        let recorded = self
            .records
            .checkouts(session, root)
            .map_err(NotOpened::Unrecorded)?;
        if !recorded
            .at_the_path
            .iter()
            .any(|checkout| self.worktrees.is_common_dir(&checkout.common_dir))
        {
            return Err(NotOpened::Unattributed);
        }
        let branches = self.folder_branches(root).map_err(NotOpened::Unrecorded)?;
        let failed = |error: RecreateError, recreation| Remade {
            recreation,
            error: Some(Failure::Recreate(Arc::new(error))),
        };
        let mut last = None;
        for branch in &branches {
            match self.worktrees.recreate(root, branch) {
                Ok(recreation) => {
                    return Ok(Remade {
                        recreation: Some(recreation),
                        error: None,
                    });
                }
                Err(error @ RecreateError::NoBranch(_)) => last = Some(error),
                Err(error) => {
                    let made = match &error {
                        RecreateError::Created { recreation, .. } => Some(recreation.clone()),
                        _ => None,
                    };
                    return Ok(failed(error, made));
                }
            }
        }
        last.map_or(Err(NotOpened::NoBranch), |error| Ok(failed(error, None)))
    }

    /// The branches the folder at `root` had last: those TJ saw the owner of its most recent
    /// started launch check out there, and then the one that launch recorded. The owner is
    /// whichever session, of all TJ has recorded, ran in the folder most recently.
    fn folder_branches(&mut self, root: &Path) -> Result<Vec<String>, RecordError> {
        let mut latest: Option<(Handle, Launch)> = None;
        for session in self.records.sessions()? {
            if session.root() != root {
                continue;
            }
            let launches = self.records.launches(session.id())?;
            if let Some(launch) = launches.into_iter().find(Launch::did_start)
                && latest
                    .as_ref()
                    .is_none_or(|(_, held)| launch.created_at() > held.created_at())
            {
                latest = Some((session.id(), launch));
            }
        }
        let Some((owner, launch)) = latest else {
            return Ok(Vec::new());
        };
        let mut branches = self.records.branches(owner, root)?;
        branches.extend(launch.branch().map(str::to_owned));
        Ok(branches)
    }

    /// Wait until each opened tab's launch has recorded that its client started, or `patience`
    /// runs out, and record what happened to each. Binding is not enough: a launch that binds
    /// and then fails, as Codex does when it already holds the session, is not a session picked
    /// up.
    fn await_starts(
        &mut self,
        outcomes: &mut [Outcome],
        mut waiting: Vec<Waiting>,
        patience: Patience,
    ) {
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
                        if launch.client_started_at().is_some() {
                            continue;
                        }
                        if matches!(launch.state(), LaunchState::Ended { .. }) {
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
                return;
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
                return;
            }
            self.clock.sleep(patience.poll);
        }
    }
}
