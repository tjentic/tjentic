//! Which of its models each client's account is at the limit of, asked of the client itself.

use super::{claude, codex};
use crate::domain::{
    client::Client,
    usage::{
        Limits,
        ports::{Meter, Unread},
    },
};

/// The accounts Claude Code and Codex are signed in with on this machine.
#[derive(Debug, Clone, Copy)]
pub struct Accounts;

impl Meter for Accounts {
    fn limits(&self, client: Client) -> Result<Limits, Unread> {
        match client {
            Client::Claude => claude::usage::limits().map_err(Into::into),
            Client::Codex => codex::usage::limits().map_err(Into::into),
        }
        .map_err(|source| Unread { client, source })
    }
}
