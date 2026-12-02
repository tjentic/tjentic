use std::error::Error;

use thiserror::Error;

use super::{Failure, Report};
use crate::domain::id::Id;

/// A failure could not be recorded.
#[derive(Debug, Error)]
pub enum RecordError {
    /// The store could not write it.
    #[error("the report store is unavailable")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The reports could not be listed.
#[derive(Debug, Error)]
pub enum ListError {
    /// The store could not read them back, or holds one it cannot read.
    #[error("the report store is unavailable")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The durable record of reports, numbered in the order they were recorded.
pub trait Reports {
    /// Record a failure and return its number.
    fn record(&mut self, failure: &Failure) -> Result<Id<Report>, RecordError>;

    /// Every report, oldest first.
    fn list(&mut self) -> Result<Vec<Report>, ListError>;
}
