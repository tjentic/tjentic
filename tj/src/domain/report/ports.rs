use std::error::Error;

use thiserror::Error;

use super::{Failure, Report};
use crate::domain::id::Id;

/// A failure could not be recorded.
#[derive(Debug, Error)]
pub enum RecordError {
    /// The store could not write it.
    #[error("cannot record the report")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The reports could not be listed.
#[derive(Debug, Error)]
pub enum ListError {
    /// The store could not read them back, or holds one it cannot read.
    #[error("cannot read the reports")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The durable record of reports, numbered in the order they were recorded.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Reports {
    /// Record a failure and return its number.
    async fn record(&self, failure: &Failure) -> Result<Id<Report>, RecordError>;

    /// Every report, oldest first.
    async fn list(&self) -> Result<Vec<Report>, ListError>;
}
