//! The update check, which each command it gates runs before anything else.

use std::{
    io::{self, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use super::{Audience, Check, Install, Next, program};
use crate::{agents::relay, domain::session::Caller, folders::Folders, gates};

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

/// Why a command that starts no session updates TJ first.
const UNUSABLE_GATES: &str = "this tj can't use the [gates] this repository sets";

/// [`require_current`] for a command that starts no session but asks the gates of the repository
/// `directory` is in, and only where this build doesn't know them all.
pub fn require_known(
    caller: &Caller,
    folders: &Folders,
    directory: &Path,
    command: &str,
    refused: ExitCode,
) -> ControlFlow<ExitCode> {
    if gates::Settings::known(directory) {
        return ControlFlow::Continue(());
    }
    let _ = writeln!(
        std::io::stderr(),
        "tj: {UNUSABLE_GATES}, so it looks for a newer one"
    );
    require_current(caller, folders, command, refused)
}

/// [`require_current`] for the tool `tool`, which can't run again by itself: its caller sends the
/// call to the new build that [`Next::Restart`] names.
pub fn require_for_tool(folders: &Folders, tool: &str) -> Result<Next, String> {
    check(folders, tool, Audience::Agent)
}

/// [`require_known`] for the tool `tool`, as [`require_for_tool`] has it.
pub fn require_known_for_tool(
    folders: &Folders,
    directory: &Path,
    tool: &str,
) -> Result<Next, String> {
    if gates::Settings::known(directory) {
        return Ok(Next::Start);
    }
    require_for_tool(folders, tool)
        .map_err(|error| format!("{UNUSABLE_GATES}, and it can't get a newer one: {error}"))
}

fn check(folders: &Folders, command: &str, audience: Audience) -> Result<Next, String> {
    let program = program::installed()
        .map_err(|error| format!("{}\n{}", error.display_full(), audience.advice()))?;
    let next = Check {
        program: &program,
        cache: folders.cache().ok(),
        state: folders.state().ok(),
        command,
        at: chrono::Utc::now(),
    }
    .require_current(&mut std::io::stderr().lock())
    .map_err(|error| format!("{}\n{}", error.display_full(), error.advice(audience)))?;
    // An update that stopped early leaves the programs apps start on the old build. A terminal
    // session doesn't need them, so it starts all the same.
    if matches!(next, Next::Start)
        && Install::find(&program).is_some()
        && let Err(error) = relay::refresh(&program)
    {
        let _ = writeln!(
            std::io::stderr(),
            "tj: chats in apps can't use this build yet: {}",
            error.display_full()
        );
    }
    Ok(next)
}

/// Run `program`, the new build, with this command's arguments in place of this process, or
/// on Windows as a child whose exit code this passes on.
fn restart(program: &Path) -> Result<ExitCode, RestartError> {
    let failed = |source| RestartError {
        program: program.to_path_buf(),
        source,
    };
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
