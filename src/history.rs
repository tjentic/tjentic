use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use thiserror::Error;
use uuid::Uuid;

use crate::{
    agents::codex::{FindError, Program},
    domain::{client::Client, session::Handle},
    folders::{Folders, UnknownError},
};

/// Claude Code transcripts and its live-session records.
pub mod claude;
/// Codex threads through the local app server.
pub mod codex;

/// A saved native conversation and where it ran.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conversation {
    handle: Handle,
    directory: PathBuf,
    title: String,
    name: Option<String>,
    updated_at: DateTime<Utc>,
}

impl Conversation {
    pub(crate) fn new(
        handle: Handle,
        directory: PathBuf,
        title: String,
        name: Option<String>,
        updated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            handle,
            directory,
            title,
            name,
            updated_at,
        }
    }

    /// The native conversation.
    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// The working directory the host recorded for the conversation.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The host's name for the conversation, or its first prompt.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The name it was given, by a person or by TJ as it opened, not one its host made up.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// When the conversation last changed.
    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

/// A client's saved conversations couldn't be read.
#[derive(Debug, Error)]
pub enum ProfileError {
    /// The client's profile isn't known.
    #[error(transparent)]
    Folder(UnknownError),
    /// Codex's program couldn't be found.
    #[error(transparent)]
    Program(FindError),
    /// Codex's app server failed.
    #[error(transparent)]
    Server(codex::ServerError),
    /// Claude's history couldn't be read.
    #[error(transparent)]
    Claude(claude::ReadError),
    /// No Codex is on PATH to ask for this session.
    #[error("Codex is required to find Codex session {0}")]
    NoCodex(Uuid),
}

/// Where each client keeps its saved conversations: its profile, as `main` resolved it, and the
/// `codex` on PATH, whose app server reads Codex's.
pub struct Profiles<'a> {
    folders: &'a Folders,
}

impl<'a> Profiles<'a> {
    /// The profiles `folders` names.
    pub fn new(folders: &'a Folders) -> Self {
        Self { folders }
    }

    /// Claude's profile.
    pub fn claude(&self) -> Result<claude::Profile, ProfileError> {
        let profile = self.folders.claude().map_err(ProfileError::Folder)?;
        Ok(claude::Profile::new(profile.to_path_buf()))
    }

    /// Codex's app server on the Codex profile `main` resolved, or `None` when no `codex` is on
    /// PATH.
    pub fn codex(&self) -> Result<Option<codex::AppServer>, ProfileError> {
        let profile = self.folders.codex().map_err(ProfileError::Folder)?;
        // Found as `tj codex` finds it, so Windows' npm install starts its program, not `codex.cmd`.
        let program = match Program::find() {
            Ok(program) => program,
            Err(FindError::Missing) => return Ok(None),
            Err(error) => return Err(ProfileError::Program(error)),
        };
        match codex::AppServer::start(
            &[program.path().as_os_str().to_owned()],
            profile,
            env!("CARGO_PKG_VERSION"),
        ) {
            Ok(server) => Ok(Some(server)),
            // The caller says what it does without Codex's history.
            Err(codex::ServerError::Start(error))
                if error.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(error) => Err(ProfileError::Server(error)),
        }
    }

    /// The saved conversation for an exact handle.
    pub fn find(&self, handle: Handle) -> Result<Option<Conversation>, ProfileError> {
        let id = handle.native_id();
        match handle.client() {
            Client::Claude => self.claude()?.find(id).map_err(ProfileError::Claude),
            Client::Codex => match self.codex()? {
                Some(mut server) => server.find(id).map_err(ProfileError::Server),
                None => Err(ProfileError::NoCodex(id)),
            },
        }
    }
}

/// Text to find in a conversation, compared without regard to case.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Query {
    text: String,
    folded: String,
}

/// A search phrase must have visible text.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a search phrase must have visible text")]
pub struct QueryError;

impl Query {
    /// Accept a phrase with visible text, ignoring surrounding whitespace.
    pub fn parse(text: &str) -> Result<Self, QueryError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(QueryError);
        }
        Ok(Self {
            text: text.to_owned(),
            folded: text.to_lowercase(),
        })
    }

    /// Borrow the phrase as typed, for the native host's own search.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn matches(&self, text: &str) -> bool {
        text.to_lowercase().contains(&self.folded)
    }
}
