use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use thiserror::Error;

use crate::{
    domain::{
        agent::NativeId,
        session::{Handle, Session},
    },
    folders::UnknownError,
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
    pub fn handle(&self) -> &Handle {
        &self.handle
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

/// An agent's saved conversations couldn't be read.
#[derive(Debug, Error)]
pub enum ProfileError {
    /// The agent's profile isn't known.
    #[error(transparent)]
    Folder(#[from] UnknownError),
    /// Its program or its files couldn't be read.
    #[error(transparent)]
    Read(Box<dyn std::error::Error + Send + Sync>),
}

impl ProfileError {
    fn read(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Read(Box::new(error))
    }
}

/// One agent's saved conversations.
pub trait History {
    /// The saved conversation with this exact ID, if the agent has it.
    fn find(&mut self, id: &NativeId) -> Result<Option<Conversation>, ProfileError>;

    /// Those whose title or messages hold `query`, or all of them, that `keep` accepts. An agent
    /// that lists the newest first may stop after `limit`.
    fn conversations(
        &mut self,
        query: Option<&Query>,
        limit: usize,
        keep: &dyn Fn(&Conversation) -> bool,
    ) -> Result<Vec<Conversation>, ProfileError>;

    /// A running process of the agent that has the conversation `id` open, other than this one
    /// and those it was started under.
    fn holder(&self, id: &NativeId) -> Result<Option<u32>, ProfileError>;
}

/// What an agent writes of its conversations as it runs.
pub trait Record: Send + Sync {
    /// When the conversation `id` last changed, or `None` for one that isn't saved.
    fn changed_at(&self, id: &NativeId) -> Result<Option<DateTime<Utc>>, ProfileError>;

    /// What the agent's process `pid`, started at or after `since`, does now. `None` when the
    /// record doesn't say.
    fn activity(&self, pid: u32, since: DateTime<Utc>) -> Option<Activity>;

    /// Whether an error ended the last turn of the conversation `id`, and nothing was said since.
    fn turn_failed(&self, id: &NativeId) -> Result<bool, ProfileError>;
}

/// What a running agent does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Activity {
    /// The conversation it has open now, which a command such as `/clear` changes.
    pub conversation: NativeId,
    /// Whether it runs a turn or a subagent.
    pub working: bool,
}

/// What an agent has open at one moment, read once for all the sessions a command shows.
pub trait Screens {
    /// Whether the agent has `session`, which no `tj` is known to run, open: `None` when it
    /// doesn't.
    fn shows(&self, session: &Session) -> Option<Shown>;
}

/// What tells that an agent may have a session open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// The agent has it open.
    Open,
    /// It can't be told.
    Unknown,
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
