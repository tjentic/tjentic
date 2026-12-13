/// Children a session starts, each in a process group or job of its own.
pub mod child;
/// Ending a session's process groups, and those of a session process that died.
pub mod ending;
/// The terminal's foreground, handed to the interactive client and taken back.
#[cfg(unix)]
pub mod foreground;
/// The signals that ask a session process to end.
pub mod signals;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use easy_ext::ext;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

use crate::domain::session::ports::{ProcessTableError, Processes};

/// Seconds since the Unix epoch at which sysinfo saw a process start; zero means it could not
/// inspect the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StartTime(u64);

impl StartTime {
    /// The time, or `None` when it is zero or out of range.
    fn time(self) -> Option<DateTime<Utc>> {
        if self.0 == 0 {
            return None;
        }
        i64::try_from(self.0)
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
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

    /// When it started, or `None` when the table couldn't inspect it.
    fn started_at(&self) -> Option<DateTime<Utc>> {
        StartTime(self.start_time()).time()
    }

    /// Whether it is a TJ runtime, `tj runtime`, which every session of a state folder shares: a
    /// client's `tj` command may have started it, but ending that session never ends it. Its
    /// command line must have been read.
    #[cfg(unix)]
    fn is_runtime(&self) -> bool {
        matches!(self.cmd(), [_, command] if command == "runtime")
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
        // A listed process whose start time can't be read has gone or isn't TJ's. On Windows
        // sysinfo opens a process only after listing it, so one that ends in between, as a
        // killed job's do, reads as zero (#518). TJ asks only about processes it recorded with a
        // start time, and this account can always open its own, so a live one that can't be
        // read is another account's or the system's.
        Ok(system
            .process(pid)
            .filter(|process| !process.has_exited())
            .and_then(ProcessExt::started_at))
    }
}

impl Table {
    /// When the machine last booted, as the process table gives it, or `None` when it can't.
    pub fn booted_at(&self) -> Option<DateTime<Utc>> {
        System::boot_time()
            .ok()
            .and_then(|seconds| StartTime(seconds).time())
    }

    /// A running Codex process that names this session on its command line, such as a plain
    /// `codex resume <id>`. This process and its ancestors, such as the shell that ran `tj`, do
    /// not count.
    pub fn codex_holding(&self, id: Uuid) -> Result<Option<u32>, ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        let mut ours = HashSet::new();
        let mut next = Some(Pid::from_u32(std::process::id()));
        while let Some(pid) = next {
            if !ours.insert(pid) {
                break;
            }
            next = system.process(pid).and_then(sysinfo::Process::parent);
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
/// Each is replaced by a duplicate that isn't inheritable, and the original closed. A missing
/// handle, as a program without a console has, stays missing.
#[cfg(windows)]
pub fn withhold_standard_handles() -> Result<(), WithholdError> {
    use std::{collections::HashSet, os::windows::io::IntoRawHandle as _};

    use filedescriptor::{AsRawFileDescriptor as _, FileDescriptor, StdioDescriptor};

    // Every copy is made before any original closes, since a parent may pass one handle as two
    // streams, as for merged output.
    let copies = [
        (
            StdioDescriptor::Stdin,
            FileDescriptor::dup(&std::io::stdin()),
        ),
        (
            StdioDescriptor::Stdout,
            FileDescriptor::dup(&std::io::stdout()),
        ),
        (
            StdioDescriptor::Stderr,
            FileDescriptor::dup(&std::io::stderr()),
        ),
    ];
    let mut originals = Vec::new();
    let mut failure = None;
    for (stream, copy) in copies {
        // `redirect_stdio` installs a duplicate of the copy, which isn't inheritable either, and
        // returns the original.
        match copy.and_then(|copy| FileDescriptor::redirect_stdio(&copy, stream)) {
            Ok(original) => originals.push(original),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    let mut closed = HashSet::new();
    for original in originals {
        if !closed.insert(original.as_raw_file_descriptor()) {
            // Another stream's original was the same handle, and closes it.
            let _ = original.into_raw_handle();
        }
    }
    failure.map_or(Ok(()), |error| Err(WithholdError(error)))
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
    fn an_uninspectable_process_is_not_running() {
        assert_eq!(StartTime(0).time(), None);
        assert!(StartTime(1_800_000_000).time().is_some());
    }

    /// sysinfo never opens the idle process, PID 0, so it can't read its start time (#518).
    #[cfg(windows)]
    #[test]
    fn the_idle_process_which_the_table_cannot_inspect_is_not_running() {
        assert_eq!(Table.started_at(0).unwrap(), None);
    }
}
