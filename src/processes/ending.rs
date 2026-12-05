use std::io;

use thiserror::Error;

use super::{Table, child::Child};
use crate::domain::session::{Group, ports::ProcessTableError};

/// How a group ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// End `children` together, as a session ends: on Unix `SIGTERM` to every group, up to 5 seconds
/// for them to empty, then `SIGKILL` to those left, and to each descendant listed before either
/// signal that is still alive, by its ID and start time. On Windows each job is terminated. Every
/// child gives the terminal back. Every group is ended before the first failure is returned.
pub fn end(children: Vec<Child>) -> Result<Vec<Ended>, EndError> {
    imp::end(children, &Table)
}

impl Table {
    /// End `group`, which a session process that has since died started: as [`end`], checking
    /// first that its leader's ID isn't another process's. On Windows its job ended it when the
    /// session process died, so only a leader that somehow outlived it is killed, by its ID.
    pub fn end(&self, group: Group) -> Result<Ended, EndError> {
        imp::end_recorded(group, self)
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
        unistd::{Pid, getpgid},
    };
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

    use super::{Child, EndError, Ended, Group, Table};
    use crate::domain::session::{Standing, Wrapper, ports::Processes as _};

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
        ended: Option<Ended>,
    }

    impl Target {
        /// The group's ID as a signal takes it.
        fn id(&self) -> Pid {
            Pid::from_raw(i32::try_from(self.group.leader()).unwrap_or(i32::MAX))
        }

        /// Collect its leader if it is this process's child and has exited, so the group can
        /// empty.
        fn collect(&mut self) {
            if let Some(child) = &mut self.child {
                let _ = child.try_wait();
            }
        }

        /// Send `signal` to the group if it is still this one; `false` when it is gone.
        fn signal(&mut self, signal: Option<Signal>, table: &Table) -> Result<bool, EndError> {
            self.collect();
            let leader = self.group.leader();
            let started_at = table.started_at(leader).map_err(|source| EndError::Table {
                group: leader,
                source,
            })?;
            let standing = self.group.standing(started_at);
            if standing == Standing::Reused {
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
    }

    pub(super) fn end(children: Vec<Child>, table: &Table) -> Result<Vec<Ended>, EndError> {
        let mut targets: Vec<Target> = children
            .into_iter()
            .map(|child| Target {
                group: child.group(),
                child: Some(child),
                ended: None,
            })
            .collect();
        let ended = end_targets(&mut targets, table);
        for target in &mut targets {
            if let Some(child) = &mut target.child {
                child.give_back();
            }
        }
        ended
    }

    pub(super) fn end_recorded(group: Group, table: &Table) -> Result<Ended, EndError> {
        let mut targets = [Target {
            group,
            child: None,
            ended: None,
        }];
        Ok(end_targets(&mut targets, table)?
            .pop()
            .unwrap_or(Ended::Gone))
    }

    fn end_targets(targets: &mut [Target], table: &Table) -> Result<Vec<Ended>, EndError> {
        let mut failure = None;
        let mut listed = descendants(targets);
        for target in targets.iter_mut() {
            match target.signal(Some(Signal::SIGTERM), table) {
                Ok(true) => {}
                Ok(false) => target.ended = Some(Ended::Gone),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline && targets.iter().any(|target| target.ended.is_none()) {
            thread::sleep(POLL);
            for target in targets.iter_mut().filter(|target| target.ended.is_none()) {
                if let Ok(false) = target.signal(None, table) {
                    target.ended = Some(Ended::Terminated);
                }
            }
        }
        listed.extend(descendants(targets));
        for target in targets.iter_mut().filter(|target| target.ended.is_none()) {
            match target.signal(Some(Signal::SIGKILL), table) {
                Ok(true) => target.ended = Some(Ended::Killed),
                Ok(false) => target.ended = Some(Ended::Terminated),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        for process in listed {
            if process.is_running(table).unwrap_or(false) {
                let pid = Pid::from_raw(i32::try_from(process.pid()).unwrap_or(i32::MAX));
                let _ = kill(pid, Signal::SIGKILL);
            }
        }
        let deadline = Instant::now() + AFTER_KILL;
        loop {
            let mut left = false;
            for target in targets.iter_mut() {
                target.collect();
                left |= matches!(target.signal(None, table), Ok(true));
            }
            if !left || Instant::now() >= deadline {
                break;
            }
            thread::sleep(POLL);
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(targets
                .iter()
                .map(|target| target.ended.unwrap_or(Ended::Killed))
                .collect()),
        }
    }

    /// Every process descended from the targets' groups, by parent through the process table:
    /// from each leader, and from every process whose group is a target's. A process that
    /// can't be read is left out, since nothing can end it by its start time.
    fn descendants(targets: &[Target]) -> Vec<Wrapper> {
        let Ok(mut system) = System::new() else {
            return Vec::new();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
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
            let raw = i32::try_from(pid.as_u32()).unwrap_or(i32::MAX);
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
            if !seen.insert(pid) {
                continue;
            }
            if let Some(started) = system
                .process(pid)
                .and_then(|process| start_time(process.start_time()))
            {
                found.push(Wrapper::new(pid.as_u32(), started));
            }
            next.extend(children.get(&pid).into_iter().flatten().copied());
        }
        found
    }

    /// A start time the process table gave, in seconds since the epoch; zero means unknown.
    fn start_time(seconds: u64) -> Option<DateTime<Utc>> {
        i64::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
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

    pub(super) fn end_recorded(group: Group, table: &Table) -> Result<Ended, EndError> {
        let leader = group.leader();
        let table_error = |source| EndError::Table {
            group: leader,
            source,
        };
        if group.standing(table.started_at(leader).map_err(table_error)?) != Standing::Led {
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

    pub(super) fn end(children: Vec<Child>, _table: &Table) -> Result<Vec<Ended>, EndError> {
        let mut failure = None;
        let mut ended = Vec::new();
        for mut child in children {
            if matches!(child.try_wait(), Ok(Some(_))) {
                ended.push(Ended::Gone);
                continue;
            }
            match child.kill() {
                Ok(()) => ended.push(Ended::Killed),
                Err(source) => {
                    failure.get_or_insert(EndError::Signal {
                        group: child.group().leader(),
                        source,
                    });
                }
            }
            let _ = child.try_wait();
        }
        failure.map_or(Ok(ended), Err)
    }
}
