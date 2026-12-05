use std::io;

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
    /// Whether the group's leader still runs couldn't be read.
    #[error("cannot read whether process group {group}'s leader still runs")]
    Table {
        /// The group's ID.
        group: u32,
        /// Why.
        source: ProcessTableError,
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
    /// does, checking first that each leader's ID isn't another process's. On Windows each job
    /// ended when its session process died, so only a leader that somehow outlived it is killed,
    /// by its ID. Each group's outcome is in its place.
    pub fn end(&self, groups: Vec<Group>) -> Vec<Result<Ended, EndError>> {
        imp::end_recorded(groups, self)
    }
}

#[cfg(unix)]
mod imp {
    use std::{
        collections::{HashMap, HashSet},
        thread,
        time::{Duration, Instant},
    };

    use chrono::{DateTime, Utc};
    use nix::{
        errno::Errno,
        sys::signal::{Signal, kill, killpg},
        unistd::{Pid, getpgid, getsid},
    };
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    use super::{Child, EndError, Ended, Group, Table};
    use crate::{
        domain::session::{Standing, Wrapper, ports::Processes as _},
        processes::ProcessExt as _,
    };

    /// How long a group has after `SIGTERM` before `SIGKILL`.
    const GRACE: Duration = Duration::from_secs(5);
    /// How long the killed get to be collected before ending returns.
    const AFTER_KILL: Duration = Duration::from_secs(1);
    /// How often a waiting end checks the groups.
    const POLL: Duration = Duration::from_millis(50);

    /// A group being ended, and the child that leads it when it is this process's own.
    struct Target {
        group: Group,
        child: Option<Child>,
        /// How it ended, once nothing more is to be sent to it.
        ended: Option<Ended>,
        /// The first thing that went wrong while ending it.
        failure: Option<EndError>,
    }

    impl Target {
        fn new(group: Group, child: Option<Child>) -> Self {
            Self {
                group,
                child,
                ended: None,
                failure: None,
            }
        }

        /// The group's ID as a signal takes it.
        fn id(&self) -> Pid {
            Pid::from_raw(i32::try_from(self.group.leader()).unwrap_or(i32::MAX))
        }

        /// Collect its leader if it is this process's child and has exited, so the group can
        /// empty.
        fn collect(&mut self) {
            if let Some(child) = &mut self.child {
                let _ = child.try_collect();
            }
        }

        /// What the process table says of the group now.
        fn standing(
            &mut self,
            table: &Table,
            booted_at: Option<DateTime<Utc>>,
        ) -> Result<Standing, EndError> {
            self.collect();
            let leader = self.group.leader();
            let started_at = table.started_at(leader).map_err(|source| EndError::Table {
                group: leader,
                source,
            })?;
            Ok(self.group.standing(started_at, booted_at))
        }

        /// Leave the group alone from now on unless the process table shows it is still this
        /// one: a group whose ID is another's, or can't be read, gets no signal and no listing,
        /// nor does a group whose leader has gone and that has no member left in its session.
        fn settle(&mut self, table: &Table, booted_at: Option<DateTime<Utc>>) {
            match self.standing(table, booted_at) {
                Ok(Standing::Led) => {}
                Ok(Standing::Leaderless) => {
                    if let Some(session) = self.group.session()
                        && !has_member_in(self.id(), session)
                    {
                        self.ended = Some(Ended::Gone);
                    }
                }
                Ok(Standing::Reused) => self.ended = Some(Ended::Gone),
                Err(error) => {
                    self.failure.get_or_insert(error);
                    self.ended = Some(Ended::Gone);
                }
            }
        }

        /// Send `signal` to the group if it is still this one; `false` when it is gone.
        fn signal(
            &mut self,
            signal: Option<Signal>,
            table: &Table,
            booted_at: Option<DateTime<Utc>>,
        ) -> Result<bool, EndError> {
            if self.standing(table, booted_at)? == Standing::Reused {
                return Ok(false);
            }
            match killpg(self.id(), signal) {
                Ok(()) => Ok(true),
                Err(Errno::ESRCH) => Ok(false),
                Err(errno) => Err(EndError::Signal {
                    group: self.group.leader(),
                    source: errno.into(),
                }),
            }
        }

        fn fail(&mut self, error: EndError) {
            self.failure.get_or_insert(error);
        }

        fn outcome(&mut self) -> Result<Ended, EndError> {
            match self.failure.take() {
                Some(error) => Err(error),
                None => Ok(self.ended.unwrap_or(Ended::Killed)),
            }
        }
    }

    pub(super) fn end(children: Vec<Child>, table: &Table) -> Vec<Result<Ended, EndError>> {
        let mut targets: Vec<Target> = children
            .into_iter()
            .map(|child| Target::new(child.group(), Some(child)))
            .collect();
        end_targets(&mut targets, table);
        for target in &mut targets {
            if let Some(child) = &mut target.child {
                child.give_back();
            }
        }
        targets.iter_mut().map(Target::outcome).collect()
    }

    pub(super) fn end_recorded(groups: Vec<Group>, table: &Table) -> Vec<Result<Ended, EndError>> {
        let mut targets: Vec<Target> = groups
            .into_iter()
            .map(|group| Target::new(group, None))
            .collect();
        end_targets(&mut targets, table);
        targets.iter_mut().map(Target::outcome).collect()
    }

    fn end_targets(targets: &mut [Target], table: &Table) {
        let booted_at = table.booted_at();
        for target in targets.iter_mut() {
            target.settle(table, booted_at);
        }
        let mut listed = descendants(targets);
        for target in targets.iter_mut().filter(|target| target.ended.is_none()) {
            match target.signal(Some(Signal::SIGTERM), table, booted_at) {
                // A stopped member acts on `SIGTERM` only once it is continued.
                Ok(true) => {
                    let _ = target.signal(Some(Signal::SIGCONT), table, booted_at);
                }
                Ok(false) => target.ended = Some(Ended::Gone),
                Err(error) => target.fail(error),
            }
        }
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline && targets.iter().any(|target| target.ended.is_none()) {
            thread::sleep(POLL);
            for target in targets.iter_mut().filter(|target| target.ended.is_none()) {
                if let Ok(false) = target.signal(None, table, booted_at) {
                    target.ended = Some(Ended::Terminated);
                }
            }
        }
        listed.extend(descendants(targets));
        for target in targets.iter_mut().filter(|target| target.ended.is_none()) {
            match target.signal(Some(Signal::SIGKILL), table, booted_at) {
                Ok(true) => target.ended = Some(Ended::Killed),
                Ok(false) => target.ended = Some(Ended::Terminated),
                Err(error) => target.fail(error),
            }
        }
        for process in listed {
            if process.is_running(table).unwrap_or(false)
                && let Ok(pid) = i32::try_from(process.pid())
            {
                let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
            }
        }
        let deadline = Instant::now() + AFTER_KILL;
        loop {
            let mut left = false;
            for target in targets.iter_mut() {
                left |= target.ended == Some(Ended::Killed)
                    && matches!(target.signal(None, table, booted_at), Ok(true));
            }
            if !left || Instant::now() >= deadline {
                break;
            }
            thread::sleep(POLL);
        }
    }

    /// Whether a process in group `group` is in the session `session`. Every member of a group is
    /// in its session, so a group with none there is gone, and its ID may be another group's.
    fn has_member_in(group: Pid, session: u32) -> bool {
        let Ok(mut system) = System::new() else {
            // Unread, the group is taken as this one, as when its leader is read.
            return true;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        system.processes().keys().any(|pid| {
            i32::try_from(pid.as_u32()).is_ok_and(|raw| {
                let pid = Pid::from_raw(raw);
                getpgid(Some(pid)).is_ok_and(|of| of == group)
                    && getsid(Some(pid))
                        .is_ok_and(|of| u32::try_from(of.as_raw()).is_ok_and(|of| of == session))
            })
        })
    }

    /// Whether `process` is a TJ runtime, `tj --state <folder> runtime`, which every session of a
    /// state folder shares: a session started from a client may have started it, but ending
    /// that session never ends it.
    fn is_runtime(process: &sysinfo::Process) -> bool {
        let arguments = process.cmd();
        arguments.last().is_some_and(|last| last == "runtime")
            && arguments.iter().any(|argument| argument == "--state")
    }

    /// Every process descended from the groups still being ended, by parent through the process
    /// table: from each leader, and from every process whose group is one of them. A process that
    /// can't be read is left out, since nothing can end it by its start time.
    fn descendants(targets: &[Target]) -> Vec<Wrapper> {
        let Ok(mut system) = System::new() else {
            return Vec::new();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet),
        );
        let groups: HashSet<i32> = targets
            .iter()
            .filter(|target| target.ended.is_none())
            .map(|target| target.id().as_raw())
            .collect();
        let mut children: HashMap<sysinfo::Pid, Vec<sysinfo::Pid>> = HashMap::new();
        let mut roots = Vec::new();
        for (pid, process) in system.processes() {
            if let Some(parent) = process.parent() {
                children.entry(parent).or_default().push(*pid);
            }
            let Ok(raw) = i32::try_from(pid.as_u32()) else {
                continue;
            };
            let in_group = getpgid(Some(Pid::from_raw(raw)))
                .is_ok_and(|group| groups.contains(&group.as_raw()));
            if groups.contains(&raw) || in_group {
                roots.push(*pid);
            }
        }
        let mut seen: HashSet<sysinfo::Pid> = HashSet::new();
        let mut found = Vec::new();
        let mut next = roots;
        while let Some(pid) = next.pop() {
            if !seen.insert(pid) || system.process(pid).is_some_and(is_runtime) {
                continue;
            }
            if let Some(started) = system
                .process(pid)
                .and_then(|process| process.started_at().ok())
            {
                found.push(Wrapper::new(pid.as_u32(), started));
            }
            next.extend(children.get(&pid).into_iter().flatten().copied());
        }
        found
    }
}

#[cfg(windows)]
mod imp {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    use super::{Child, EndError, Ended, Group, Table};
    use crate::domain::session::{
        Standing,
        ports::{ProcessTableError, Processes as _},
    };

    pub(super) fn end_recorded(groups: Vec<Group>, table: &Table) -> Vec<Result<Ended, EndError>> {
        let booted_at = table.booted_at();
        groups
            .into_iter()
            .map(|group| end_one(group, table, booted_at))
            .collect()
    }

    fn end_one(
        group: Group,
        table: &Table,
        booted_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<Ended, EndError> {
        let leader = group.leader();
        let table_error = |source| EndError::Table {
            group: leader,
            source,
        };
        let started_at = table.started_at(leader).map_err(table_error)?;
        if group.standing(started_at, booted_at) != Standing::Led {
            return Ok(Ended::Gone);
        }
        let pid = Pid::from_u32(leader);
        let mut system = System::new()
            .map_err(|e| ProcessTableError(Box::new(e)))
            .map_err(table_error)?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        Ok(match system.process(pid) {
            Some(process) if process.kill() => Ended::Killed,
            _ => Ended::Gone,
        })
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
