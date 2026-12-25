//! What reads an account's limits.

use thiserror::Error;

use super::Limits;
use crate::domain::client::Client;

/// A client that couldn't say what its account has left.
#[derive(Debug, Error)]
#[error("{client} can't say which of its models are at a limit")]
pub struct Unread {
    /// The client.
    pub client: Client,
    /// Why, as the client's adapter says it.
    pub source: Box<dyn std::error::Error + Send + Sync>,
}

/// Reads which limits the account of each client is at now, without using a model.
pub trait Meter {
    /// The limits `client`'s account is at.
    ///
    /// # Errors
    ///
    /// [`Unread`] when the client is missing, not signed in or doesn't answer.
    fn limits(&self, client: Client) -> Result<Limits, Unread>;
}
