//! Has the installed `tj` answer a tool call, so that a session open since before an update runs
//! its tools on the build TJ was updated to, with the gates and the store that build knows.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
};

use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde::Deserialize as _;
use thiserror::Error;

use super::program::{self, UnknownError};
use crate::{agents::mcp::Host, domain::client::Client};

/// The program at the path `tj` is installed at, which an update replaces, as one session's tools
/// run it.
#[derive(Debug, Clone, Copy)]
pub struct Installed<'a> {
    /// The folder the session's tool server started in.
    pub folder: &'a Path,
    /// The session's client.
    pub client: Client,
    /// What shows the session.
    pub host: Host,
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

/// An installed `tj` that was asked to answer a call.
#[derive(Debug)]
pub struct Answering {
    program: PathBuf,
    child: Child,
}

impl Installed<'_> {
    /// Have it answer `call`, which it reads as MCP's `tools/call` has it and answers the same
    /// way, since the two builds share no other format. It also gives the program's input: once
    /// that closes, the program knows that nobody listens for its answer.
    pub fn ask(self, call: &CallToolRequestParams) -> Result<(Answering, ChildStdin), CallError> {
        let mut request = serde_json::to_vec(call).map_err(CallError::Send)?;
        request.push(b'\n');
        let program = program::installed()?;
        let mut child = Command::new(&program)
            .args(self.host.arguments(Some(self.client)))
            .arg("--call")
            .current_dir(self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|source| CallError::Start {
                program: program.clone(),
                folder: self.folder.to_path_buf(),
                source,
            })?;
        let mut input = child.stdin.take().expect("its input is piped");
        // One that ended before it read this is told of by how it ended.
        let _ = input.write_all(&request);
        Ok((Answering { program, child }, input))
    }
}

impl Answering {
    /// Its answer, once it has ended.
    pub fn answer(mut self) -> Result<CallToolResult, CallError> {
        // Only the answer is read, not to the end of the output, which a program the tool started
        // may hold open.
        let answer = self.child.stdout.take().and_then(|output| {
            serde_json::Deserializer::from_reader(output)
                .into_iter()
                .next()
        });
        let status = self.child.wait().map_err(|source| CallError::Wait {
            program: self.program.clone(),
            source,
        })?;
        let unanswered = |source| CallError::Unanswered {
            program: self.program.clone(),
            status,
            source,
        };
        let answer: serde_json::Value = answer
            .ok_or_else(|| unanswered(None))?
            .map_err(|error| unanswered(Some(error)))?;
        CallToolResult::deserialize(answer).map_err(|error| unanswered(Some(error)))
    }
}
