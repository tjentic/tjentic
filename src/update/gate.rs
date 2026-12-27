//! The update check, which each command it gates runs before anything else.

use std::{
    io::{self, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use super::{Audience, Check, Next, program};
use crate::{domain::session::Caller, folders::Folders};

/// The new build couldn't be run.
#[derive(Debug, Error)]
#[error("can't start the updated tj at {}", .program.display())]
struct RestartError {
    program: PathBuf,
    source: io::Error,
}

/// Make sure this build is current before `command` (`tj <command>`), which `caller` runs with
/// `folders`, starts, updating it first when its branch moved, and then run the command again
/// from the new build. Breaks with the exit code to end with: `refused` when the check refuses,
/// after saying why and what to do, or the new build's own.
pub fn require_current(
    caller: &Caller,
    folders: &Folders,
    command: &str,
    refused: ExitCode,
) -> ControlFlow<ExitCode> {
    // A client's session runs the command for an agent.
    let audience = if caller.client().is_some() {
        Audience::Agent
    } else {
        Audience::Person
    };
    let next = check(folders, command, audience);
    let refuse = |why: &str| {
        // A failed write is ignored, because nothing is left to report it to.
        let _ = writeln!(std::io::stderr(), "tj: {why}");
        ControlFlow::Break(refused)
    };
    match next {
        Ok(Next::Start) => ControlFlow::Continue(()),
        Ok(Next::Restart(program)) => match restart(&program) {
            Ok(code) => ControlFlow::Break(code),
            Err(error) => refuse(&format!("{}\n{}", error.display_full(), audience.advice())),
        },
        Err(error) => refuse(&error),
    }
}

/// Check each invocation on an existing MCP connection. Replacing the server
/// here would discard the pending tool request and its conversation.
pub fn require_for_tool(folders: &Folders, command: &str) -> Result<(), String> {
    match check(folders, command, Audience::Agent)? {
        Next::Start => Ok(()),
        Next::Restart(program) => {
            refresh(&program).map_err(|error| error.display_full().to_string())?;
            Err(format!(
                "TJ was updated. Please restart the TJ tool server and retry {command}."
            ))
        }
    }
}

fn check(folders: &Folders, command: &str, audience: Audience) -> Result<Next, String> {
    let program = program::installed()
        .map_err(|error| format!("{}\n{}", error.display_full(), audience.advice()))?;
    Check {
        program: &program,
        cache: folders.cache().ok(),
        state: folders.state().ok(),
        command,
        at: chrono::Utc::now(),
    }
    .require_current(&mut std::io::stderr().lock())
    .map_err(|error| format!("{}\n{}", error.display_full(), error.advice(audience)))
}

/// Run `program`, the new build, with this command's arguments in place of this process, or
/// on Windows as a child whose exit code this passes on.
fn restart(program: &Path) -> Result<ExitCode, RestartError> {
    let failed = |source| RestartError {
        program: program.to_path_buf(),
        source,
    };
    refresh(program)?;
    let mut command = Command::new(program);
    command.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(failed(command.exec()))
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(failed)?;
        Ok(status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from))
    }
}

fn refresh(program: &Path) -> Result<(), RestartError> {
    let failed = |source| RestartError {
        program: program.to_path_buf(),
        source,
    };
    if program
        .with_file_name(format!("tj-agent{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        let refreshed = Command::new(program)
            .arg("agents")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .map_err(failed)?;
        if !refreshed.success() {
            return Err(failed(io::Error::other(
                "cannot refresh the programs for chats in apps",
            )));
        }
    }
    Ok(())
}
