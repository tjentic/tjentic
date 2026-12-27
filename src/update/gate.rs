//! The update check, which each command it gates runs before anything else.

use std::{
    error::Error as StdError,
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
    let mut messages = std::io::stderr().lock();
    let refuse = |error: &dyn StdError, advice: &str| {
        // A failed write is ignored, because nothing is left to report it to.
        let _ = writeln!(std::io::stderr(), "tj: {}\n{advice}", error.display_full());
        ControlFlow::Break(refused)
    };
    let program = match program::installed() {
        Ok(program) => program,
        Err(error) => return refuse(&error, audience.advice()),
    };
    let check = Check {
        program: &program,
        cache: folders.cache().ok(),
        state: folders.state().ok(),
        command,
        at: chrono::Utc::now(),
    };
    let next = check.require_current(&mut messages);
    drop(messages);
    match next {
        Ok(Next::Start) => ControlFlow::Continue(()),
        Ok(Next::Restart(program)) => match restart(&program) {
            Ok(code) => ControlFlow::Break(code),
            Err(error) => refuse(&error, audience.advice()),
        },
        Err(error) => {
            let advice = error.advice(audience);
            refuse(&error, &advice)
        }
    }
}

/// Run `program`, the new build, with this command's arguments in place of this process, or
/// on Windows as a child whose exit code this passes on.
fn restart(program: &Path) -> Result<ExitCode, RestartError> {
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
