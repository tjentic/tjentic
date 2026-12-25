//! Ending each session's job, on Windows.

use std::io;

use chrono::{DateTime, Utc};

use super::{Child, EndError, Ended, Group};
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

pub(super) fn close(child: Child, table: &impl Processes) -> (bool, Result<Ended, EndError>) {
    let ended = end(vec![child], table)
        .pop()
        .expect("each child given has its outcome");
    (matches!(ended, Ok(Ended::Gone)), ended)
}
