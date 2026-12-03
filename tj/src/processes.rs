use std::collections::HashSet;

use chrono::{DateTime, Utc};
use easy_ext::ext;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

use crate::domain::session::{
    Boot,
    ports::{ProcessTableError, Processes},
};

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

    #[cfg(target_os = "linux")]
    fn boot(&self, pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        linux::boot(pid)
    }
}

/// Linux reports each process's start in clock ticks after boot, in `/proc`.
#[cfg(target_os = "linux")]
mod linux {
    use std::{fs, io};

    use uuid::Uuid;

    use crate::domain::session::{Boot, ports::ProcessTableError};

    fn failed(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ProcessTableError {
        ProcessTableError(error.into())
    }

    /// The boot the running process `pid` started in, or `None` when no such process runs.
    pub(super) fn boot(pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        let Some(ticks) = start_ticks(&stat)? else {
            return Ok(None);
        };
        let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(failed)?;
        let id = Uuid::parse_str(id.trim()).map_err(failed)?;
        Ok(Some(Boot::new(id, ticks)))
    }

    /// The start ticks in a `/proc/<pid>/stat` line, or `None` for a process that has exited and
    /// waits only for its parent. The command name, in parentheses, may hold spaces and
    /// parentheses itself, so fields are counted after its last `)`: the state is field 3 and the
    /// start time field 22.
    pub(super) fn start_ticks(stat: &str) -> Result<Option<u64>, ProcessTableError> {
        let malformed = || failed(format!("malformed process status: {stat}"));
        let (_, rest) = stat.rsplit_once(')').ok_or_else(malformed)?;
        let mut fields = rest.split_ascii_whitespace();
        let state = fields.next().ok_or_else(malformed)?;
        if matches!(state, "Z" | "X") {
            return Ok(None);
        }
        fields
            .nth(22 - 4)
            .and_then(|ticks| ticks.parse().ok())
            .map(Some)
            .ok_or_else(malformed)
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
        let reused = Wrapper::new(
            me.pid(),
            me.started_at() - chrono::TimeDelta::minutes(5),
            None,
        );
        assert!(!reused.is_running(&Table).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_reports_its_boot_and_keeps_it() {
        let me = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        let boot = me.boot().unwrap();
        assert_eq!(Table.boot(std::process::id()).unwrap(), Some(boot));
        // A start time an hour off, as after a clock step, doesn't matter once the boot matches.
        let stepped = Wrapper::new(
            me.pid(),
            me.started_at() + chrono::TimeDelta::hours(1),
            Some(boot),
        );
        assert!(stepped.is_running(&Table).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn start_ticks_are_counted_after_the_command_name() {
        let line = "42 (a) b (c)) S 1 42 42 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 123456 \
                    1000 10 18446744073709551615";
        assert_eq!(linux::start_ticks(line).unwrap(), Some(123_456));
        assert_eq!(
            linux::start_ticks(&line.replace(") S ", ") Z ")).unwrap(),
            None
        );
        assert!(linux::start_ticks("42 (truncated").is_err());
        assert!(linux::start_ticks("42 (a) S 1").is_err());
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(StartTime(0).time().is_err());
        assert!(StartTime(1_800_000_000).time().is_ok());
    }
}
