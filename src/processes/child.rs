use std::{
    io,
    process::{ChildStdin, ChildStdout, Command, ExitStatus},
    time::Duration,
};

use chrono::Utc;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
#[cfg(target_os = "linux")]
use process_wrap::std::PropagateThreadDeath;
use process_wrap::std::{ChildWrapper, CommandWrap};
#[cfg(windows)]
use process_wrap::std::{CreationFlags, JobObject, KillOnDrop};
use thiserror::Error;

#[cfg(unix)]
use super::foreground::{Foreground, TerminalError};
use super::{Table, signals::Endings};
use crate::domain::session::{Group, ports::Processes as _};

/// How often a wait on a child checks for a request to end.
const POLL: Duration = Duration::from_millis(50);

/// Windows' `CREATE_NEW_PROCESS_GROUP`: the console's Ctrl+C misses the child.
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Where a child sits with respect to the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    /// The interactive client, which reads and draws the terminal TJ was started in.
    Terminal,
    /// A child that reads and writes pipes, never the terminal, such as the app-server, headless
    /// Claude or a subagent.
    Apart,
}

/// A child couldn't be started.
#[derive(Debug, Error)]
pub enum StartError {
    /// The operating system couldn't start it.
    #[error("cannot start {}", program.display())]
    Spawn {
        /// The program.
        program: std::path::PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The terminal couldn't be read or handed over, so the child was ended.
    #[cfg(unix)]
    #[error("cannot give {} the terminal", program.display())]
    Terminal {
        /// The program.
        program: std::path::PathBuf,
        /// Why.
        source: TerminalError,
    },
}

/// A child a session started, leading a process group of its own on Unix, and alone in a job on
/// Windows, which ends it with everything it started when the job is closed, also when TJ dies.
pub struct Child {
    process: Box<dyn ChildWrapper>,
    group: Group,
    exited: Option<ExitStatus>,
    /// The terminal it holds the foreground of, until TJ takes it back.
    #[cfg(unix)]
    foreground: Option<Foreground>,
}

impl Child {
    /// Start `command` in a group of its own, seated at `seat`. A `Terminal` child gets the
    /// terminal's foreground when TJ holds it, and gives it back with its settings as they were
    /// when the child exits or is ended. On Linux the child gets `SIGTERM` when the thread that
    /// started it ends, so a session process starts its children from its main thread.
    pub fn start(command: Command, seat: Seat) -> Result<Self, StartError> {
        let program = std::path::PathBuf::from(command.get_program());
        #[cfg(unix)]
        let foreground = match seat {
            Seat::Terminal => Foreground::save().map_err(|source| StartError::Terminal {
                program: program.clone(),
                source,
            })?,
            Seat::Apart => None,
        };
        let mut wrapped = CommandWrap::from(command);
        #[cfg(unix)]
        wrapped.wrap(ProcessGroup::leader());
        #[cfg(target_os = "linux")]
        wrapped.wrap(PropagateThreadDeath::default());
        // process-wrap starts the command suspended until it is in the job, which `KillOnDrop`
        // creates to end everything in it when its last handle closes, as when TJ dies.
        #[cfg(windows)]
        {
            wrapped.wrap(JobObject).wrap(KillOnDrop);
            if seat == Seat::Apart {
                wrapped.wrap(CreationFlags(CREATE_NEW_PROCESS_GROUP));
            }
        }
        let process = wrapped.spawn().map_err(|source| StartError::Spawn {
            program: program.clone(),
            source,
        })?;
        let leader = process.id();
        // A child that has already exited started about now; its ID can't be another's yet.
        let started_at = Table
            .started_at(leader)
            .ok()
            .flatten()
            .unwrap_or_else(Utc::now);
        let child = Self {
            process,
            group: Group::new(leader, started_at),
            exited: None,
            #[cfg(unix)]
            foreground,
        };
        #[cfg(unix)]
        if child.foreground.is_some()
            && let Err(source) = Foreground::hand(leader)
        {
            // Dropping it kills it and takes the terminal back.
            drop(child);
            return Err(StartError::Terminal { program, source });
        }
        Ok(child)
    }

    /// Its process group, to record under the session process.
    pub fn group(&self) -> Group {
        self.group
    }

    /// Its standard input and output, when its command piped both, taken the first time they
    /// are asked for.
    pub fn take_pipes(&mut self) -> Option<(ChildStdin, ChildStdout)> {
        let input = self.process.stdin().take()?;
        let output = self.process.stdout().take()?;
        Some((input, output))
    }

    /// How it exited, once it has, taking the terminal back then. A child holding the terminal
    /// that stops, as on Ctrl+Z, gets it taken back while TJ stops too, as a job its shell can
    /// continue, and handed back when TJ continues.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.exited.is_none() {
            #[cfg(unix)]
            {
                self.exited = if self.foreground.is_some() {
                    self.wait_at_terminal()?
                } else {
                    self.process.try_wait()?
                };
                if self.exited.is_some() {
                    self.give_back();
                }
            }
            #[cfg(windows)]
            {
                self.exited = self.process.try_wait()?;
            }
        }
        Ok(self.exited)
    }

    /// How a child holding the terminal exited, if it has. Unlike the standard library's wait,
    /// this sees it stop, and then stops TJ as its shell's job: the shell sees only TJ, which
    /// holds the terminal for the child. A stop signal is discarded for a process group no
    /// shell watches, such as TJ's when a `tmux` pane runs it, so TJ goes on at once there.
    #[cfg(unix)]
    fn wait_at_terminal(&mut self) -> io::Result<Option<ExitStatus>> {
        use std::os::unix::process::ExitStatusExt as _;

        use nix::{
            sys::{
                signal::{Signal, kill},
                wait::{WaitPidFlag, WaitStatus, waitpid},
            },
            unistd::{Pid, getpid},
        };

        let leader = Pid::from_raw(i32::try_from(self.group.leader()).map_err(io::Error::other)?);
        match waitpid(leader, Some(WaitPidFlag::WNOHANG | WaitPidFlag::WUNTRACED))? {
            WaitStatus::Exited(_, code) => Ok(Some(ExitStatus::from_raw(code << 8))),
            WaitStatus::Signaled(_, signal, dumped) => Ok(Some(ExitStatus::from_raw(
                signal as i32 | if dumped { 0x80 } else { 0 },
            ))),
            WaitStatus::Stopped(..) => {
                if let Some(terminal) = &self.foreground {
                    let _ = terminal.take_back();
                    kill(getpid(), Signal::SIGTSTP)?;
                    // Continued, by the shell or at once: the child gets the terminal back and
                    // runs again.
                    Foreground::hand(self.group.leader()).map_err(io::Error::other)?;
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Wait until it exits, returning how, or until this process is asked to end, returning
    /// `None`. Either way, then end it with [`super::ending::end`], which also ends what it left
    /// running.
    pub fn wait_unless(&mut self, endings: &Endings) -> io::Result<Option<ExitStatus>> {
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(Some(status));
            }
            if endings.wait(POLL) {
                return Ok(None);
            }
        }
    }

    /// Kill its job on Windows, or its process group on Unix. Only while its leader hasn't been
    /// collected: after that the group's ID may be another's.
    pub(super) fn kill(&mut self) -> io::Result<()> {
        self.process.start_kill()
    }

    /// Take the terminal back, if it holds it. A failure leaves nothing more to try.
    #[cfg(unix)]
    pub(super) fn give_back(&mut self) {
        if let Some(terminal) = self.foreground.take() {
            let _ = terminal.take_back();
        }
    }
}

impl Drop for Child {
    /// A child dropped without being ended is killed with its group, and its job on Windows
    /// closes. On Unix that is only while its leader runs: process-wrap's `KillOnDrop` would
    /// signal the group's ID after the leader was collected, when it may name another group.
    fn drop(&mut self) {
        #[cfg(unix)]
        if matches!(self.try_wait(), Ok(None)) {
            let _ = self.kill();
            let _ = self.process.wait();
        }
        #[cfg(unix)]
        self.give_back();
    }
}
