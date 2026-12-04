use std::collections::HashSet;

use chrono::{DateTime, Utc};
use easy_ext::ext;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uuid::Uuid;

#[cfg(target_os = "linux")]
use crate::domain::session::Boot;
use crate::domain::session::SystemBoot;
use crate::domain::session::ports::{ProcessTableError, Processes};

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

    fn parent(&self, pid: u32) -> Result<Option<u32>, ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        let pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        Ok(system
            .process(pid)
            .filter(|process| !process.has_exited())
            .and_then(sysinfo::Process::parent)
            .map(Pid::as_u32))
    }

    #[cfg(target_os = "linux")]
    fn boot(&self, pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        linux::boot(pid)
    }

    #[cfg(target_os = "linux")]
    fn this_boot(&self) -> Result<Option<SystemBoot>, ProcessTableError> {
        linux::this_boot().map(Some)
    }

    /// The boot's start as sysinfo reads it, which names no boot.
    #[cfg(not(target_os = "linux"))]
    fn this_boot(&self) -> Result<Option<SystemBoot>, ProcessTableError> {
        let seconds = System::boot_time().map_err(|e| ProcessTableError(Box::new(e)))?;
        let began = i64::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .ok_or_else(|| {
                ProcessTableError(Box::new(std::io::Error::other(format!(
                    "boot time {seconds} is unknown or out of range"
                ))))
            })?;
        Ok(Some(SystemBoot::new(None, began)))
    }
}

/// Linux reports each process's start in clock ticks after boot, in `/proc`, read through
/// `procfs`.
#[cfg(target_os = "linux")]
mod linux {
    use chrono::DateTime;
    use procfs::{ProcError, process::Process, sys::kernel::random};
    use uuid::Uuid;

    use crate::domain::session::{Boot, SystemBoot, ports::ProcessTableError};

    fn failed(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ProcessTableError {
        ProcessTableError(error.into())
    }

    /// The boot the running process `pid` started in, or `None` when no such process runs or it
    /// has exited and waits only for its parent.
    pub(super) fn boot(pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        let Ok(pid) = i32::try_from(pid) else {
            return Ok(None);
        };
        let stat = match Process::new(pid).and_then(|process| process.stat()) {
            Ok(stat) => stat,
            Err(ProcError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        if matches!(stat.state, 'Z' | 'X') {
            return Ok(None);
        }
        Ok(Some(Boot::new(boot_id()?, stat.starttime)))
    }

    /// The kernel's ID for the boot it runs in now.
    fn boot_id() -> Result<Uuid, ProcessTableError> {
        let id = random::boot_id().map_err(failed)?;
        Uuid::parse_str(id.trim()).map_err(failed)
    }

    /// The boot the system runs in now, and when it began.
    pub(super) fn this_boot() -> Result<SystemBoot, ProcessTableError> {
        let began = procfs::boot_time_secs().map_err(failed)?;
        let began = i64::try_from(began)
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .ok_or_else(|| failed(format!("boot time {began} is out of range")))?;
        Ok(SystemBoot::new(Some(boot_id()?), began))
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

    #[test]
    fn this_boot_is_the_one_this_process_started_in_and_began_before_it() {
        let me = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        let boot = Table.this_boot().unwrap().unwrap();
        #[cfg(target_os = "linux")]
        assert_eq!(boot.id(), me.boot().map(Boot::id));
        #[cfg(not(target_os = "linux"))]
        assert_eq!(boot.id(), None, "only Linux names its boots");
        assert!(boot.began() <= me.started_at());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_that_has_exited_has_no_boot() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        // Unreaped, it waits only for this process as a zombie.
        while procfs::process::Process::new(i32::try_from(pid).unwrap())
            .and_then(|p| p.stat())
            .is_ok_and(|stat| stat.state != 'Z')
        {
            std::thread::yield_now();
        }
        assert_eq!(Table.boot(pid).unwrap(), None);
        child.wait().unwrap();
        assert_eq!(Table.boot(pid).unwrap(), None);
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(StartTime(0).time().is_err());
        assert!(StartTime(1_800_000_000).time().is_ok());
    }
}
