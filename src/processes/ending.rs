#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{io, time::Duration};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Table, child::Child};
use crate::domain::session::{Group, ports::ProcessTableError};

#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
use windows as imp;

/// How long what is asked to end has before it is killed.
const GRACE: Duration = Duration::from_secs(5);
/// How often a waiting end looks whether it has ended.
const POLL: Duration = Duration::from_millis(50);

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

/// End `child` as [`end`] does, and say too whether it closed by itself, as its client does when
/// asked to, rather than being killed. On Windows it is asked with Ctrl+Break, and has as long.
/// What it started may have been killed either way.
pub fn close(child: Child) -> (bool, Result<Ended, EndError>) {
    imp::close(child, &Table)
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
