/// Children a session starts, each in a process group or job of its own.
mod child;
/// Ending a session's process groups, and those of a session process that died.
mod ending;
/// The signals that ask a session process to end.
mod signals;
/// The terminal's foreground, handed to the interactive client and taken back.
#[cfg(unix)]
mod terminal;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use easy_ext::ext;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

use crate::domain::session::ports::{ProcessTableError, Processes};

pub use child::{Child, Seat, StartError};
pub use ending::{EndError, Ended, end};
pub use signals::{Endings, EndingsError};
#[cfg(unix)]
pub use terminal::TerminalError;

/// Seconds since the Unix epoch at which sysinfo saw a process start; zero means it could not
/// inspect the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StartTime(u64);

impl StartTime {
    fn time(self) -> Result<DateTime<Utc>, ProcessTableError> {
        let unknown = || {
            ProcessTableError(Box::new(std::io::Error::other(
                "unknown process start time",
            )))
        };
        if self.0 == 0 {
            return Err(unknown());
        }
        i64::try_from(self.0)
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .ok_or_else(unknown)
    }
}

/// What the process table says about one process.
#[ext(ProcessExt)]
impl sysinfo::Process {
    /// Whether it has exited; a zombie waits only for its parent to collect it.
    fn has_exited(&self) -> bool {
        matches!(
            self.status(),
            sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
        )
    }

    /// When it started.
    fn started_at(&self) -> Result<DateTime<Utc>, ProcessTableError> {
        StartTime(self.start_time()).time()
    }
}

/// The operating system's process table.
#[derive(Debug, Default)]
pub struct Table;

impl Processes for Table {
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        let pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        match system.process(pid) {
            Some(process) if !process.has_exited() => process.started_at().map(Some),
            _ => Ok(None),
        }
    }
}

impl Table {
    /// A running Codex process that names this session on its command line, such as a plain
    /// `codex resume <id>`. TJ's own launcher, this process and their ancestors do not count.
    pub fn codex_holding(&self, id: Uuid, launcher: u32) -> Result<Option<u32>, ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        let mut ours = HashSet::new();
        for start in [launcher, std::process::id()] {
            let mut next = Some(Pid::from_u32(start));
            while let Some(pid) = next {
                if !ours.insert(pid) {
                    break;
                }
                next = system.process(pid).and_then(sysinfo::Process::parent);
            }
        }
        let session = id.to_string();
        for (pid, process) in system.processes() {
            if ours.contains(pid) || process.has_exited() {
                continue;
            }
            let codex = process.name().to_string_lossy().contains("codex")
                || process
                    .cmd()
                    .iter()
                    .take(2)
                    .any(|arg| arg.to_string_lossy().contains("codex"));
            if codex
                && process
                    .cmd()
                    .iter()
                    .any(|arg| arg.to_string_lossy() == session)
            {
                return Ok(Some(pid.as_u32()));
            }
        }
        Ok(None)
    }
}

/// Make this process's standard input, output and error handles not inheritable, so a child
/// gets them only where its command names them: Rust's standard library duplicates those as
/// inheritable for the start alone. Otherwise every child inherits them, and a runtime that
/// outlives this `tj` keeps its output pipes open for whatever reads them to their end (#391).
/// Each is replaced by a duplicate that isn't inheritable, and the original closed.
#[cfg(windows)]
pub fn withhold_standard_handles() -> Result<(), WithholdError> {
    use filedescriptor::{FileDescriptor, StdioDescriptor};
    fn withhold(
        stream: StdioDescriptor,
        handle: &impl std::os::windows::io::AsRawHandle,
    ) -> Result<(), filedescriptor::Error> {
        let private = FileDescriptor::dup(handle)?;
        // `redirect_stdio` installs a duplicate of `private`, which isn't inheritable either,
        // and returns the original, which closes as it drops.
        drop(FileDescriptor::redirect_stdio(&private, stream)?);
        Ok(())
    }
    withhold(StdioDescriptor::Stdin, &std::io::stdin())
        .and_then(|()| withhold(StdioDescriptor::Stdout, &std::io::stdout()))
        .and_then(|()| withhold(StdioDescriptor::Stderr, &std::io::stderr()))
        .map_err(WithholdError)
}

/// This process's standard handles couldn't be kept from its children.
#[cfg(windows)]
#[derive(Debug, thiserror::Error)]
#[error("cannot keep tj's standard handles from the programs it starts")]
pub struct WithholdError(#[source] filedescriptor::Error);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::Wrapper;

    #[test]
    fn this_process_is_running_and_a_shifted_start_time_is_not() {
        let me = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        assert!(me.is_running(&Table).unwrap());
        let reused = Wrapper::new(me.pid(), me.started_at() - chrono::TimeDelta::minutes(5));
        assert!(!reused.is_running(&Table).unwrap());
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(StartTime(0).time().is_err());
        assert!(StartTime(1_800_000_000).time().is_ok());
    }
}
