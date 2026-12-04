use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use crate::{
    domain::{
        owner::Host,
        session::{
            Handle,
            ports::{ConversationError, Conversations},
        },
    },
    processes::Table,
};

/// Claude Code transcripts and its live-session records.
pub mod claude;
/// Codex threads through the local app server.
pub mod codex;

/// The conversations Claude's profile and Codex's app server still hold. Codex's server is
/// started when a Codex session is first asked about.
pub struct Hosts {
    claude: claude::Profile,
    codex: Option<Vec<OsString>>,
    server: Server,
}

/// Codex's app server, which a failure ends for the rest of the run: asking a server that did not
/// answer again would wait for it once more with each Codex session.
enum Server {
    /// Not asked yet.
    Unused,
    /// Started, and answering.
    Running(codex::AppServer),
    /// It could not start, or did not answer, and why.
    Failed(String),
}

impl Hosts {
    /// Read Claude's profile, and ask Codex through `codex`, its command, when there is one.
    pub fn new(claude: claude::Profile, codex: Option<Vec<OsString>>) -> Self {
        Self {
            claude,
            codex,
            server: Server::Unused,
        }
    }

    /// The running app server, started on first use, or why there is none.
    fn server(&mut self) -> Result<&mut codex::AppServer, ConversationError> {
        if matches!(self.server, Server::Unused) {
            let command = self
                .codex
                .as_deref()
                .ok_or_else(|| ConversationError("Codex was not given a command to ask".into()))?;
            self.server = match codex::AppServer::start(command, env!("CARGO_PKG_VERSION")) {
                Ok(server) => Server::Running(server),
                Err(error) => Server::Failed(Self::said(&error)),
            };
        }
        match &mut self.server {
            Server::Running(server) => Ok(server),
            Server::Failed(why) => Err(ConversationError(
                format!("Codex didn't answer: {why}").into(),
            )),
            Server::Unused => Err(ConversationError("Codex's server is not running".into())),
        }
    }

    /// An error with the causes under it, as one line.
    fn said(error: &dyn std::error::Error) -> String {
        let mut said = error.to_string();
        let mut source = error.source();
        while let Some(cause) = source {
            said.push_str(": ");
            said.push_str(&cause.to_string());
            source = cause.source();
        }
        said
    }

    /// Whether Codex still has the rollout of the thread `id`. A server that fails to answer is
    /// not asked again.
    fn has_rollout(&mut self, id: uuid::Uuid) -> Result<bool, ConversationError> {
        let answered = self.server()?.has_rollout(id);
        answered.map_err(|error| {
            // A reply to this one request, as a rejection or one that is not as described, says
            // nothing of the next: only a server that cannot be reached is not asked again.
            if error.is_unresponsive() {
                self.server = Server::Failed(Self::said(&error));
            }
            ConversationError(Box::new(error))
        })
    }
}

impl Conversations for Hosts {
    fn is_resumable(&mut self, session: Handle) -> Result<bool, ConversationError> {
        let id = session.native_id();
        match session.host() {
            Host::Claude => self
                .claude
                .has_turns(id)
                .map_err(|e| ConversationError(Box::new(e))),
            Host::Codex => self.has_rollout(id),
        }
    }

    fn is_open_outside_tj(&mut self, session: Handle) -> Result<bool, ConversationError> {
        let id = session.native_id();
        let pid = match session.host() {
            Host::Claude => self
                .claude
                .running(id, &Table)
                .map_err(|e| ConversationError(Box::new(e)))?,
            // TJ's own launchers, this process and their ancestors are not outside TJ.
            Host::Codex => Table
                .codex_holding(id, std::process::id())
                .map_err(|e| ConversationError(Box::new(e)))?,
        };
        Ok(pid.is_some())
    }
}

/// A saved native conversation and where it ran.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conversation {
    handle: Handle,
    directory: PathBuf,
    title: String,
    updated_at: DateTime<Utc>,
}

impl Conversation {
    pub(crate) fn new(
        handle: Handle,
        directory: PathBuf,
        title: String,
        updated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            handle,
            directory,
            title,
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

    /// When the conversation last changed.
    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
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
