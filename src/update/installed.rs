//! Has the installed `tj` answer a tool call, so that a session open since before an update runs
//! its tools on the build TJ was updated to, with the gates and the store that build knows.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde::Deserialize as _;
use thiserror::Error;

use super::program::{self, UnknownError};
use crate::domain::client::Client;

/// The program at the path `tj` is installed at, which an update replaces, as one session's tools
/// run it.
#[derive(Debug, Clone, Copy)]
pub struct Installed<'a> {
    /// The folder the session's tool server started in.
    pub folder: &'a Path,
    /// The session's client.
    pub client: Client,
    /// Whether an app runs the session.
    pub app: bool,
}

/// The installed `tj` gave no answer to a call.
#[derive(Debug, Error)]
pub enum CallError {
    /// Its path isn't known.
    #[error(transparent)]
    Unknown(#[from] UnknownError),
    /// It can't be run.
    #[error("cannot start {}, the installed tj, in {}", .program.display(), .folder.display())]
    Start {
        /// The program.
        program: PathBuf,
        /// Where it was to run.
        folder: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The call can't be written as JSON.
    #[error("cannot tell the installed tj which tool to run")]
    Send(#[source] serde_json::Error),
    /// How it ended can't be told.
    #[error("lost {}, the installed tj, while it ran the tool", .program.display())]
    Wait {
        /// The program.
        program: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// It ended first, as one too old to know `--call` does.
    #[error(
        "{}, the installed tj, ended without an answer ({status}). It may have done part of the \
         work, so check before trying again. If it is older than this session, reopen the \
         session with tj recover",
        .program.display()
    )]
    Unanswered {
        /// The program.
        program: PathBuf,
        /// How it ended.
        status: ExitStatus,
        /// What was wrong with what it printed, if it printed anything.
        #[source]
        source: Option<serde_json::Error>,
    },
}

impl Installed<'_> {
    /// The result of `call`, which it reads as MCP's `tools/call` has it and answers the same way,
    /// since the two builds share no other format.
    pub fn answer(self, call: &CallToolRequestParams) -> Result<CallToolResult, CallError> {
        let program = program::installed()?;
        let mut command = Command::new(&program);
        command
            .args(["mcp", "--call", "--host", self.client.as_str()])
            .current_dir(self.folder);
        if self.app {
            command.arg("--app");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|source| CallError::Start {
                program: program.clone(),
                folder: self.folder.to_path_buf(),
                source,
            })?;
        let request = serde_json::to_vec(call).map_err(CallError::Send)?;
        if let Some(mut input) = child.stdin.take() {
            // One that ended before it read this is told of below, by how it ended.
            let _ = input.write_all(&request);
        }
        // Only the answer is read, not to the end of the output, which a program the tool started
        // may hold open.
        let answer = child.stdout.take().and_then(|output| {
            serde_json::Deserializer::from_reader(output)
                .into_iter()
                .next()
        });
        let status = child.wait().map_err(|source| CallError::Wait {
            program: program.clone(),
            source,
        })?;
        let unanswered = |source| CallError::Unanswered {
            program: program.clone(),
            status,
            source,
        };
        let answer: serde_json::Value = answer
            .ok_or_else(|| unanswered(None))?
            .map_err(|error| unanswered(Some(error)))?;
        CallToolResult::deserialize(answer).map_err(|error| unanswered(Some(error)))
    }
}
