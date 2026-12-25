//! Whether work can run on each client's account, asked of the client itself.

use std::path::PathBuf;

use super::{claude, codex};
use crate::{
    domain::{
        client::Client,
        usage::{
            Limits,
            ports::{Meter, Unusable},
        },
    },
    sqlite::Store,
};

/// The accounts Claude Code and Codex are signed in with, for work in one folder.
#[derive(Debug, Clone)]
pub struct Accounts {
    /// Claude's profile.
    pub claude: PathBuf,
    /// Codex's profile.
    pub codex: PathBuf,
    /// TJ's state folder, whose store holds the folders the user trusted Codex with.
    pub state: PathBuf,
    /// The folder the work opens in.
    pub folder: PathBuf,
}

impl Accounts {
    /// Whether the user already trusted Codex with the folder.
    fn codex_trusts(&self) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let mut store = Store::open(&self.state)?;
        Ok(codex::driver::Driver::trusts(
            &self.codex,
            &mut store,
            &self.folder,
        )?)
    }
}

impl Meter for Accounts {
    fn limits(&self, client: Client) -> Result<Limits, Unusable> {
        match client {
            Client::Claude => claude::usage::limits(&self.claude).map_err(Into::into),
            Client::Codex => codex::usage::limits().map_err(Into::into),
        }
        .map_err(|source| Unusable::Unread { client, source })
    }

    fn check_opens(&self, client: Client) -> Result<(), Unusable> {
        let trusts = match client {
            Client::Claude => claude::usage::trusts(&self.claude, &self.folder).map_err(Into::into),
            Client::Codex => self.codex_trusts(),
        }
        .map_err(|source| Unusable::Trust { client, source })?;
        if trusts {
            Ok(())
        } else {
            Err(Unusable::Untrusted {
                client,
                folder: self.folder.clone(),
            })
        }
    }
}
