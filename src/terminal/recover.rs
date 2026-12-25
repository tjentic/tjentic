//! The saved conversations `tj recover` lists and opens again, in any terminal.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use display_full_error::DisplayFullErrorExt as _;
use serde::Serialize;
use thiserror::Error;
use uuid::Uuid;

use crate::{
    domain::{
        client::Client,
        session::{Handle, Session, ports::ProcessTableError},
    },
    folders::{Folders, UnknownError},
    history::{Conversation, ProfileError, Profiles, Query},
    processes::Table,
    sqlite::{OpenError, ReadError, Store},
    workspace::{DiscoverError, Workspace},
};

/// A saved conversation can't be opened again.
#[derive(Debug, Error)]
pub enum SavedError {
    /// The clients' saved conversations couldn't be read.
    #[error(transparent)]
    History(#[from] ProfileError),
    /// The client asked for saved none with this ID.
    #[error("no saved {} session has the ID {id}", .client.product())]
    NotOf {
        /// The client.
        client: Client,
        /// The ID.
        id: Uuid,
    },
    /// No client saved one with this ID.
    #[error("no saved Claude or Codex session has the ID {0}")]
    Unknown(Uuid),
    /// Its folder is gone.
    #[error("cannot open session {id}: the folder it was recorded in, {}, is gone", .folder.display())]
    Gone {
        /// The conversation.
        id: Uuid,
        /// The folder.
        folder: PathBuf,
    },
    /// Claude Code has it open.
    #[error("cannot open session {id}: Claude Code process {pid} has it open")]
    InClaude {
        /// The conversation.
        id: Uuid,
        /// Claude's process.
        pid: u32,
    },
    /// Codex has it open.
    #[error("cannot open session {id}: Codex process {pid} has it open")]
    InCodex {
        /// The conversation.
        id: Uuid,
        /// Codex's process.
        pid: u32,
    },
    /// Whether Codex has it open couldn't be told.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
}

/// The saved conversations couldn't be listed.
#[derive(Debug, Error)]
pub enum ListError {
    /// The folder's project couldn't be told.
    #[error(transparent)]
    Scope(#[from] DiscoverError),
    /// Claude's couldn't be read.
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
    /// The client that saved it.
    pub provider: &'static str,
    /// Its ID.
    pub id: Uuid,
    /// The folder it ran in.
    pub cwd: PathBuf,
    /// The client's name for it, or its first prompt.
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
            provider: handle.client().as_str(),
            id: handle.native_id(),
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

/// The saved conversation `id`, of `client` when one is given, in the profiles `folders` names.
/// Refused when the folder is gone, or while a Claude Code process or a plain Codex terminal has
/// it open.
pub fn saved(
    id: Uuid,
    client: Option<Client>,
    folders: &Folders,
) -> Result<Conversation, SavedError> {
    let profiles = Profiles::new(folders);
    let claude = profiles.claude()?;
    let in_claude = || claude.find(id).map_err(ProfileError::Claude);
    let in_codex = || -> Result<_, ProfileError> {
        Ok(match profiles.codex()? {
            Some(mut server) => server.find(id).map_err(ProfileError::Server)?,
            None => None,
        })
    };
    let found = match client {
        Some(Client::Claude) => in_claude()?,
        Some(Client::Codex) => in_codex()?,
        None => match in_claude()? {
            Some(conversation) => Some(conversation),
            None => in_codex()?,
        },
    };
    let Some(conversation) = found else {
        return Err(match client {
            Some(client) => SavedError::NotOf { client, id },
            None => SavedError::Unknown(id),
        });
    };
    let handle = conversation.handle();
    let folder = conversation.directory();
    if !folder.is_dir() {
        return Err(SavedError::Gone {
            id,
            folder: folder.to_path_buf(),
        });
    }
    if handle.client() == Client::Claude
        && let Some(pid) = claude.running(id, &Table).map_err(ProfileError::Claude)?
    {
        return Err(SavedError::InClaude { id, pid });
    }
    // Codex records no process for a thread, so a plain `codex resume <id>` shows only in the
    // process table.
    if handle.client() == Client::Codex
        && let Some(pid) = Table.codex_holding(id)?
    {
        return Err(SavedError::InCodex { id, pid });
    }
    Ok(conversation)
}

/// At most `limit` of the saved conversations, newest first, or of those whose text holds
/// `search`: those of the project of the folder `scope`, or outside Git of that folder and every
/// folder under it, and without a `scope` every project's. Says so when Codex's can't be read.
pub fn list(
    scope: Option<&Path>,
    search: Option<&str>,
    limit: usize,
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
    let profiles = Profiles::new(folders);
    let mut conversations: Vec<Conversation> = profiles
        .claude()?
        .conversations(query.as_ref())
        .map_err(ProfileError::Claude)?
        .into_iter()
        .filter(|c| within(c))
        .collect();
    // Claude's results still help when Codex cannot answer.
    let codex = profiles.codex().and_then(|server| match server {
        Some(mut server) => server
            .conversations(query.as_ref(), limit, within)
            .map(Some)
            .map_err(ProfileError::Server),
        None => Ok(None),
    });
    match codex {
        Ok(Some(found)) => conversations.extend(found),
        Ok(None) => eprintln!("tj: `codex` isn't on PATH; listing Claude conversations only."),
        Err(error) => {
            eprintln!(
                "tj: Codex history is unavailable ({}); listing Claude only.",
                error.display_full()
            );
        }
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at()));
    conversations.truncate(limit);
    let mut store = Store::open(folders.state()?)?;
    let recorded: HashMap<Handle, Session> = store
        .sessions()?
        .into_iter()
        .map(|session| (session.id(), session))
        .collect();
    let mut candidates = Vec::new();
    for conversation in &conversations {
        let session = recorded.get(&conversation.handle());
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
