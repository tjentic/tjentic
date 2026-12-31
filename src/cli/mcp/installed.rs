//! Has the installed `tj` answer a tool call, so that a session open since before an update runs
//! its tools on the build TJ was updated to, with the gates and the store that build knows.

use std::{
    io::{self, Write as _},
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
};

use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde::Deserialize as _;
use thiserror::Error;
use tj::domain::client::Client;

/// The program at the path `tj` is installed at, which an update replaces.
pub(super) struct Installed {
    pub(super) program: PathBuf,
    /// Whether an app runs the session, as [`super::Mcp`] has it.
    pub(super) app: bool,
    pub(super) client: Client,
}

/// The installed `tj` gave no answer to a call.
#[derive(Debug, Error)]
pub(super) enum CallError {
    #[error("cannot start {}, the installed tj", .program.display())]
    Start {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot tell the installed tj which tool to run")]
    Send(#[source] serde_json::Error),
    #[error("lost {}, the installed tj, while it ran the tool", .program.display())]
    Wait {
        program: PathBuf,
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
        program: PathBuf,
        status: ExitStatus,
        #[source]
        source: Option<serde_json::Error>,
    },
}

impl Installed {
    /// The result of `call`, which it reads as MCP's `tools/call` has it and answers the same way,
    /// since the two builds share no other format.
    pub(super) fn answer(self, call: &CallToolRequestParams) -> Result<CallToolResult, CallError> {
        let Self {
            program,
            app,
            client,
        } = self;
        let mut command = Command::new(&program);
        command.args(["mcp", "--call", "--host", client.as_str()]);
        if app {
            command.arg("--app");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|source| CallError::Start {
                program: program.clone(),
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
