use thiserror::Error;

use super::Start;

/// The process table could not be read, so liveness is unknown; it never means "stopped".
#[derive(Debug, Error)]
#[error("cannot read the process table")]
pub struct ProcessTableError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Reads the operating system's process table.
pub trait Processes {
    /// When the process with this PID started, or `None` when no such process runs.
    fn start(&self, pid: u32) -> Result<Option<Start>, ProcessTableError>;
}
