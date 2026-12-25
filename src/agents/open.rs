//! Which open session a command is about: the one that runs it, or one a person names.

use std::io;

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::codex::{self, Program, binding, rollout::Rollout, server::Server};
use crate::{
    domain::{
        client::Client,
        lane::Setting,
        session::{
            Handle, Launch,
            restart::{
                Reason, Restart,
                ports::{Restarts as _, SaveError},
            },
        },
    },
    folders::{Folders, UnknownError},
    history::claude::{Profile, ReadError as HistoryError},
    processes::{Ancestor, Table},
    sqlite::{ReadError, Store},
};

/// A session a client has open, as it is now.
#[derive(Debug, Clone)]
pub struct Session {
    conversation: Handle,
    launch: Option<Launch>,
}

/// Which open session it is couldn't be told.
#[derive(Debug, Error)]
pub enum FindError {
    /// A client's profile isn't known.
    #[error(transparent)]
    Folders(#[from] UnknownError),
    /// The launches couldn't be read.
    #[error(transparent)]
    Launches(#[from] ReadError),
    /// What Claude has open couldn't be read.
    #[error(transparent)]
    Claude(#[from] HistoryError),
    /// Codex's program couldn't be found.
    #[error(transparent)]
    Program(#[from] codex::FindError),
    /// Codex's app server couldn't be started.
    #[error("cannot start Codex to read its threads")]
    Server(#[from] codex::server::Error),
    /// Codex's threads couldn't be read.
    #[error("cannot read which Codex threads are open")]
    Threads(#[from] binding::SearchError),
    /// What Codex saved of the thread couldn't be read.
    #[error("cannot read what Codex saved of the conversation")]
    Rollout(#[source] io::Error),
}

/// No `tj` of this version runs the session's tab, so nothing can be done there.
#[derive(Debug, Error)]
pub enum TabError {
    /// TJ didn't start its client.
    #[error(
        "TJ didn't open this session's tab, so it can't restart it or start a subagent for it: \
         close it, then run tj recover {0}"
    )]
    Unlaunched(Uuid),
    /// Its `tj` is from before restarts and subagents, or can't use the store any more.
    #[error(
        "this session's tab runs the tj from before the last update, which can't restart it or \
         start a subagent for it: close it, then run tj recover {0}"
    )]
    Outdated(Uuid),
    /// The launches couldn't be read.
    #[error(transparent)]
    Launches(#[from] ReadError),
}

/// The session can't be restarted.
#[derive(Debug, Error)]
pub enum RestartError {
    /// It is a subagent, which does one task to its end.
    #[error("a subagent can't be restarted")]
    Subagent,
    /// No `tj` of this version runs its tab.
    #[error(transparent)]
    Tab(#[from] TabError),
    /// The restart couldn't be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

impl Session {
    /// The session that calls. Its client named the conversation `named` when it started this
    /// process, which `/clear` leaves behind in a tool server it started before.
    pub fn calling(named: Handle, folders: &Folders, store: &mut Store) -> Result<Self, FindError> {
        let above = Ancestor::all();
        let conversation = match named.client() {
            Client::Claude => {
                let pids: Vec<u32> = above.iter().map(|process| process.pid).collect();
                Profile::new(folders.claude()?.to_path_buf())
                    .conversation_of(&pids, &Table)
                    .map_or(named, |id| Handle::new(Client::Claude, id))
            }
            Client::Codex => named,
        };
        let launch = Self::launches(store)?.under(&above);
        Ok(Self {
            conversation,
            launch,
        })
    }

    /// The session whose client has the conversation `id` open, if one does. Of Codex's, only
    /// those TJ started can be told.
    pub fn named(
        id: Uuid,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<Option<Self>, FindError> {
        let launches = Self::launches(store)?;
        let claude = Profile::new(folders.claude()?.to_path_buf());
        if let Some(process) = claude.running(id, &Table)? {
            return Ok(Some(Self {
                conversation: Handle::new(Client::Claude, id),
                launch: launches.under(&Ancestor::of(process)),
            }));
        }
        let conversation = Handle::new(Client::Codex, id);
        Ok(launches.showing(conversation)?.map(|launch| Self {
            conversation,
            launch: Some(launch),
        }))
    }

    fn launches(store: &mut Store) -> Result<Launches, ReadError> {
        let mut launches = store.open_launches()?;
        launches.retain(|launch| launch.wrapper().is_running(&Table).unwrap_or(false));
        Ok(Launches(launches))
    }

    /// The conversation its client has open.
    pub fn conversation(&self) -> Handle {
        self.conversation
    }

    /// The launch it runs under, unless it was opened without TJ.
    pub fn launch(&self) -> Option<&Launch> {
        self.launch.as_ref()
    }

    /// The model and effort its conversation last ran with, where its client's history says.
    pub fn running(&self, folders: &Folders) -> Result<Option<Setting>, FindError> {
        let id = self.conversation.native_id();
        match self.conversation.client() {
            Client::Claude => {
                let last = Profile::new(folders.claude()?.to_path_buf()).last(id)?;
                Ok(last.and_then(|last| last.setting))
            }
            Client::Codex => {
                let program = Program::find()?;
                let mut server = Server::start(program.command(), env!("CARGO_PKG_VERSION"))?;
                let rollout = Rollout::of(&mut server, id)?;
                server.close();
                let Some(mut rollout) = rollout else {
                    return Ok(None);
                };
                let latest = rollout.latest().map_err(FindError::Rollout)?;
                Ok(latest.setting.clone())
            }
        }
    }

    /// Have it restart between two turns, for `reason`, asked for at `now`: the restart it is
    /// due, which may be one asked for before.
    pub fn restart(
        &self,
        store: &mut Store,
        reason: Reason,
        now: DateTime<Utc>,
    ) -> Result<Restart, RestartError> {
        if self.is_subagent() {
            return Err(RestartError::Subagent);
        }
        let restart = Restart::new(self.tab(store)?.id(), self.conversation, reason);
        Ok(store.ask(&restart, now)?)
    }

    /// Its launch, whose `tj` can restart it in its tab and start subagents for it.
    pub fn tab(&self, store: &mut Store) -> Result<&Launch, TabError> {
        let id = self.conversation.native_id();
        let launch = self.launch.as_ref().ok_or(TabError::Unlaunched(id))?;
        let mut outdated = store.launches_before_update()?.into_iter();
        if outdated.any(|before| before.id() == launch.id()) {
            return Err(TabError::Outdated(id));
        }
        Ok(launch)
    }

    /// Whether another session's agent started it.
    pub fn is_subagent(&self) -> bool {
        let launch = self.launch.as_ref();
        launch.is_some_and(|launch| launch.placement().parent.is_some())
    }

    /// The ID of its launch.
    pub fn launch_id(&self) -> Option<TypedUuid<Launch>> {
        self.launch.as_ref().map(Launch::id)
    }
}

/// The launches whose `tj` runs.
struct Launches(Vec<Launch>);

impl Launches {
    /// The one that the nearest of the processes `above` belongs to.
    fn under(self, above: &[Ancestor]) -> Option<Launch> {
        above.iter().find_map(|process| {
            let mut launches = self.0.iter();
            launches
                .find(|launch| launch.wrapper().pid() == process.pid)
                .cloned()
        })
    }

    /// The one of Codex's that shows `conversation`: the last thread its label is on, which `/new`
    /// opens, or else the one it resumed.
    fn showing(self, conversation: Handle) -> Result<Option<Launch>, FindError> {
        let mut launches = self.0;
        launches.retain(|launch| launch.placement().client == Client::Codex);
        if launches.is_empty() {
            return Ok(None);
        }
        let mut server = Server::start(Program::find()?.command(), env!("CARGO_PKG_VERSION"))?;
        let mut showing = None;
        for launch in launches {
            let newest = binding::newest(
                &mut server,
                &launch.placement().cwd,
                launch.created_at().timestamp(),
                launch.id(),
            )?;
            if newest.map_or(launch.session() == Some(conversation), |id| {
                id == conversation.native_id()
            }) {
                showing = Some(launch);
                break;
            }
        }
        server.close();
        Ok(showing)
    }
}
