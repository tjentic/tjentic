use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Boot, SystemBoot};

/// The process table could not be read, so liveness is unknown; it never means "stopped".
#[derive(Debug, Error)]
#[error("cannot read the process table")]
pub struct ProcessTableError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Reads the operating system's process table.
pub trait Processes {
    /// When the process with this PID started, or `None` when no such process runs.
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError>;

    /// The PID of the parent of the process with this PID, or `None` when no such process runs,
    /// it has none, or the table doesn't tell.
    fn parent(&self, _pid: u32) -> Result<Option<u32>, ProcessTableError> {
        Ok(None)
    }

    /// The boot the process with this PID started in, and when after it: `None` when no such
    /// process runs, or on a system that doesn't report them. Only Linux does.
    fn boot(&self, _pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        Ok(None)
    }

    /// The boot the system runs in now, or `None` on a system that doesn't report one. Only
    /// Linux does.
    fn this_boot(&self) -> Result<Option<SystemBoot>, ProcessTableError> {
        Ok(None)
    }
}
