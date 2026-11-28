use chrono::{DateTime, Utc};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::domain::session::{ProcessTableError, Processes};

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
        let Some(process) = system.process(pid) else {
            return Ok(None);
        };
        // A zombie has exited; only its parent has not collected it yet.
        if matches!(
            process.status(),
            sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
        ) {
            return Ok(None);
        }
        started_at(process.start_time()).map(Some)
    }
}

/// The start time sysinfo reports, where zero means the process could not be inspected.
fn started_at(seconds: u64) -> Result<DateTime<Utc>, ProcessTableError> {
    let unknown = || {
        ProcessTableError(Box::new(std::io::Error::other(
            "unknown process start time",
        )))
    };
    if seconds == 0 {
        return Err(unknown());
    }
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .ok_or_else(unknown)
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
        let reused = Wrapper::new(me.pid(), me.started_at() - chrono::TimeDelta::minutes(5));
        assert!(!reused.is_running(&Table).unwrap());
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(started_at(0).is_err());
        assert!(started_at(1_800_000_000).is_ok());
    }
}
