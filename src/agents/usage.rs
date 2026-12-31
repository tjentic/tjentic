//! Whether work can run on each client's account, asked of the client itself.

use std::path::Path;

use super::{
    claude::{self, questions::consent::Consent},
    codex,
    trust::Trust,
};
use crate::{
    config,
    domain::{
        client::Client,
        usage::{
            Limits,
            ports::{Meter, OpenError, UnreadError},
        },
    },
    folders::Folders,
    project::selection::Checkout,
    worktree::Worktree,
};

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// The accounts Claude Code and Codex are signed in with, for work in one folder. Each client's
/// folders are read only once it is asked about, so a fault in one doesn't stop the other.
#[derive(Debug, Clone, Copy)]
pub struct Accounts<'a> {
    /// TJ's folders and the clients' profiles.
    pub folders: &'a Folders,
    /// The folder the work opens in.
    pub folder: &'a Path,
}

impl Accounts<'_> {
    /// What stops a Claude session from opening in the folder, which `trust` covers, if anything.
    fn claude_stop(&self, trust: Trust) -> Result<Option<OpenError>, Failure> {
        let settings = config::File::new(self.folders.config()?).claude()?;
        let selection = Worktree::discover_if_in_git(self.folder)?
            .map(|worktree| Checkout::new(worktree).selection())
            .transpose()?
            .unwrap_or_default();
        let record = self.folders.claude_answers()?;
        // Claude's question still stands after a failure, which `stop` then reports.
        let _ = Consent::new(self.folders.claude()?, record, trust).pass_on(self.folder);
        Ok(claude::questions::Session {
            profile: self.folders.claude()?,
            record,
            folder: self.folder,
            permission_mode: settings.permission_mode.as_deref(),
        }
        .stop(selection.personal().map(|(plugin, _)| plugin))?)
    }

    /// Check before examining any of the repository's own settings.
    fn stop(&self, client: Client) -> Result<Option<OpenError>, Failure> {
        let trust = Trust::new(self.folders.state()?, self.folders.home(), super::files());
        if !trust.covers(self.folder)? {
            return Ok(Some(OpenError::Untrusted {
                client,
                folder: self.folder.to_path_buf(),
            }));
        }
        match client {
            Client::Claude => self.claude_stop(trust),
            Client::Codex => Ok(None),
        }
    }

    fn claude_limits(&self) -> Result<Limits, Failure> {
        Ok(claude::usage::limits(self.folders.claude()?)?)
    }
}

impl Meter for Accounts<'_> {
    fn limits(&self, client: Client) -> Result<Limits, UnreadError> {
        match client {
            Client::Claude => self.claude_limits(),
            Client::Codex => codex::usage::limits().map_err(Into::into),
        }
        .map_err(|source| UnreadError { client, source })
    }

    fn check_opens(&self, client: Client) -> Result<(), OpenError> {
        self.stop(client)
            .map_err(|source| OpenError::Unknown { client, source })?
            .map_or(Ok(()), Err)
    }
}
