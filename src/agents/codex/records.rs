//! What Codex, asked through an app server, says of its threads.

use std::io;

use thiserror::Error;
use uuid::Uuid;

use super::{
    FindError, Program, binding,
    rollout::{Latest, Rollout},
    server::{self, Server},
};
use crate::{
    agents::{
        open::{Launches, Session},
        records::{self, Last},
    },
    domain::{
        client::Client,
        session::{Handle, Launch, spent::Spent},
    },
};

/// Those of the profile Codex uses, through one app server, started when first asked.
#[derive(Default)]
pub(in crate::agents) struct Records(Option<Server>);

/// Codex's threads couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// Codex's program couldn't be found.
    #[error(transparent)]
    Program(#[from] FindError),
    /// Codex's app server didn't answer.
    #[error("cannot ask Codex about its threads")]
    Server(#[from] server::Error),
    /// Which threads are open couldn't be told.
    #[error("cannot read which Codex threads are open")]
    Threads(#[from] binding::SearchError),
    /// What Codex saved of the thread couldn't be read.
    #[error("cannot read what Codex saved of the conversation")]
    Rollout(#[source] io::Error),
}

impl From<ReadError> for records::ReadError {
    fn from(error: ReadError) -> Self {
        Self::Client(Box::new(error))
    }
}

impl Records {
    fn server(&mut self) -> Result<&mut Server, ReadError> {
        Ok(match &mut self.0 {
            Some(server) => server,
            none => {
                let program = Program::find()?;
                none.insert(Server::start(program.command(), env!("CARGO_PKG_VERSION"))?)
            }
        })
    }

    /// What the rollout of `thread` says, or `None` where there is none.
    fn latest(&mut self, thread: Uuid) -> Result<Option<Latest>, ReadError> {
        let Some(mut rollout) = Rollout::of(self.server()?, thread)? else {
            return Ok(None);
        };
        Ok(Some(rollout.latest().map_err(ReadError::Rollout)?.clone()))
    }
}

impl records::Records for Records {
    fn last(&mut self, conversation: Uuid) -> Result<Last, records::ReadError> {
        let latest = self.latest(conversation)?.unwrap_or_default();
        Ok(Last {
            setting: latest.setting,
            permissions: latest.permissions.unwrap_or_default().to_string(),
        })
    }

    /// A copy's rollout holds only its own replies, so its originals don't matter.
    fn spent(
        &mut self,
        conversation: Uuid,
        _: &[Uuid],
    ) -> Result<Option<Spent>, records::ReadError> {
        Ok(self.latest(conversation)?.map(|latest| latest.spent))
    }

    /// Codex records no process.
    fn open_in(&mut self, _: &[u32]) -> Option<Uuid> {
        None
    }

    /// Only one TJ started can be told: the launch whose last thread it is, which `/new` opens, or
    /// else the one that resumed it.
    fn session(
        &mut self,
        conversation: Uuid,
        launches: &Launches,
    ) -> Result<Option<Session>, records::ReadError> {
        let thread = Handle::new(Client::Codex, conversation);
        for launch in launches.of(Client::Codex) {
            let newest = binding::newest(
                self.server()?,
                &launch.placement().cwd,
                launch.created_at().timestamp(),
                launch.id(),
            )
            .map_err(ReadError::from)?;
            if newest.map_or(launch.session() == Some(thread), |id| id == conversation) {
                return Ok(Some(Session::new(thread, Some(launch.clone()))));
            }
        }
        Ok(None)
    }

    fn opened_by(&mut self, launch: &Launch) -> Result<Option<Uuid>, records::ReadError> {
        let first = binding::first(
            self.server()?,
            &launch.placement().cwd,
            launch.created_at().timestamp(),
            launch.id(),
        );
        Ok(first.map_err(ReadError::from)?)
    }
}
