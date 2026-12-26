//! Ending each session's job, on Windows.

use std::{io, thread, time::Instant};

use chrono::{DateTime, Utc};
use send_ctrlc::Interruptible;

use super::{Child, EndError, Ended, GRACE, Group, POLL};
use crate::{
    domain::session::{Standing, ports::Processes},
    processes::Entry,
};

pub(super) fn end_recorded(
    groups: Vec<Group>,
    table: &impl Processes,
    booted_at: DateTime<Utc>,
) -> Vec<Result<Ended, EndError>> {
    groups
        .into_iter()
        .map(|group| group.end_alone(table, booted_at))
        .collect()
}

impl Group {
    /// End what is left of it, its leader, which outlived the job it ran in.
    fn end_alone(
        self,
        table: &impl Processes,
        booted_at: DateTime<Utc>,
    ) -> Result<Ended, EndError> {
        let leader = self.leader();
        let table_error = |source| EndError::Table {
            group: leader,
            source,
        };
        let started_at = table.started_at(leader).map_err(table_error)?;
        if self.standing(started_at, Some(booted_at)) != Standing::Led {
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

pub(super) fn end(children: Vec<Child>, _table: &impl Processes) -> Vec<Result<Ended, EndError>> {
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

/// Every child leads a process group of its own, which an event sent to its ID reaches alone.
impl Interruptible for Child {
    fn pid(&mut self) -> io::Result<Option<u32>> {
        let exited = self.try_collect().map_err(io::Error::other)?;
        Ok(exited.is_none().then(|| self.group().leader()))
    }
}

pub(super) fn close(mut child: Child, table: &impl Processes) -> (bool, Result<Ended, EndError>) {
    // Ctrl+Break. One that can't be asked, as without a console, is killed.
    if child.terminate().is_ok() {
        let until = Instant::now() + GRACE;
        while matches!(child.try_collect(), Ok(None)) && Instant::now() < until {
            thread::sleep(POLL);
        }
    }
    let ended = end(vec![child], table)
        .pop()
        .expect("each child given has its outcome");
    (matches!(ended, Ok(Ended::Gone)), ended)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::processes::{Table, child::Seat};

    #[test]
    fn a_client_at_the_terminal_closes_by_itself_when_asked() {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-Command", "Start-Sleep 600"]);
        let child = Child::start(command, Seat::Terminal).unwrap();

        let (closed, ended) = close(child, &Table);

        assert!(closed);
        assert_eq!(ended.unwrap(), Ended::Gone);
    }
}
