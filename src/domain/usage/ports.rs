//! What says whether work can run on a client's account.

use std::path::PathBuf;

use thiserror::Error;

use super::Limits;
use crate::domain::client::Client;

/// Why TJ can't choose a client by itself.
#[derive(Debug, Error)]
pub enum Unusable {
    /// It couldn't say what its account has left.
    #[error("{client} can't say which of its models are at a limit")]
    Unread {
        /// The client.
        client: Client,
        /// Why, as the client's adapter says it.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// It would ask the user about the folder first.
    #[error("{client} would first ask whether you trust {}: open it there once", .folder.display())]
    Untrusted {
        /// The client.
        client: Client,
        /// The folder.
        folder: PathBuf,
    },
    /// Whether it would ask couldn't be told.
    #[error("can't tell whether {client} trusts the folder")]
    Trust {
        /// The client.
        client: Client,
        /// Why, as the client's adapter says it.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl Unusable {
    /// The client.
    pub fn client(&self) -> Client {
        match self {
            Self::Unread { client, .. }
            | Self::Untrusted { client, .. }
            | Self::Trust { client, .. } => *client,
        }
    }
}

/// Says whether the work can run on each client's account, without using a model.
pub trait Meter {
    /// The limits `client`'s account is at, and the models it doesn't offer.
    ///
    /// # Errors
    ///
    /// [`Unusable`] when the client is missing, not signed in or doesn't answer.
    fn limits(&self, client: Client) -> Result<Limits, Unusable>;

    /// Check that `client` opens the work's folder without asking anything, since nobody may be
    /// there to answer in a tab TJ chose the client for.
    ///
    /// # Errors
    ///
    /// [`Unusable`] when it would ask, or TJ can't tell.
    fn check_opens(&self, client: Client) -> Result<(), Unusable>;
}
