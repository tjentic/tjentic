//! The update check, which each command it gates runs before anything else.

use std::{
    io::Write,
    ops::ControlFlow,
    path::Path,
    process::{Command, ExitCode},
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result};
use tj::{
    awake::{self, Awake},
    github,
    update::{Audience, Check, Next},
};

use super::{Invocation, Service, runtime::Upgrade};

/// Make sure this build is current before `command` (`tj <command>`) starts, updating it first
/// when its branch moved, and then run the command again from the new build. Breaks with the
/// exit code to end with: `refused` when the check refuses, after saying why and what to do,
/// or the new build's own.
pub(super) fn require_current(
    invocation: &Invocation,
    command: &str,
    refused: ExitCode,
) -> ControlFlow<ExitCode> {
    // A client's session runs the command for an agent.
    let audience = if invocation.caller.client().is_some() {
        Audience::Agent
    } else {
        Audience::Person
    };
    let mut messages = std::io::stderr().lock();
    let refuse = |error: &anyhow::Error, advice: &str| {
        // A failed write is ignored, because nothing is left to report it to.
        let _ = writeln!(std::io::stderr(), "tj: {error:#}\n{advice}");
        ControlFlow::Break(refused)
    };
    let program = match Upgrade::installed() {
        Ok(program) => program,
        Err(error) => return refuse(&error, audience.advice()),
    };
    let check = Check {
        program: &program,
        cache: invocation.folders.cache().ok(),
        state: invocation.folders.state().ok(),
        command,
        at: chrono::Utc::now(),
    };
    // Building an update takes minutes.
    let system = awake::System {
        reason: "tj is updating",
    };
    let _awake = Awake::quietly(system, &AtomicBool::new(false));
    let next = check.require_current(&mut messages);
    drop(messages);
    match next {
        Ok(Next::Start) => ControlFlow::Continue(()),
        Ok(Next::Restart(program)) => {
            // On Unix the hold goes with this process, before the new build takes its own.
            if let Ok(state) = invocation.folders.state() {
                let service = Service {
                    state: state.to_path_buf(),
                    github: github::Client,
                };
                service.linger();
            }
            match restart(&program) {
                Ok(code) => ControlFlow::Break(code),
                Err(error) => refuse(&error, audience.advice()),
            }
        }
        Err(error) => {
            let advice = error.advice(audience);
            refuse(&anyhow::Error::new(error), &advice)
        }
    }
}

/// Run `program`, the new build, with this command's arguments in place of this process, or
/// on Windows as a child whose exit code this passes on.
fn restart(program: &Path) -> Result<ExitCode> {
    let mut command = Command::new(program);
    command.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        Err(error).with_context(|| format!("can't start the updated tj at {}", program.display()))
    }
    #[cfg(not(unix))]
    {
        let status = command
            .status()
            .with_context(|| format!("can't start the updated tj at {}", program.display()))?;
        Ok(status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from))
    }
}
