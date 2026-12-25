use std::io;

use thiserror::Error;
use uuid::Uuid;

use super::codex::{self, Program, rollout::Rollout, server::Server};
use crate::{
    domain::{
        client::Client,
        session::{Handle, spent::Spent},
    },
    folders::{Folders, UnknownError},
    history::claude::{Profile, ReadError as HistoryError, spent::Transcripts},
};

/// What a conversation spent couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// A client's profile isn't known.
    #[error(transparent)]
    Folders(#[from] UnknownError),
    /// Claude's transcripts couldn't be read.
    #[error(transparent)]
    Claude(#[from] HistoryError),
    /// Codex's program couldn't be found.
    #[error(transparent)]
    Program(#[from] codex::FindError),
    /// Codex didn't say where it saved the thread.
    #[error("cannot ask Codex where its threads are")]
    Server(#[from] codex::server::Error),
    /// What Codex saved of the thread couldn't be read.
    #[error("cannot read what Codex saved of the conversation")]
    Rollout(#[source] io::Error),
}

/// Reads what conversations spent, from what their clients saved of them.
pub struct Reader<'a> {
    folders: &'a Folders,
    claude: Option<Transcripts>,
    codex: Option<Server>,
}

impl<'a> Reader<'a> {
    /// One of the clients' profiles in `folders`, which reads and starts nothing yet.
    pub fn new(folders: &'a Folders) -> Self {
        Self {
            folders,
            claude: None,
            codex: None,
        }
    }

    /// What `conversation`, which descends from each of `originals` as a copy, spent itself. `None`
    /// when its client has no record of it.
    pub fn spent(
        &mut self,
        conversation: Handle,
        originals: &[Handle],
    ) -> Result<Option<Spent>, ReadError> {
        let id = conversation.native_id();
        match conversation.client() {
            Client::Claude => {
                let transcripts = match &mut self.claude {
                    Some(transcripts) => transcripts,
                    none => {
                        let profile = Profile::new(self.folders.claude()?.to_path_buf());
                        none.insert(profile.every_transcript()?)
                    }
                };
                let originals: Vec<Uuid> = originals
                    .iter()
                    .map(|original| original.native_id())
                    .collect();
                Ok(transcripts.spent(id, &originals)?)
            }
            // A copy's rollout holds only its own replies.
            Client::Codex => {
                let server = match &mut self.codex {
                    Some(server) => server,
                    none => {
                        let program = Program::find()?;
                        none.insert(Server::start(program.command(), env!("CARGO_PKG_VERSION"))?)
                    }
                };
                let Some(mut rollout) = Rollout::of(server, id)? else {
                    return Ok(None);
                };
                let latest = rollout.latest().map_err(ReadError::Rollout)?;
                Ok(Some(latest.spent.clone()))
            }
        }
    }

    /// Close what it started.
    pub fn close(self) {
        if let Some(server) = self.codex {
            server.close();
        }
    }
}
