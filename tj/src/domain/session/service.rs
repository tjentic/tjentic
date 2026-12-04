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

use super::{
    Handle, Launch, LaunchState, Recovery, Session, Stop, Tab,
    ports::{
        CheckError, Checkout, Clock, ConversationError, Conversations, Folder, InspectError,
        OpenError, Opening, ProcessTableError, Processes, RecordError, Records, Restoration,
        RestoreError, Tabs, Worktrees,
    },
};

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
    #[error("cannot read the recorded sessions")]
    Sessions(#[source] RecordError),
    /// A session's recorded launches could not be read.
    #[error("cannot read the recorded launches of {session}")]
    Launches {
        /// The session.
        session: Handle,
        /// Why.
        #[source]
        source: RecordError,
    },
    /// Whether a session still runs could not be told.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
}

/// What TJ saw of a tab that never picked its session up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Saw {
    /// The tab opened, and no launch recorded the session in time.
    NothingBound,
    /// A launch recorded the session, but the client hadn't started in time.
    BoundNotStarted,
    /// A launch recorded the session and ended without its client having been started.
    NeverStarted,
    /// A launch recorded the session, its client was started, and the launch ended before its
    /// launcher confirmed the client had run on: it exited `after` the launch was recorded,
    /// ending as `ending` says.
    ExitedBeforeConfirmed {
        /// How long after the launch was recorded.
        after: TimeDelta,
        /// How it ended, by its recorded name.
        ending: String,
    },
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
            Self::ExitedBeforeConfirmed { after, ending } => {
                return write!(
                    f,
                    "its client started, then exited after {:.1} s ({ending})",
                    after.as_seconds_f64()
                );
            }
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
        !matches!(self, Self::Forgotten | Self::OtherBranch { .. })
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
    /// Git refused its folder, so it is not known whether the session belongs to this repository.
    #[error("cannot tell whether its folder is this repository's")]
    Folder(#[source] InspectError),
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
    /// Why its tab counted as stopped while open.
    pub stop: Stop,
    /// What was done to its folder, which holds however the tab fared.
    pub changes: Changes,
    /// Whether it was reopened.
    pub result: Result<(), NotOpened>,
}

/// Sessions of another repository that the same form may reopen there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Elsewhere {
    /// A checkout of that repository.
    pub repository: PathBuf,
    /// How many sessions.
    pub sessions: usize,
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
    /// Why its tab counted as stopped while open.
    pub stop: Stop,
}

/// What `tj recover` did.
#[derive(Debug)]
pub struct Report {
    /// The repository's sessions the form chose, oldest first.
    pub outcomes: Vec<Outcome>,
    /// The sessions it found that it opened nothing for, because the terminal can't be driven or
    /// it was interrupted first.
    pub stopped: Vec<Stopped>,
    /// Why the terminal can't be driven, when it can't.
    pub terminal: Option<CheckError>,
    /// The repository's sessions the form would have reopened, but which run already.
    pub running: Vec<Running>,
    /// The repository's sessions it left as they are, with nothing to resume.
    pub skipped: Vec<Skipped>,
    /// The other repositories with sessions to reopen.
    pub elsewhere: Vec<Elsewhere>,
    /// Whether TJ was interrupted while it waited for the tabs, so this is what it knew then.
    pub interrupted: bool,
}

/// A session the form reopens, with what its choice rests on.
struct Candidate {
    session: Session,
    /// The launches that bound it, newest first.
    launches: Vec<Launch>,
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

    /// The branches the session had in its worktree: the one its last started launch recorded.
    fn branches(&self) -> Vec<String> {
        self.recorded_branch()
            .map(str::to_owned)
            .into_iter()
            .collect()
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

/// What was done about a missing folder, once, for every session that ran in it.
enum Remade {
    /// Git still registered it, and its folder was written again.
    Restored,
    /// Git still registered it, and its folder could not be written again.
    Failed(Arc<RestoreError>),
    /// Git no longer registers it.
    Forgotten,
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
    interrupt: Option<&'a AtomicBool>,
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

    /// Reopen every session of the repository that `form` chooses, all tabs at once, running
    /// `launcher`'s `recover --resume`. A session is reopened once its launch records that the client
    /// started, within `patience`. Nothing is opened, and no worktree restored, unless the terminal's window can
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
        let stopped_asked = |candidates: &[Candidate]| {
            candidates
                .iter()
                .map(|candidate| Stopped {
                    session: candidate.session.id(),
                    folder: candidate.session.cwd().to_path_buf(),
                    stop: candidate.stop,
                })
                .collect::<Vec<_>>()
        };
        if candidates.is_empty() || self.interrupted() {
            // Asked to stop while choosing: nothing is restored or opened.
            return Ok(Report {
                outcomes: Vec::new(),
                stopped: stopped_asked(&candidates),
                terminal: None,
                running,
                skipped,
                elsewhere,
                interrupted: self.interrupted(),
            });
        }
        if let Err(terminal) = self.tabs.check() {
            return Ok(Report {
                outcomes: Vec::new(),
                stopped: stopped_asked(&candidates),
                terminal: Some(terminal),
                running,
                skipped,
                elsewhere,
                interrupted: self.interrupted(),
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
        let interrupted = self.await_starts(&mut outcomes, waiting, patience) || self.interrupted();
        Ok(Report {
            outcomes,
            stopped,
            terminal: None,
            running,
            skipped,
            elsewhere,
            interrupted,
        })
    }

    /// The repository's sessions `form` reopens, those it would reopen but which run, and the
    /// sessions of other repositories it would reopen there.
    fn choose(&mut self, form: Recovery) -> Result<Chosen, ReopenError> {
        let mut candidates = Vec::new();
        let mut running = Vec::new();
        let mut skipped = Vec::new();
        let mut elsewhere: BTreeMap<PathBuf, (PathBuf, usize)> = BTreeMap::new();
        for session in self.records.sessions().map_err(ReopenError::Sessions)? {
            // Asked to stop: what is chosen so far is what there is.
            if self.interrupted() {
                break;
            }
            if !form.admits(&session) {
                continue;
            }
            let launches =
                self.records
                    .launches(session.id())
                    .map_err(|source| ReopenError::Launches {
                        session: session.id(),
                        source,
                    })?;
            // Sessions that are neither stopped nor open need no look at Git.
            let Some(tab) = session.tab(&launches, self.processes)? else {
                continue;
            };
            let stop = match tab {
                Tab::Stopped(stop) => Some(stop),
                Tab::Open => None,
                _ => continue,
            };
            let here = match self.worktrees.contains(session.root()) {
                Ok(here) => here,
                // A folder Git refuses is reported with its session, and not taken for another
                // repository's: it may be this one's.
                Err(error) => {
                    skipped.push(Skipped {
                        session: session.id(),
                        folder: session.cwd().to_path_buf(),
                        why: Skip::Folder(error),
                    });
                    continue;
                }
            };
            let Some(stop) = stop else {
                if here {
                    running.push(Running {
                        session: session.id(),
                        folder: session.cwd().to_path_buf(),
                    });
                }
                continue;
            };
            // Another repository's sessions are only counted, from TJ's records and the process
            // table: asking their hosts what they hold would cost a query for each, whichever
            // repository this is run in.
            if !here {
                match self.worktrees.repository_of(session.root()) {
                    Ok(Some(other)) => {
                        elsewhere
                            .entry(other.git_folder)
                            .or_insert_with(|| (other.checkout, 0))
                            .1 += 1;
                    }
                    Ok(None) => {}
                    Err(error) => skipped.push(Skipped {
                        session: session.id(),
                        folder: session.cwd().to_path_buf(),
                        why: Skip::Folder(error),
                    }),
                }
                continue;
            }
            let candidate = Candidate {
                session,
                launches,
                stop,
            };
            let session_here = (
                candidate.session.id(),
                candidate.session.cwd().to_path_buf(),
            );
            match self.judge(&candidate) {
                Verdict::Open => candidates.push(candidate),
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
        let elsewhere = elsewhere
            .into_values()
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
        let was_missing = matches!(folder, Folder::Missing);
        if was_missing && !remade.contains_key(root) {
            remade.insert(root.to_path_buf(), self.remake(root));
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
            folder = self
                .worktrees
                .inspect(root)
                .map_err(NotOpened::Unreadable)?;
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
        if directory != root && !self.worktrees.is_dir(directory) {
            return Err(NotOpened::NoDirectory(directory.to_path_buf()));
        }
        Ok(())
    }

    /// Write the missing folder at `root` again, once for all the sessions that ran in it, where
    /// Git still registers a worktree there: it comes back as it was, whatever branch or commit
    /// it held, and is then judged as a folder never deleted.
    fn remake(&self, root: &Path) -> Remade {
        match self.worktrees.restore(root) {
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
                        // Reopened means confirmed: the launcher records that the client
                        // started once it has run on for a few seconds, whatever becomes of it
                        // after.
                        if launch.client_started_at().is_some() {
                            continue;
                        }
                        if let LaunchState::Ended { at, ending } = launch.state() {
                            // Ended before it was confirmed: never started, when the launch
                            // says so, and otherwise started and exited.
                            outcomes[tab.outcome].result =
                                Err(NotOpened::NotPickedUp(if launch.never_started() {
                                    Saw::NeverStarted
                                } else {
                                    Saw::ExitedBeforeConfirmed {
                                        after: at.signed_duration_since(launch.created_at()),
                                        ending: ending.to_string(),
                                    }
                                }));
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
