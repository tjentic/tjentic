use std::io;

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Table, child::Child};
use crate::domain::session::{Group, ports::ProcessTableError};

/// How a group ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ended {
    /// Nothing was left to end: the group had emptied, or its leader's ID is another process's.
    Gone,
    /// It emptied on `SIGTERM` within the grace.
    Terminated,
    /// It was killed: with `SIGKILL` after the grace on Unix, or its job on Windows.
    Killed,
}

/// A group couldn't be ended.
#[derive(Debug, Error)]
pub enum EndError {
    /// A signal couldn't be sent to the group.
    #[error("cannot signal process group {group}")]
    Signal {
        /// The group's ID.
        group: u32,
        /// Why.
        source: io::Error,
    },
    /// What still runs of the group, or of what it started, couldn't be read.
    #[error("cannot read what still runs of process group {group}")]
    Table {
        /// The group's ID.
        group: u32,
        /// Why.
        source: ProcessTableError,
    },
    /// A process of the group, or one it started that left it, couldn't be killed or still ran
    /// after it was.
    #[error("cannot end process {process}, which process group {group} started")]
    Process {
        /// The group's ID.
        group: u32,
        /// The process's ID.
        process: u32,
        /// Why.
        source: io::Error,
    },
}

/// End `children` together, as a session ends, whether or not each has exited, since what it
/// started may still run: on Unix `SIGTERM` to every group, up to 5 seconds for them to empty,
/// then `SIGKILL` to those left, and to each descendant listed before either signal that is still
/// alive, by its ID and start time. On Windows each job is terminated. Every child gives the
/// terminal back. Every group is ended before the first failure is returned.
pub fn end(children: Vec<Child>) -> Result<Vec<Ended>, EndError> {
    let mut ended = Vec::new();
    let mut failure = None;
    for outcome in imp::end(children, &Table) {
        match outcome {
            Ok(outcome) => ended.push(outcome),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(ended), Err)
}

impl Table {
    /// End `groups`, which session processes that have since died started, together as [`end`]
    /// does, checking first that each leader's ID isn't another process's, nor the group one from
    /// before the machine last booted, at `booted_at`. On Windows each job ended when its session
    /// process died, so only a leader that somehow outlived it is killed, by its ID. Each group's
    /// outcome is in its place.
    pub fn end(
        &self,
        groups: Vec<Group>,
        booted_at: DateTime<Utc>,
    ) -> Vec<Result<Ended, EndError>> {
        imp::end_recorded(groups, self, booted_at)
    }
}

#[cfg(unix)]
mod imp {
    use std::{
        collections::{HashMap, HashSet},
        io, mem, thread,
        time::{Duration, Instant},
    };

    use chrono::{DateTime, Utc};
    use nix::{
        errno::Errno,
        sys::signal::{Signal, kill, killpg},
        unistd::Pid,
    };

    use super::{Child, EndError, Ended, Group, Table};
    use crate::{
        domain::session::{
            Standing, Wrapper,
            ports::{ProcessTableError, Processes as _},
        },
        processes::ProcessExt,
    };

    /// How long a group has after `SIGTERM` before `SIGKILL`.
    const GRACE: Duration = Duration::from_secs(5);
    /// How long the killed get to go before what still runs is reported.
    const AFTER_KILL: Duration = Duration::from_secs(1);
    /// How often a waiting end checks the groups.
    const POLL: Duration = Duration::from_millis(50);

    /// How far ending a group has got.
    #[derive(Debug)]
    pub(super) enum State {
        /// It may still be sent signals; an error is the first thing that went wrong so far.
        Ending(Result<(), EndError>),
        /// Nothing more is to be sent to it.
        Done(Result<Ended, EndError>),
    }

    impl State {
        /// Send the group nothing more. What went wrong before counts over `outcome`.
        pub(super) fn finish(&mut self, outcome: Result<Ended, EndError>) {
            if let Self::Ending(so_far) = self {
                *self = Self::Done(mem::replace(so_far, Ok(())).and(outcome));
            }
        }

        /// Record that something went wrong, also once the group itself has ended.
        pub(super) fn fail(&mut self, error: EndError) {
            match self {
                Self::Ending(so_far @ Ok(())) => *so_far = Err(error),
                Self::Done(outcome @ Ok(_)) => *outcome = Err(error),
                Self::Ending(Err(_)) | Self::Done(Err(_)) => {}
            }
        }
    }

    /// A group being ended, and the child that leads it when it is this process's own.
    struct Target {
        group: Group,
        child: Option<Child>,
        /// Every process seen in the group or descended from it.
        listed: HashSet<Wrapper>,
        state: State,
    }

    impl Target {
        fn new(group: Group, child: Option<Child>) -> Self {
            Self {
                group,
                child,
                listed: HashSet::new(),
                state: State::Ending(Ok(())),
            }
        }

        /// The group's ID as a signal takes it.
        fn id(&self) -> Result<Pid, EndError> {
            Pid::try_from(self.group).map_err(|error| EndError::Signal {
                group: self.group.leader(),
                source: io::Error::other(error),
            })
        }

        fn unread(&self, source: ProcessTableError) -> EndError {
            EndError::Table {
                group: self.group.leader(),
                source,
            }
        }

        /// What the process table says of the group now, once its leader, if it is this
        /// process's child and has exited, is collected so the group can empty. A leader that is
        /// this process's own running child leads it: no other process can hold its ID
        /// meanwhile, whatever start time the table reads, as after a clock step.
        fn standing(
            &mut self,
            table: &Table,
            booted_at: Option<DateTime<Utc>>,
        ) -> Result<Standing, EndError> {
            if let Some(child) = &mut self.child
                && matches!(child.try_collect(), Ok(None))
            {
                return Ok(Standing::Led);
            }
            let started_at = table
                .started_at(self.group.leader())
                .map_err(|source| self.unread(source))?;
            Ok(self.group.standing(started_at, booted_at))
        }

        /// Whether a process of the group runs in the session recorded with it, if one was. Every
        /// member of a group is in its session, so a group with none there is gone, and its ID may
        /// be another group's.
        fn has_member(&self) -> Result<bool, EndError> {
            let leader = self.group.leader();
            let system = Table::all().map_err(|source| self.unread(source))?;
            Ok(system.processes().values().any(|process| {
                process.group() == Some(leader)
                    && !process.has_exited()
                    && self.group.session().is_none_or(|session| {
                        process.session_id().map(sysinfo::Pid::as_u32) == Some(session)
                    })
            }))
        }

        /// Leave the group alone from now on unless the process table shows it is still this
        /// one: a group whose ID is another's, or can't be read, gets no signal and no listing,
        /// nor does a group whose leader has gone and that has no member left in its session.
        fn settle(&mut self, table: &Table, booted_at: Option<DateTime<Utc>>) {
            let standing = self.standing(table, booted_at);
            let remains = standing.and_then(|standing| match standing {
                Standing::Led => Ok(true),
                // Recorded without its session, it is taken as this one.
                Standing::Leaderless if self.group.session().is_none() => Ok(true),
                Standing::Leaderless => self.has_member(),
                Standing::Reused => Ok(false),
            });
            match remains {
                Ok(true) => {}
                Ok(false) => self.state.finish(Ok(Ended::Gone)),
                Err(error) => self.state.finish(Err(error)),
            }
        }

        /// List every process descended from the group, by parent through the process table: from
        /// its leader, and from every process in it, but never a TJ runtime or what it started.
        /// Nothing can end a process by its start time when that can't be read, so one is a
        /// failure.
        fn list(&mut self) {
            let system = match Table::all() {
                Ok(system) => system,
                Err(source) => {
                    let error = self.unread(source);
                    self.state.fail(error);
                    return;
                }
            };
            let leader = self.group.leader();
            let mut children: HashMap<sysinfo::Pid, Vec<&sysinfo::Process>> = HashMap::new();
            let mut next = Vec::new();
            for (pid, process) in system.processes() {
                if let Some(parent) = process.parent() {
                    children.entry(parent).or_default().push(process);
                }
                if pid.as_u32() == leader || process.group() == Some(leader) {
                    next.push(process);
                }
            }
            let mut seen = HashSet::new();
            while let Some(process) = next.pop() {
                if !seen.insert(process.pid()) {
                    continue;
                }
                match process.is_runtime() {
                    Ok(false) => {}
                    Ok(true) => continue,
                    Err(source) => {
                        let error = self.unread(source);
                        self.state.fail(error);
                        continue;
                    }
                }
                match process.started_at() {
                    Ok(started) => {
                        self.listed
                            .insert(Wrapper::new(process.pid().as_u32(), started));
                    }
                    Err(source) => {
                        let error = self.unread(source);
                        self.state.fail(error);
                    }
                }
                next.extend(children.get(&process.pid()).into_iter().flatten());
            }
        }

        /// Send `signal` to the group if it is still this one; `false` when it is gone, also when
        /// the members left have all exited, which macOS answers with `EPERM`.
        fn signal(
            &mut self,
            signal: Option<Signal>,
            table: &Table,
            booted_at: Option<DateTime<Utc>>,
        ) -> Result<bool, EndError> {
            if self.standing(table, booted_at)? == Standing::Reused {
                return Ok(false);
            }
            match killpg(self.id()?, signal) {
                Ok(()) => Ok(true),
                Err(Errno::ESRCH) => Ok(false),
                Err(Errno::EPERM) if !self.has_member()? => Ok(false),
                Err(errno) => Err(EndError::Signal {
                    group: self.group.leader(),
                    source: errno.into(),
                }),
            }
        }

        /// Send `SIGKILL` to each listed process that still runs, by its ID and start time.
        fn kill_listed(&mut self, table: &Table) {
            let group = self.group.leader();
            for process in &self.listed {
                let killed = match process.is_running(table) {
                    Ok(false) => Ok(()),
                    Ok(true) => {
                        let pid = i32::try_from(process.pid()).expect("a process ID fits an i32");
                        match kill(Pid::from_raw(pid), Signal::SIGKILL) {
                            Ok(()) | Err(Errno::ESRCH) => Ok(()),
                            Err(errno) => Err(EndError::Process {
                                group,
                                process: process.pid(),
                                source: errno.into(),
                            }),
                        }
                    }
                    Err(source) => Err(EndError::Table { group, source }),
                };
                if let Err(error) = killed {
                    self.state.fail(error);
                }
            }
        }

        /// A listed process that still runs, or can't be told not to.
        fn survivor(&self, table: &Table) -> Option<Wrapper> {
            self.listed
                .iter()
                .copied()
                .find(|process| !matches!(process.is_running(table), Ok(false)))
        }

        /// How it ended, giving the terminal back if its child has it.
        fn into_outcome(mut self) -> Result<Ended, EndError> {
            if let Some(child) = &mut self.child {
                child.give_back();
            }
            match self.state {
                State::Done(outcome) => outcome,
                State::Ending(_) => unreachable!("sending SIGKILL finishes every group"),
            }
        }
    }

    /// Groups being ended together.
    struct Ending<'a> {
        targets: Vec<Target>,
        table: &'a Table,
        /// When the machine last booted, which tells a group recorded before it; `None` for this
        /// process's own children, which it started since.
        booted_at: Option<DateTime<Utc>>,
    }

    impl Ending<'_> {
        /// The groups that may still be sent signals.
        fn left(&mut self) -> impl Iterator<Item = &mut Target> {
            self.targets
                .iter_mut()
                .filter(|target| matches!(target.state, State::Ending(_)))
        }

        /// End them, each outcome in its group's place.
        fn run(mut self) -> Vec<Result<Ended, EndError>> {
            let (table, booted_at) = (self.table, self.booted_at);
            for target in &mut self.targets {
                target.settle(table, booted_at);
            }
            for target in self.left() {
                target.list();
            }
            for target in self.left() {
                match target.signal(Some(Signal::SIGTERM), table, booted_at) {
                    // A stopped member acts on `SIGTERM` only once it is continued. A failure here
                    // changes nothing: `SIGKILL` follows for whatever is left.
                    Ok(true) => {
                        let _ = target.signal(Some(Signal::SIGCONT), table, booted_at);
                    }
                    Ok(false) => target.state.finish(Ok(Ended::Gone)),
                    Err(error) => target.state.fail(error),
                }
            }
            let deadline = Instant::now() + GRACE;
            while Instant::now() < deadline && self.left().next().is_some() {
                thread::sleep(POLL);
                for target in self.left() {
                    // `SIGKILL` meets a failure that lasts, and reports it.
                    if let Ok(false) = target.signal(None, table, booted_at) {
                        target.state.finish(Ok(Ended::Terminated));
                    }
                }
            }
            for target in self.left() {
                target.list();
            }
            for target in self.left() {
                let there = target.signal(Some(Signal::SIGKILL), table, booted_at);
                target.state.finish(there.map(|there| {
                    if there {
                        Ended::Killed
                    } else {
                        Ended::Terminated
                    }
                }));
            }
            for target in &mut self.targets {
                target.kill_listed(table);
            }
            let deadline = Instant::now() + AFTER_KILL;
            while Instant::now() < deadline
                && self
                    .targets
                    .iter()
                    .any(|target| target.survivor(table).is_some())
            {
                thread::sleep(POLL);
            }
            for target in &mut self.targets {
                if let Some(process) = target.survivor(table) {
                    target.state.fail(EndError::Process {
                        group: target.group.leader(),
                        process: process.pid(),
                        source: io::Error::other("it still runs after SIGKILL"),
                    });
                }
            }
            self.targets.into_iter().map(Target::into_outcome).collect()
        }
    }

    pub(super) fn end(children: Vec<Child>, table: &Table) -> Vec<Result<Ended, EndError>> {
        Ending {
            targets: children
                .into_iter()
                .map(|child| Target::new(child.group(), Some(child)))
                .collect(),
            table,
            booted_at: None,
        }
        .run()
    }

    pub(super) fn end_recorded(
        groups: Vec<Group>,
        table: &Table,
        booted_at: DateTime<Utc>,
    ) -> Vec<Result<Ended, EndError>> {
        Ending {
            targets: groups
                .into_iter()
                .map(|group| Target::new(group, None))
                .collect(),
            table,
            booted_at: Some(booted_at),
        }
        .run()
    }
}

#[cfg(windows)]
mod imp {
    use std::io;

    use chrono::{DateTime, Utc};

    use super::{Child, EndError, Ended, Group, Table};
    use crate::{
        domain::session::{Standing, ports::Processes as _},
        processes::Entry,
    };

    pub(super) fn end_recorded(
        groups: Vec<Group>,
        table: &Table,
        booted_at: DateTime<Utc>,
    ) -> Vec<Result<Ended, EndError>> {
        groups
            .into_iter()
            .map(|group| table.end_one(group, booted_at))
            .collect()
    }

    impl Table {
        fn end_one(&self, group: Group, booted_at: DateTime<Utc>) -> Result<Ended, EndError> {
            let leader = group.leader();
            let table_error = |source| EndError::Table {
                group: leader,
                source,
            };
            let started_at = self.started_at(leader).map_err(table_error)?;
            if group.standing(started_at, Some(booted_at)) != Standing::Led {
                return Ok(Ended::Gone);
            }
            let mut entry = Entry::new(leader).map_err(table_error)?;
            match entry.read().map_err(table_error)? {
                None => return Ok(Ended::Gone),
                Some(process) if process.kill() => return Ok(Ended::Killed),
                Some(_) => {}
            }
            // `taskkill` also fails for a leader that has just exited, which stays listed while
            // anything holds a handle to it. sysinfo opens a process for its start time, and
            // gives that handle up once the process has no thread left, so it can't count what
            // the process has open.
            match entry.read().map_err(table_error)? {
                None => Ok(Ended::Gone),
                Some(process) if process.start_time() != 0 && process.open_files().is_none() => {
                    Ok(Ended::Gone)
                }
                Some(_) => Err(EndError::Signal {
                    group: leader,
                    source: io::Error::other("taskkill did not end it"),
                }),
            }
        }
    }

    pub(super) fn end(children: Vec<Child>, _table: &Table) -> Vec<Result<Ended, EndError>> {
        children
            .into_iter()
            .map(|mut child| {
                if matches!(child.try_collect(), Ok(Some(_))) {
                    return Ok(Ended::Gone);
                }
                let killed = child.kill().map_err(|source| EndError::Signal {
                    group: child.group().leader(),
                    source,
                });
                let _ = child.try_collect();
                killed.map(|()| Ended::Killed)
            })
            .collect()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{imp::State, *};

    #[test]
    fn the_first_failure_is_the_outcome_whether_it_came_before_or_after_the_group_ended() {
        let failure = |group| EndError::Signal {
            group,
            source: io::Error::other("refused"),
        };
        let mut before = State::Ending(Ok(()));
        before.fail(failure(1));
        before.fail(failure(2));
        before.finish(Ok(Ended::Killed));
        let mut after = State::Ending(Ok(()));
        after.finish(Ok(Ended::Terminated));
        after.fail(failure(1));
        after.fail(failure(2));
        for state in [before, after] {
            assert!(
                matches!(state, State::Done(Err(EndError::Signal { group: 1, .. }))),
                "{state:?}"
            );
        }
        let mut ended = State::Ending(Ok(()));
        ended.finish(Ok(Ended::Terminated));
        assert!(matches!(ended, State::Done(Ok(Ended::Terminated))));
    }
}
