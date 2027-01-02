//! Ending process groups with signals, on Linux and macOS.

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

use sysinfo::System;

use super::{Child, EndError, Ended, GRACE, Group, POLL, Table};
use crate::{
    domain::session::{
        Standing, Wrapper,
        ports::{ProcessTableError, Processes},
    },
    processes::ProcessExt,
};

/// How long the killed get to go before what still runs is reported.
const AFTER_KILL: Duration = Duration::from_secs(1);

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

/// Whether a look for a group's members also asks who holds its leader's ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leader {
    /// The leader isn't this process's running child: a process that started at another time
    /// under its ID has taken it.
    Checked,
    /// The leader may be this process's own child, whose start time a clock step can shift.
    Unchecked,
}

/// What a look at whether a group is still this one is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Listing or signalling it, which must never reach another group's processes.
    Act,
    /// Waiting for it to empty, which sends no signal and leaves the costlier look to the next
    /// one that does.
    Poll,
}

/// A group being ended, and the child that leads it when it is this process's own.
struct Target {
    group: Group,
    child: Option<Child>,
    /// Every process seen in the group or descended from it.
    listed: HashSet<Wrapper>,
    /// Whether `SIGKILL` was sent to the group, which then takes a moment to empty.
    killed: bool,
    /// Whether its child had exited by the end of the grace, so nothing killed it.
    closed: bool,
    state: State,
}

impl Target {
    fn new(group: Group, child: Option<Child>) -> Self {
        Self {
            group,
            child,
            listed: HashSet::new(),
            killed: false,
            closed: false,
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
        table: &impl Processes,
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

    /// Whether the group is still this one, read before it is listed or signalled: its leader's
    /// ID isn't another process's. When the leader can't be read, only a member seen in the
    /// session recorded with the group confirms it.
    fn confirmed(
        &mut self,
        table: &impl Processes,
        booted_at: Option<DateTime<Utc>>,
        look: Look,
    ) -> Result<bool, EndError> {
        match self.standing(table, booted_at) {
            // With its leader gone, the group may have emptied since the last look, and its ID
            // be another group's.
            Ok(Standing::Leaderless) if look == Look::Act && self.group.session().is_some() => {
                self.has_member(Leader::Checked)
            }
            Ok(standing) => Ok(standing != Standing::Reused),
            Err(error) => self.member_confirms(error),
        }
    }

    /// Whether the group is still this one when its leader couldn't be read, for `error`: a
    /// member seen in the session recorded with it says it is, and no member anywhere there
    /// that it is gone, as does a whole table that shows another process holds its ID.
    /// Anything else leaves it unconfirmed, so it gets no signal and no listing, since its ID
    /// may be another group's.
    fn member_confirms(&self, error: EndError) -> Result<bool, EndError> {
        match (self.group.session(), self.has_member(Leader::Checked)) {
            (Some(_), Ok(true)) => Ok(true),
            (_, Ok(false)) => Ok(false),
            (None, Ok(true)) | (_, Err(_)) => Err(error),
        }
    }

    /// Whether a process of the group runs in the session recorded with it, if one was. Every
    /// member of a group is in its session, so a group with none there is gone, and its ID may
    /// be another group's. A member that was seen settles it, whatever else couldn't be read,
    /// unless `check` finds its ID taken.
    fn has_member(&self, check: Leader) -> Result<bool, EndError> {
        let (system, complete) = Table::all().map_err(|source| self.unread(source))?;
        self.member_in(&system, complete, check)
    }

    /// [`Self::has_member`] as the processes listed in `system` show it.
    fn member_in(
        &self,
        system: &System,
        complete: Result<(), ProcessTableError>,
        check: Leader,
    ) -> Result<bool, EndError> {
        let leader = self.group.leader();
        // A process can take the ID, and start a session of the same number, only once the
        // group has emptied, so its members are then another's. An exited one that nothing has
        // collected still shows when it started.
        if check == Leader::Checked
            && let Some(process) = system.process(sysinfo::Pid::from_u32(leader))
        {
            let started = process.started_at().map_err(|source| self.unread(source))?;
            if self.group.standing(Some(started), None) == Standing::Reused {
                return Ok(false);
            }
        }
        let seen = system.processes().values().any(|process| {
            process.group() == Some(leader)
                && !process.has_exited()
                && self.group.session().is_none_or(|session| {
                    process.session_id().map(sysinfo::Pid::as_u32) == Some(session)
                })
        });
        if seen {
            // The list can miss whoever has the ID now, so a member counts only once the
            // system says no process has it.
            if check == Leader::Checked
                && system.process(sysinfo::Pid::from_u32(leader)).is_none()
                && kill(self.id()?, None) != Err(Errno::ESRCH)
            {
                return Err(self.unread(ProcessTableError(
                    "the process holding the group's ID is missing from the list".into(),
                )));
            }
            return Ok(true);
        }
        complete
            .map(|()| false)
            .map_err(|source| self.unread(source))
    }

    /// Whether the members left have all exited, after `killpg` answered `EPERM`: macOS does
    /// for such a group, and elsewhere it means a live member this user can't signal.
    fn only_exited(&self) -> bool {
        cfg!(target_os = "macos") && matches!(self.has_member(Leader::Unchecked), Ok(false))
    }

    /// Leave the group alone from now on unless the process table shows it is still this
    /// one: a group whose ID is another's gets no signal and no listing, nor does a group
    /// whose leader has gone and that has no member left in its session. When the leader can't
    /// be read, a recorded group waits for another try, and this process's own child's, which
    /// nothing may try again, goes on only while a member is seen in its session.
    fn settle(&mut self, table: &impl Processes, booted_at: Option<DateTime<Utc>>) {
        let remains = match self.standing(table, booted_at) {
            Ok(Standing::Led) => Ok(true),
            Ok(Standing::Reused) => Ok(false),
            // Recorded without its session, it is taken as this one.
            Ok(Standing::Leaderless) if self.group.session().is_none() => Ok(true),
            Ok(Standing::Leaderless) => self.has_member(Leader::Checked),
            Err(error) if self.child.is_some() => self.member_confirms(error),
            Err(error) => Err(error),
        };
        match remains {
            Ok(true) => {}
            Ok(false) => self.state.finish(Ok(Ended::Gone)),
            Err(error) => self.state.finish(Err(error)),
        }
    }

    /// List every process descended from the group, by parent through the process table: from
    /// its leader, and from every process in it, but never a TJ runtime or what it started.
    /// Nothing is listed unless the group is still this one. What can't be read is a failure,
    /// and the rest is listed all the same.
    fn list(&mut self, table: &impl Processes, booted_at: Option<DateTime<Utc>>) {
        match self.confirmed(table, booted_at, Look::Act) {
            Ok(true) => {}
            // Signalling it finds it gone too.
            Ok(false) => return,
            Err(error) => {
                self.state.fail(error);
                return;
            }
        }
        let system = match Table::all() {
            Ok((system, complete)) => {
                if let Err(source) = complete {
                    let error = self.unread(source);
                    self.state.fail(error);
                }
                system
            }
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
            let runtime = process.is_runtime().unwrap_or_else(|source| {
                let error = self.unread(source);
                self.state.fail(error);
                // Every session shares the runtime, so a `tj` that may be it is spared.
                process.name() == "tj"
            });
            if runtime {
                continue;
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

    /// Send `signal` to the group if it is still this one, as [`Self::confirmed`] reads it;
    /// `false` when it is gone.
    fn signal(
        &mut self,
        signal: Option<Signal>,
        table: &impl Processes,
        booted_at: Option<DateTime<Utc>>,
    ) -> Result<bool, EndError> {
        let look = if signal.is_some() {
            Look::Act
        } else {
            Look::Poll
        };
        if !self.confirmed(table, booted_at, look)? {
            return Ok(false);
        }
        match killpg(self.id()?, signal) {
            Ok(()) => Ok(true),
            Err(Errno::ESRCH) => Ok(false),
            // A poll, which sends no signal, leaves the costlier look to the next signal.
            Err(Errno::EPERM) if signal.is_some() && self.only_exited() => Ok(false),
            Err(errno) => Err(EndError::Signal {
                group: self.group.leader(),
                source: errno.into(),
            }),
        }
    }

    /// Send `SIGKILL` to each listed process that still runs, by its ID and start time, and
    /// fail with the first of them, or the first that couldn't be read or signalled.
    fn kill_listed(&self, table: &impl Processes) -> Result<(), EndError> {
        let group = self.group.leader();
        let mut gone = Ok(());
        for process in &self.listed {
            let source = match process.is_running(table) {
                Ok(false) => continue,
                Ok(true) => {
                    let pid = i32::try_from(process.pid()).expect("a process ID fits an i32");
                    match kill(Pid::from_raw(pid), Signal::SIGKILL) {
                        Ok(()) => io::Error::other("it still runs after SIGKILL"),
                        Err(Errno::ESRCH) => continue,
                        Err(errno) => errno.into(),
                    }
                }
                Err(source) => {
                    gone = gone.and(Err(EndError::Table { group, source }));
                    continue;
                }
            };
            gone = gone.and(Err(EndError::Process {
                group,
                process: process.pid(),
                source,
            }));
        }
        gone
    }

    /// Fail if the group, once killed, still has a member that runs: exited ones that nothing
    /// has collected also keep a group there.
    fn emptied(
        &mut self,
        table: &impl Processes,
        booted_at: Option<DateTime<Utc>>,
    ) -> Result<(), EndError> {
        match self.signal(None, table, booted_at) {
            Ok(false) => Ok(()),
            Ok(true) if !self.has_member(Leader::Unchecked)? => Ok(()),
            Ok(true) => Err(EndError::Signal {
                group: self.group.leader(),
                source: io::Error::other("it still runs after SIGKILL"),
            }),
            Err(_) if self.only_exited() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// How it ended, giving the terminal back if its child has it and letting the child go
    /// without waiting for it.
    fn into_outcome(mut self) -> Result<Ended, EndError> {
        if let Some(child) = &mut self.child {
            child.give_back();
            child.mark_ended();
        }
        match self.state {
            State::Done(outcome) => outcome,
            State::Ending(_) => unreachable!("sending SIGKILL finishes every group"),
        }
    }
}

/// Groups being ended together.
struct Ending<'a, P> {
    targets: Vec<Target>,
    table: &'a P,
    /// When the machine last booted, which tells a group recorded before it; `None` for this
    /// process's own children, which it started since.
    booted_at: Option<DateTime<Utc>>,
}

impl<P: Processes> Ending<'_, P> {
    /// The groups that may still be sent signals.
    fn left(&mut self) -> impl Iterator<Item = &mut Target> {
        self.targets
            .iter_mut()
            .filter(|target| matches!(target.state, State::Ending(_)))
    }

    /// Record what still runs of each, or can't be read, once the killed have had their time.
    fn report_left(&mut self) {
        for target in &mut self.targets {
            if let Err(error) = target.kill_listed(self.table) {
                target.state.fail(error);
            }
            if target.killed
                && let Err(error) = target.emptied(self.table, self.booted_at)
            {
                target.state.fail(error);
            }
        }
    }

    /// End them, and give each back in its place with its outcome.
    fn run(mut self) -> Vec<Target> {
        let (table, booted_at) = (self.table, self.booted_at);
        for target in &mut self.targets {
            target.settle(table, booted_at);
        }
        for target in self.left() {
            target.list(table, booted_at);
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
        for target in &mut self.targets {
            let child = target.child.as_mut();
            target.closed = child.is_some_and(|child| matches!(child.try_collect(), Ok(Some(_))));
        }
        for target in self.left() {
            target.list(table, booted_at);
        }
        for target in self.left() {
            let there = target.signal(Some(Signal::SIGKILL), table, booted_at);
            target.killed = matches!(there, Ok(true));
            target.state.finish(there.map(|there| {
                if there {
                    Ended::Killed
                } else {
                    Ended::Terminated
                }
            }));
        }
        let deadline = Instant::now() + AFTER_KILL;
        loop {
            let mut left = false;
            for target in &mut self.targets {
                left |= target.kill_listed(table).is_err();
                left |=
                    target.killed && !matches!(target.signal(None, table, booted_at), Ok(false));
            }
            if !left {
                break;
            }
            if Instant::now() >= deadline {
                self.report_left();
                break;
            }
            thread::sleep(POLL);
        }
        self.targets
    }
}

/// End `children` together, as [`super::end`] says.
fn end_children(children: Vec<Child>, table: &impl Processes) -> Vec<Target> {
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

pub(super) fn end(children: Vec<Child>, table: &impl Processes) -> Vec<Result<Ended, EndError>> {
    end_children(children, table)
        .into_iter()
        .map(Target::into_outcome)
        .collect()
}

pub(super) fn close(child: Child, table: &impl Processes) -> (bool, Result<Ended, EndError>) {
    let target = end_children(vec![child], table)
        .pop()
        .expect("each child given has its outcome");
    (target.closed, target.into_outcome())
}

pub(super) fn end_recorded(
    groups: Vec<Group>,
    table: &impl Processes,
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
    .into_iter()
    .map(Target::into_outcome)
    .collect()
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, process::Command};

    use nix::unistd::getsid;
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};

    use super::*;
    use crate::processes::{child::Seat, ending};

    /// A process table that answers one look at a group's leader, with when it started, and then,
    /// as when this process has run out of file handles, can read nothing more of a leader.
    struct ReadOnce(Cell<Option<DateTime<Utc>>>);

    impl Processes for ReadOnce {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            self.0
                .take()
                .map(Some)
                .ok_or_else(|| ProcessTableError("out of file handles".into()))
        }
    }

    #[test]
    fn a_group_whose_leader_cannot_be_read_gets_no_signal_without_a_member_in_its_session() {
        let mut sleeper = Command::new("sleep");
        sleeper.arg("600");
        // It leads a session of its own, so it stands for a group that has taken the recorded
        // group's ID: the recorded session, this process's, has no member of it.
        let mut other = Child::start(sleeper, Seat::Apart).unwrap();
        let session = u32::try_from(getsid(None).unwrap().as_raw()).unwrap();
        let group = other.group();
        let recorded = Group::new(group.leader(), group.started_at(), Some(session));
        let first = Table.started_at(group.leader()).unwrap().unwrap();
        let outcome = end_recorded(
            vec![recorded],
            &ReadOnce(Cell::new(Some(first))),
            Table.booted_at().unwrap(),
        );
        let running = matches!(other.try_collect(), Ok(None));
        let ended = ending::end(vec![other]);
        assert!(running, "{outcome:?}");
        assert!(matches!(outcome[..], [Ok(Ended::Gone)]), "{outcome:?}");
        assert!(matches!(ended.unwrap()[..], [Ended::Terminated]));
    }

    #[test]
    fn a_member_of_a_group_whose_id_another_process_has_since_taken_gets_no_signal() {
        let mut sleeper = Command::new("sleep");
        sleeper.arg("600");
        // It stands for a process that took the recorded group's ID and started a session of its
        // own, so its session is that ID, as the recorded group's was.
        let mut other = Child::start(sleeper, Seat::Apart).unwrap();
        let group = other.group();
        let earlier = group.started_at() - chrono::TimeDelta::minutes(5);
        let recorded = Group::new(group.leader(), earlier, group.session());
        // The one look finds the recorded leader, before its ID is taken.
        let outcome = end_recorded(
            vec![recorded],
            &ReadOnce(Cell::new(Some(earlier))),
            DateTime::UNIX_EPOCH,
        );
        let running = matches!(other.try_collect(), Ok(None));
        let ended = ending::end(vec![other]);
        assert!(running, "{outcome:?}");
        assert!(matches!(outcome[..], [Ok(Ended::Gone)]), "{outcome:?}");
        assert!(matches!(ended.unwrap()[..], [Ended::Terminated]));
    }

    #[test]
    fn an_exited_process_that_took_the_recorded_leader_s_id_leaves_its_group_alone() {
        // It stands for a process that took the recorded group's ID, started a session of its
        // own and a child in it, and exited with its parent yet to collect it.
        let mut shell = Command::new("sh");
        shell.args(["-c", "sleep 600 & exit 0"]);
        let other = Child::start(shell, Seat::Apart).unwrap();
        let group = other.group();
        let earlier = group.started_at() - chrono::TimeDelta::minutes(5);
        let recorded = Group::new(group.leader(), earlier, group.session());
        while Table.started_at(group.leader()).unwrap().is_some() {
            thread::sleep(Duration::from_millis(10));
        }
        let outcome = end_recorded(vec![recorded], &Table, DateTime::UNIX_EPOCH);
        let ended = ending::end(vec![other]);
        // macOS lists no exited process, so there TJ can't tell whose group it is.
        #[cfg(target_os = "macos")]
        assert!(
            matches!(outcome[..], [Err(EndError::Table { .. })]),
            "{outcome:?}"
        );
        #[cfg(not(target_os = "macos"))]
        assert!(matches!(outcome[..], [Ok(Ended::Gone)]), "{outcome:?}");
        // The child was still there to end.
        assert!(matches!(ended.unwrap()[..], [Ended::Terminated]));
    }

    /// A process table that shows a group's leader once, and after that no process with its ID.
    struct LeaderGoes(Cell<Option<DateTime<Utc>>>);

    impl Processes for LeaderGoes {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(self.0.take())
        }
    }

    #[test]
    fn a_group_whose_leader_has_gone_gets_no_signal_without_a_member_in_its_session() {
        let mut shell = Command::new("sh");
        shell.args(["-c", "sleep 600 & exit 0"]);
        // What is left stands for a group that took the recorded group's ID after it emptied: its
        // session isn't the recorded one, this process's.
        let mut other = Child::start(shell, Seat::Apart).unwrap();
        let group = other.group();
        while matches!(other.try_collect(), Ok(None)) {
            thread::sleep(Duration::from_millis(10));
        }
        let session = u32::try_from(getsid(None).unwrap().as_raw()).unwrap();
        let recorded = Group::new(group.leader(), group.started_at(), Some(session));
        // The one look finds the recorded leader, before the group empties.
        let outcome = end_recorded(
            vec![recorded],
            &LeaderGoes(Cell::new(Some(group.started_at()))),
            DateTime::UNIX_EPOCH,
        );
        let ended = ending::end(vec![other]);
        assert!(matches!(outcome[..], [Ok(Ended::Gone)]), "{outcome:?}");
        // The other group was still there to end.
        assert!(matches!(ended.unwrap()[..], [Ended::Terminated]));
    }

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

    #[test]
    fn a_member_does_not_count_when_the_list_misses_the_holder_of_the_group_s_id() {
        let mut shell = Command::new("sh");
        shell.args(["-c", "sleep 600 & wait"]);
        // It leads a session of its own, as a group does that has taken the recorded
        // group's ID and started a session of that number.
        let other = Child::start(shell, Seat::Apart).unwrap();
        let group = other.group();
        let member = loop {
            let (system, _) = Table::all().unwrap();
            let found = system.processes().values().find(|process| {
                process.group() == Some(group.leader()) && process.pid().as_u32() != group.leader()
            });
            if let Some(found) = found {
                break found.pid();
            }
            thread::sleep(Duration::from_millis(10));
        };
        let mut system = System::new().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[member]),
            true,
            ProcessRefreshKind::nothing(),
        );
        let recorded = Group::new(group.leader(), group.started_at(), Some(group.leader()));
        let counted = Target::new(recorded, None).member_in(&system, Ok(()), Leader::Checked);
        ending::end(vec![other]).unwrap();
        assert!(
            matches!(counted, Err(EndError::Table { .. })),
            "{counted:?}"
        );
    }
}
