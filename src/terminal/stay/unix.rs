//! A client that closes ends every process under it, and one of those may be the `tj` that opens
//! the tab, which a tool server keeps running. So another `tj` starts the terminal and exits,
//! which leaves the terminal under no client.

use std::{
    ffi::{OsStr, OsString},
    io,
    process::{Command, ExitStatus, Stdio},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

use process_wrap::std::{CommandWrap, ProcessSession};
use thiserror::Error;

use crate::{
    terminal::{Tab, TabError, Terminal},
    update::program,
};

/// The hidden command of `tj` that runs [`start`].
pub const COMMAND: &str = "start-terminal";

/// How long a command that is itself the terminal has to say it can't start.
const SETTLE: Duration = Duration::from_secs(2);

/// How often such a command is asked whether it has exited.
const POLL: Duration = Duration::from_millis(50);

/// A command that was to be the terminal isn't.
#[derive(Debug, Error)]
pub enum StartError {
    /// It couldn't be run.
    #[error("cannot run {}", .program.display())]
    Run {
        /// Its program.
        program: OsString,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// It failed at once.
    #[error("{} gave {status}", .program.display())]
    Failed {
        /// Its program.
        program: OsString,
        /// How it exited.
        status: ExitStatus,
    },
}

/// `tj` in place of the terminal it starts.
struct Starter<'a> {
    terminal: &'a dyn Terminal,
    tj: OsString,
}

impl Terminal for Starter<'_> {
    fn name(&self) -> &'static str {
        self.terminal.name()
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        let (program, arguments) = self.terminal.command(tab);
        let started = [COMMAND.into(), "--".into(), program];
        (
            self.tj.clone(),
            started.into_iter().chain(arguments).collect(),
        )
    }
}

pub(super) fn open(
    terminal: &dyn Terminal,
    tab: Tab<'_>,
    environment: &[(OsString, OsString)],
    stop: &AtomicBool,
) -> Result<(), TabError> {
    let tj = program::installed()?.into();
    super::super::open(&Starter { terminal, tj }, tab, environment, stop)
}

/// Start the terminal `program` with `arguments`, and see that it doesn't fail at once. It runs in
/// a session of its own, and under no client once this process exits.
///
/// # Errors
///
/// [`StartError`] when it can't be run, or fails within 2 seconds.
pub fn start(program: &OsStr, arguments: &[OsString]) -> Result<(), StartError> {
    let run = |source| StartError::Run {
        program: program.to_owned(),
        source,
    };
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut wrapped = CommandWrap::from(command);
    wrapped.wrap(ProcessSession);
    let mut child = wrapped.spawn().map_err(run)?;
    let deadline = Instant::now() + SETTLE;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().map_err(run)? {
            return if status.success() {
                Ok(())
            } else {
                Err(StartError::Failed {
                    program: program.to_owned(),
                    status,
                })
            };
        }
        thread::sleep(POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_is_the_terminal_is_left_running_and_one_that_fails_at_once_is_told() {
        let root = tempfile::tempdir().unwrap();
        let end = root.path().join("end");
        let sleeps = [
            "-c".into(),
            "sleep 4; : > \"$0\"".into(),
            end.clone().into(),
        ];

        start("sh".as_ref(), &sleeps).unwrap();

        assert!(!end.exists(), "it waited for the terminal");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !end.exists() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
        assert!(end.exists(), "the terminal was ended");
        let failed = start("sh".as_ref(), &["-c".into(), "exit 3".into()]).unwrap_err();
        assert_eq!(failed.to_string(), "sh gave exit status: 3");
        assert!(matches!(
            start("no-such-terminal".as_ref(), &[]),
            Err(StartError::Run { .. })
        ));
    }
}
