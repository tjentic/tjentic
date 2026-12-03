use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::{fs, io};

use chrono::{DateTime, Utc};
use easy_ext::ext;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

#[cfg(target_os = "linux")]
use crate::domain::session::Boot;
use crate::domain::session::{
    Start,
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

/// The kernel's text for a process's start, which Linux keeps in `/proc`.
#[cfg(target_os = "linux")]
#[ext(StatExt)]
impl str {
    /// The start time in clock ticks since boot, the 22nd field of `/proc/<pid>/stat`. The
    /// fields are counted from the last `)`, because the command name before it may hold spaces
    /// and parentheses.
    fn start_ticks(&self) -> Option<i64> {
        let (_, fields) = self.rsplit_once(')')?;
        // The text after the name starts with the 3rd field, the state.
        fields.split_whitespace().nth(19)?.parse().ok()
    }
}

impl Processes for Table {
    fn start(&self, pid: u32) -> Result<Option<Start>, ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        let pid_key = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid_key]),
            true,
            ProcessRefreshKind::nothing(),
        );
        match system.process(pid_key) {
            Some(process) if !process.has_exited() => Self::with_boot(pid, process.started_at()?),
            _ => Ok(None),
        }
    }
}

impl Table {
    /// `started_at` with the boot's ID and the process's start ticks, which Linux reads from
    /// `/proc`. A process that exited since the table was read is `None`.
    #[cfg(target_os = "linux")]
    fn with_boot(pid: u32, started_at: DateTime<Utc>) -> Result<Option<Start>, ProcessTableError> {
        let unreadable = |e: io::Error| ProcessTableError(Box::new(e));
        let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(unreadable(e)),
        };
        let ticks = stat
            .start_ticks()
            .ok_or_else(|| unreadable(io::Error::other("unreadable process start ticks")))?;
        let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(unreadable)?;
        let id = Uuid::parse_str(id.trim()).map_err(|e| ProcessTableError(Box::new(e)))?;
        Ok(Some(Start::new(started_at, Some(Boot::new(id, ticks)))))
    }

    /// `started_at` alone: other systems report an absolute creation time.
    #[cfg(not(target_os = "linux"))]
    fn with_boot(_: u32, started_at: DateTime<Utc>) -> Result<Option<Start>, ProcessTableError> {
        Ok(Some(Start::new(started_at, None)))
    }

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
    fn this_process_is_running_and_another_start_is_not() {
        let me = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        assert!(me.is_running(&Table).unwrap());
        let shifted = Start::new(
            me.started_at() - chrono::TimeDelta::minutes(5),
            me.boot().map(|boot| Boot::new(boot.id(), boot.ticks() + 1)),
        );
        let reused = Wrapper::new(me.pid(), shifted);
        assert!(!reused.is_running(&Table).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_reads_the_boot_and_start_ticks_of_a_running_process() {
        let first = Table.start(std::process::id()).unwrap().unwrap();
        let second = Table.start(std::process::id()).unwrap().unwrap();
        let boot = first.boot().expect("Linux reports the boot");
        assert_eq!(Some(boot), second.boot());
        assert!(boot.ticks() > 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn start_ticks_are_the_22nd_field_after_a_name_holding_spaces_and_parentheses() {
        let stat = "42 (a b) c)) S 1 42 42 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 2 18446744073709551615";
        assert_eq!(stat.start_ticks(), Some(987_654));
        assert_eq!("42 (short) S 1".start_ticks(), None);
        assert_eq!("no name".start_ticks(), None);
    }

    #[test]
    fn a_process_that_does_not_exist_has_no_start() {
        assert!(Table.start(u32::MAX - 1).unwrap().is_none());
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(StartTime(0).time().is_err());
        assert!(StartTime(1_800_000_000).time().is_ok());
    }
}
