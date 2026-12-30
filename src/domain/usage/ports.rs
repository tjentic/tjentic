//! What says whether work can run on a client's account.

use std::path::PathBuf;

use thiserror::Error;

use super::Limits;
use crate::domain::{client::Client, plugin::Identity};

/// A client couldn't say what its account has left.
#[derive(Debug, Error)]
#[error("{client} can't say which of its models are at a limit")]
pub struct UnreadError {
    /// The client.
    pub client: Client,
    /// Why, as the client's adapter says it.
    pub source: Box<dyn std::error::Error + Send + Sync>,
}

/// A client wouldn't open the work in a tab that nobody watches.
#[derive(Debug, Error)]
pub enum OpenError {
    /// It would ask the user about the folder first.
    #[error("{client} would first ask whether you trust {}: open it there once", .folder.display())]
    Untrusted {
        /// The client.
        client: Client,
        /// The folder.
        folder: PathBuf,
    },
    /// Claude would ask the user to accept its mode without permissions first.
    #[error(
        "claude would first ask you to accept its bypassPermissions mode: open tj claude once and accept it"
    )]
    Bypass,
    /// Claude would refuse to start without a plugin the clone's personal layer selects.
    #[error(
        "claude would refuse to start: {plugin}, which this clone's personal layer selects, isn't installed for this repository in the Claude profile {}: run `claude plugin install {plugin} --scope local` in the repository with CLAUDE_CONFIG_DIR naming that profile",
        .profile.display()
    )]
    NotInstalled {
        /// The plugin.
        plugin: Identity,
        /// The profile.
        profile: PathBuf,
    },
    /// Whether it would couldn't be told.
    #[error("can't tell whether {client} would open without asking you anything")]
    Unknown {
        /// The client.
        client: Client,
        /// Why, as the client's adapter says it.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl OpenError {
    /// The client.
    fn client(&self) -> Client {
        match self {
            Self::Untrusted { client, .. } | Self::Unknown { client, .. } => *client,
            Self::Bypass | Self::NotInstalled { .. } => Client::Claude,
        }
    }
}

/// Why TJ can't choose a client by itself.
#[derive(Debug, Error)]
pub enum Unusable {
    /// Its limits aren't known.
    #[error(transparent)]
    Unread(#[from] UnreadError),
    /// It wouldn't open.
    #[error(transparent)]
    Stopped(#[from] OpenError),
}

impl Unusable {
    /// The client.
    pub fn client(&self) -> Client {
        match self {
            Self::Unread(unread) => unread.client,
            Self::Stopped(stopped) => stopped.client(),
        }
    }
}

/// Says whether the work can run on each client's account, without using a model.
pub trait Meter {
    /// The limits `client`'s account is at, and the models it doesn't offer.
    ///
    /// # Errors
    ///
    /// [`UnreadError`] when the client is missing, not signed in or doesn't answer.
    fn limits(&self, client: Client) -> Result<Limits, UnreadError>;

    /// Check that `client` opens the work's folder without asking anything, since nobody may be
    /// there to answer in a tab TJ chose the client for.
    ///
    /// # Errors
    ///
    /// [`OpenError`] when it wouldn't, or TJ can't tell.
    fn check_opens(&self, client: Client) -> Result<(), OpenError>;
}
