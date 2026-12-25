//! The saved conversations `tj recover` lists and opens again, in any terminal.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use display_full_error::DisplayFullErrorExt as _;
use serde::Serialize;
use thiserror::Error;

use crate::{
    agents::{self, Agents},
    domain::{
        agent::{Agent, NativeId},
        session::{Handle, Session, ports::ProcessTableError},
    },
    folders::{Folders, UnknownError},
    history::{Conversation, ProfileError, Query},
    processes::Table,
    sqlite::{OpenError, ReadError, Store},
    workspace::{DiscoverError, Workspace},
};

/// A saved conversation can't be opened again.
#[derive(Debug, Error)]
pub enum SavedError {
    /// The agents' saved conversations couldn't be read.
    #[error(transparent)]
    History(#[from] ProfileError),
    /// This build doesn't drive the agent.
    #[error(transparent)]
    Agent(#[from] agents::UnknownError),
    /// The agent asked for saved none with this ID.
    #[error("no saved {agent} session has the ID {id}")]
    NotOf {
        /// The agent.
        agent: Agent,
        /// The ID.
        id: NativeId,
    },
    /// No agent saved one with this ID.
    #[error("no saved session has the ID {0}")]
    Unknown(NativeId),
    /// The agent's program, which reads its saved conversations, isn't installed.
    #[error("{0} is required to find its saved sessions")]
    Missing(Agent),
    /// Its folder is gone.
    #[error("cannot open session {id}: the folder it was recorded in, {}, is gone", .folder.display())]
    Gone {
        /// The conversation.
        id: NativeId,
        /// The folder.
        folder: PathBuf,
    },
    /// Its agent has it open.
    #[error("cannot open session {id}: {product} process {pid} has it open")]
    Open {
        /// The conversation.
        id: NativeId,
        /// The agent's product name.
        product: String,
        /// Its process.
        pid: u32,
    },
}

/// The saved conversations couldn't be listed.
#[derive(Debug, Error)]
pub enum ListError {
    /// The folder's project couldn't be told.
    #[error(transparent)]
    Scope(#[from] DiscoverError),
    /// No agent's could be read.
    #[error(transparent)]
    History(#[from] ProfileError),
    /// TJ's state folder isn't known.
    #[error(transparent)]
    State(#[from] UnknownError),
    /// The store couldn't be opened.
    #[error(transparent)]
    Store(#[from] OpenError),
    /// What TJ recorded of them couldn't be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// Whether one was interrupted couldn't be told.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
}

/// A tracker item a saved conversation's session is linked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    /// The item.
    pub item: String,
    /// What the session is to it.
    pub role: String,
}

/// A saved conversation `tj recover` offers, with what TJ recorded about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The agent that saved it.
    pub provider: String,
    /// Its ID.
    pub id: String,
    /// The folder it ran in.
    pub cwd: PathBuf,
    /// The agent's name for it, or its first prompt.
    pub title: String,
    /// When it last changed, in seconds since the Unix epoch.
    pub updated_at: i64,
    /// Whether its folder is still there.
    pub directory_exists: bool,
    /// Its last TJ terminal stopped without recording its end, as after a shutdown.
    pub interrupted: bool,
    /// The tracker items its session is linked to.
    pub links: Vec<Link>,
}

impl Candidate {
    fn new(conversation: &Conversation, session: Option<&Session>, interrupted: bool) -> Self {
        let handle = conversation.handle();
        Self {
            provider: handle.agent().to_string(),
            id: handle.native_id().to_string(),
            cwd: conversation.directory().to_path_buf(),
            title: conversation.title().to_owned(),
            updated_at: conversation.updated_at().timestamp(),
            directory_exists: conversation.directory().is_dir(),
            interrupted,
            links: session.map_or_else(Vec::new, |s| {
                s.links()
                    .iter()
                    .map(|link| Link {
                        item: link.item().to_string(),
                        role: link.role().as_str().to_owned(),
                    })
                    .collect()
            }),
        }
    }
}

/// The saved conversation `id`, of `agent` when one is given, in the profiles `folders` names.
/// Refused when the folder is gone, or while a process of its agent has it open, where that can be
/// told.
pub fn saved(
    id: &NativeId,
    agent: Option<&Agent>,
    agents: &Agents,
    folders: &Folders,
) -> Result<Conversation, SavedError> {
    // One agent after the other, since looking in an agent's may start its program.
    for part in agents.iter() {
        if agent.is_some_and(|agent| agent != part.agent()) {
            continue;
        }
        // An ID of a form the agent doesn't give is none of its own.
        let Ok(id) = part.known().id(id.as_str()) else {
            continue;
        };
        let Some(mut history) = part.history(folders)? else {
            continue;
        };
        let Some(conversation) = history.find(&id)? else {
            continue;
        };
        let folder = conversation.directory();
        if !folder.is_dir() {
            return Err(SavedError::Gone {
                id: id.clone(),
                folder: folder.to_path_buf(),
            });
        }
        if let Some(pid) = history.holder(&id)? {
            return Err(SavedError::Open {
                id: id.clone(),
                product: part.product().to_owned(),
                pid,
            });
        }
        return Ok(conversation);
    }
    Err(match agent {
        Some(agent) => SavedError::NotOf {
            agent: agent.clone(),
            id: id.clone(),
        },
        None => SavedError::Unknown(id.clone()),
    })
}

/// The saved conversation an exact handle names, or `None` when its agent has none.
pub fn find(
    handle: &Handle,
    agents: &Agents,
    folders: &Folders,
) -> Result<Option<Conversation>, SavedError> {
    let mut history = agents
        .of(handle.agent())?
        .history(folders)?
        .ok_or_else(|| SavedError::Missing(handle.agent().clone()))?;
    Ok(history.find(handle.native_id())?)
}

/// At most `limit` of the saved conversations, newest first, or of those whose text holds
/// `search`: those of the project of the folder `scope`, or outside Git of that folder and every
/// folder under it, and without a `scope` every project's. Says so when an agent's can't be read, unless none can.
pub fn list(
    scope: Option<&Path>,
    search: Option<&str>,
    limit: usize,
    agents: &Agents,
    folders: &Folders,
) -> Result<Vec<Candidate>, ListError> {
    // A blank phrase searches for nothing in particular, so it lists every conversation.
    let query = search.and_then(|text| Query::parse(text).ok());
    let scope = scope.map(Workspace::discover).transpose()?;
    let within = |conversation: &Conversation| {
        scope
            .as_ref()
            .is_none_or(|scope| scope.contains(conversation.directory()))
    };
    let mut conversations: Vec<Conversation> = Vec::new();
    let mut read = false;
    let mut failed = None;
    for part in agents.iter() {
        let found = part.history(folders).and_then(|history| match history {
            Some(mut history) => history
                .conversations(query.as_ref(), limit, &within)
                .map(Some),
            None => Ok(None),
        });
        // The other agents' still help when one can't answer.
        match found {
            Ok(Some(found)) => {
                read = true;
                conversations.extend(found);
            }
            Ok(None) => eprintln!(
                "tj: {} isn't on PATH, so its conversations aren't listed.",
                part.product()
            ),
            Err(error) => {
                eprintln!(
                    "tj: {}'s conversations can't be read, so they aren't listed: {}",
                    part.product(),
                    error.display_full()
                );
                failed = Some(error);
            }
        }
    }
    if let Some(error) = failed.filter(|_| !read) {
        return Err(error.into());
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at()));
    conversations.truncate(limit);
    let mut store = Store::open(folders.state()?)?;
    let recorded: HashMap<Handle, Session> = store
        .sessions()?
        .into_iter()
        .map(|session| (session.id().clone(), session))
        .collect();
    let mut candidates = Vec::new();
    for conversation in &conversations {
        let session = recorded.get(conversation.handle());
        let launch = match session.and_then(Session::launch) {
            Some(id) => store.launch(id)?,
            None => None,
        };
        let interrupted = match (session, &launch) {
            (Some(session), Some(launch)) => session.is_interrupted(launch, &Table)?,
            _ => false,
        };
        candidates.push(Candidate::new(conversation, session, interrupted));
    }
    Ok(candidates)
}
