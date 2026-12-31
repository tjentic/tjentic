use std::{
    io,
    process::{ChildStdin, ChildStdout, Command, ExitStatus},
    time::{Duration, Instant},
};

use chrono::Utc;
#[cfg(target_os = "linux")]
use process_wrap::std::PropagateThreadDeath;
use process_wrap::std::{ChildWrapper, CommandWrap};
#[cfg(windows)]
use process_wrap::std::{CreationFlags, JobObject, KillOnDrop};
#[cfg(unix)]
use process_wrap::std::{ProcessGroup, ProcessSession};
use thiserror::Error;

#[cfg(unix)]
use super::foreground::{Foreground, HandError, OpenError};
use super::{Table, signals::Endings};
use crate::domain::session::{Group, ports::Processes as _};

/// How often a wait on a child checks for a request to end.
const POLL: Duration = Duration::from_millis(50);

/// Windows' `CREATE_NEW_PROCESS_GROUP`: the console's Ctrl+C misses the child, which a client at
/// the terminal reads as a key, and TJ can ask it alone to close.
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Where a child sits with respect to the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Seat {
    /// The interactive client, which reads and draws the terminal TJ was started in.
    Terminal,
    /// A child that reads and writes pipes, never the terminal, such as the app-server, headless
    /// Claude or a subagent. On Unix it leads a session of its own, without a controlling
    /// terminal, so a prompt it opens `/dev/tty` for fails at once rather than stopping it.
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
    /// The terminal it was to have couldn't be opened, so it wasn't started.
    #[cfg(unix)]
    #[error("cannot give {} the terminal", program.display())]
    OpenTerminal {
        /// The program.
        program: std::path::PathBuf,
        /// Why.
        source: OpenError,
    },
    /// The terminal couldn't be handed over, so the child was ended.
    #[cfg(unix)]
    #[error("cannot give {} the terminal", program.display())]
    HandTerminal {
        /// The program.
        program: std::path::PathBuf,
        /// Why.
        source: HandError,
    },
}

/// What came of waiting for a child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    /// It exited, like this.
    Exited(ExitStatus),
    /// This process was asked to end.
    Asked,
    /// It still runs.
    Running,
}

/// Whether a child has exited couldn't be told.
#[derive(Debug, Error)]
#[error("cannot wait for process {leader}")]
pub struct WaitError {
    /// The child's process ID.
    leader: u32,
    source: io::Error,
}

/// A child a session started, leading a process group of its own, and alone in a job on Windows,
/// which ends it with everything it started when the job is closed, also when TJ dies.
pub struct Child {
    process: Box<dyn ChildWrapper>,
    group: Group,
    exited: Option<ExitStatus>,
    /// The terminal it holds the foreground of, until TJ takes it back.
    #[cfg(unix)]
    foreground: Option<Foreground>,
    /// Whether an ending has run its course for it, which leaves a drop nothing to wait for.
    #[cfg(unix)]
    ended: bool,
}

impl Child {
    /// Start `command` in a group of its own, seated at `seat`. A `Terminal` child gets the
    /// terminal's foreground when TJ holds it, and gives it back with its settings as they were
    /// when it is ended or dropped. On Linux the child gets `SIGTERM` when the thread that
    /// started it ends, so a session process starts its children from its main thread.
    pub fn start(command: Command, seat: Seat) -> Result<Self, StartError> {
        let program = std::path::PathBuf::from(command.get_program());
        #[cfg(unix)]
        let mut foreground = match seat {
            Seat::Terminal => Foreground::open().map_err(|source| StartError::OpenTerminal {
                program: program.clone(),
                source,
            })?,
            Seat::Apart => None,
        };
        let mut wrapped = CommandWrap::from(command);
        #[cfg(unix)]
        match seat {
            Seat::Terminal => {
                wrapped.wrap(ProcessGroup::leader());
            }
            Seat::Apart => {
                wrapped.wrap(ProcessSession);
            }
        }
        #[cfg(target_os = "linux")]
        wrapped.wrap(PropagateThreadDeath::default());
        // process-wrap starts the command suspended until it is in the job, which `KillOnDrop`
        // creates to end everything in it when its last handle closes, as when TJ dies.
        #[cfg(windows)]
        {
            // Both share TJ's console: one `Apart` has pipes in place of its handles.
            let _ = seat;
            wrapped
                .wrap(JobObject)
                .wrap(KillOnDrop)
                .wrap(CreationFlags(CREATE_NEW_PROCESS_GROUP));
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
        // A process group's members are all in one session: TJ's for a `Terminal` child, and the
        // one an `Apart` child leads.
        #[cfg(unix)]
        let session = match seat {
            Seat::Terminal => nix::unistd::getsid(None)
                .ok()
                .and_then(|session| u32::try_from(session.as_raw()).ok()),
            Seat::Apart => Some(leader),
        };
        #[cfg(windows)]
        let session = None;
        let group = Group::new(leader, started_at, session);
        // TJ started in the background hands the terminal over once its shell gives it the
        // foreground, as the child's first read stops it.
        #[cfg(unix)]
        let handed = foreground
            .as_mut()
            .map_or(Ok(()), |terminal| terminal.hand(group));
        let child = Self {
            process,
            group,
            exited: None,
            #[cfg(unix)]
            foreground,
            #[cfg(unix)]
            ended: false,
        };
        #[cfg(unix)]
        if let Err(source) = handed {
            // Dropping it kills it and takes the terminal back.
            drop(child);
            return Err(StartError::HandTerminal { program, source });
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

    /// How it exited, once it has. A child at the terminal keeps it until it is ended, so keys
    /// pressed meanwhile reach its group rather than TJ. One that stops, as on Ctrl+Z, gets the
    /// terminal taken back while TJ's job stops too, for its shell to continue; whenever TJ's
    /// group holds the foreground while the child runs, as after `fg`, the child gets it.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, WaitError> {
        self.poll(true)
    }

    /// How it exited, if it has, never acting on a stop: for ending it, which nothing may
    /// suspend.
    pub(super) fn try_collect(&mut self) -> Result<Option<ExitStatus>, WaitError> {
        self.poll(false)
    }

    fn poll(&mut self, job_control: bool) -> Result<Option<ExitStatus>, WaitError> {
        if self.exited.is_none() {
            #[cfg(unix)]
            let exited = if self.foreground.is_some() {
                self.wait_at_terminal(job_control)
            } else {
                self.process.try_wait()
            };
            #[cfg(windows)]
            let exited = {
                let _ = job_control;
                self.process.try_wait()
            };
            self.exited = exited.map_err(|source| WaitError {
                leader: self.group.leader(),
                source,
            })?;
        }
        Ok(self.exited)
    }

    /// How a child at the terminal exited, if it has. Unlike the standard library's wait, this
    /// sees it stop, when `job_control` asks. Stopped for reading the terminal while TJ holds
    /// it, the child gets it. Otherwise TJ takes the terminal back if the child holds it and
    /// stops its own process group as its shell's job: the shell sees only that job. Once
    /// continued, TJ hands the terminal over if its group holds it, as after `fg`, and otherwise
    /// only continues the child, as after `bg`. A stop signal is discarded for a process group no
    /// shell watches, such as TJ's when a `tmux` pane runs it, so TJ goes on at once there.
    /// Failures here are left alone: a tab that closed meanwhile asks TJ to end.
    #[cfg(unix)]
    fn wait_at_terminal(&mut self, job_control: bool) -> io::Result<Option<ExitStatus>> {
        use std::os::unix::process::ExitStatusExt as _;

        use nix::{
            sys::{
                signal::{Signal, killpg},
                wait::{WaitPidFlag, WaitStatus, waitpid},
            },
            unistd::{Pid, getpgrp},
        };

        let group = self.group;
        let id = Pid::try_from(group).map_err(io::Error::other)?;
        let mut flags = WaitPidFlag::WNOHANG;
        if job_control {
            flags |= WaitPidFlag::WUNTRACED;
        }
        let status = waitpid(id, Some(flags))?;
        let Some(terminal) = &mut self.foreground else {
            return Ok(None);
        };
        match status {
            WaitStatus::Exited(_, code) => Ok(Some(ExitStatus::from_raw(code << 8))),
            WaitStatus::Signaled(_, signal, dumped) => Ok(Some(ExitStatus::from_raw(
                signal as i32 | if dumped { 0x80 } else { 0 },
            ))),
            WaitStatus::Stopped(_, Signal::SIGTTIN | Signal::SIGTTOU)
                if matches!(terminal.ours(), Ok(true)) =>
            {
                let _ = terminal.hand(group);
                Ok(None)
            }
            WaitStatus::Stopped(..) => {
                let _ = terminal.take_back(group);
                let _ = killpg(getpgrp(), Signal::SIGTSTP);
                if matches!(terminal.ours(), Ok(true)) {
                    let _ = terminal.hand(group);
                } else {
                    let _ = killpg(id, Signal::SIGCONT);
                }
                Ok(None)
            }
            _ => {
                if job_control {
                    let _ = terminal.hand(group);
                }
                Ok(None)
            }
        }
    }

    /// Wait for up to `time` until it exits, unless this process is asked to end or the terminal
    /// the child was given has gone first. Once it has exited, or this process is to end, end it
    /// with [`super::ending::end`], which also ends what it left
    /// running.
    pub fn wait_for(&mut self, time: Duration, endings: &Endings) -> Result<Waited, WaitError> {
        let until = Instant::now() + time;
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(Waited::Exited(status));
            }
            #[cfg(unix)]
            let ends = match &self.foreground {
                Some(terminal) => terminal.is_gone_within(POLL) || endings.asked(),
                None => endings.wait(POLL),
            };
            #[cfg(windows)]
            let ends = endings.wait(POLL);
            if ends {
                return Ok(Waited::Asked);
            }
            if Instant::now() >= until {
                return Ok(Waited::Running);
            }
        }
    }

    /// Kill its job on Windows, or its process group on Unix. Only while its leader hasn't been
    /// collected: after that the group's ID may be another's.
    pub(super) fn kill(&mut self) -> io::Result<()> {
        self.process.start_kill()
    }

    /// Let it go once an ending has run its course: dropping it then neither kills it again nor
    /// waits for it, since one that still runs after `SIGKILL`, as in uninterruptible sleep on a
    /// hung mount, may never exit.
    #[cfg(unix)]
    pub(super) fn mark_ended(&mut self) {
        self.ended = true;
    }

    /// Take the terminal back, if its group holds it. A failure leaves nothing more to try.
    #[cfg(unix)]
    pub(super) fn give_back(&mut self) {
        if let Some(terminal) = self.foreground.take() {
            let _ = terminal.take_back(self.group);
        }
    }
}

impl Drop for Child {
    /// A child dropped without being ended is killed with its group, and its job on Windows
    /// closes. On Unix that is only while its leader runs: process-wrap's `KillOnDrop` would
    /// signal the group's ID after the leader was collected, when it may name another group. One
    /// an ending has let go is only collected if it has exited.
    fn drop(&mut self) {
        #[cfg(unix)]
        if matches!(self.try_collect(), Ok(None)) && !self.ended {
            let _ = self.kill();
            let _ = self.process.wait();
        }
        #[cfg(unix)]
        self.give_back();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };

    use nix::unistd::{Pid, getsid};

    use super::*;
    use crate::{
        domain::session::Wrapper,
        processes::ending::{Ended, end},
    };

    /// A client that never exits, as one in uninterruptible sleep on a hung mount survives
    /// `SIGKILL`: waiting for it would block for good, so this one only records that it was
    /// waited for.
    #[derive(Debug)]
    struct NeverExits {
        waited: Arc<AtomicBool>,
    }

    impl ChildWrapper for NeverExits {
        // It wraps no process and answers all an ending asks of it itself.
        fn inner(&self) -> &dyn ChildWrapper {
            self
        }

        fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
            self
        }

        fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
            self
        }

        fn start_kill(&mut self) -> io::Result<()> {
            Ok(())
        }

        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            self.waited.store(true, Ordering::SeqCst);
            Err(io::Error::other("it never exits"))
        }
    }

    fn sleeper() -> Command {
        let mut command = Command::new("sleep");
        command.arg("600");
        command
    }

    #[test]
    fn an_apart_child_leads_a_session_of_its_own_and_records_it() {
        let child = Child::start(sleeper(), Seat::Apart).unwrap();
        let leader = child.group().leader();
        let session = getsid(Some(Pid::from_raw(i32::try_from(leader).unwrap()))).unwrap();
        assert_eq!(u32::try_from(session.as_raw()).unwrap(), leader);
        assert_eq!(child.group().session(), Some(leader));
        assert!(matches!(end(vec![child]).unwrap()[..], [Ended::Terminated]));
    }

    #[test]
    fn a_child_tj_has_not_collected_is_ended_even_when_its_start_time_reads_shifted() {
        let mut child = Child::start(sleeper(), Seat::Apart).unwrap();
        let group = child.group();
        // As after a clock step: the process table's start time no longer matches the record.
        child.group = Group::new(
            group.leader(),
            group.started_at() - chrono::TimeDelta::minutes(5),
            group.session(),
        );
        let running = Wrapper::running(group.leader(), &Table).unwrap().unwrap();
        assert!(matches!(end(vec![child]).unwrap()[..], [Ended::Terminated]));
        assert!(!running.is_running(&Table).unwrap());
    }

    #[test]
    fn an_ending_lets_go_of_a_child_that_never_exits_without_waiting_for_it() {
        let waited = Arc::new(AtomicBool::new(false));
        // Above every system's highest process ID, so no group has it and nothing is signalled.
        let leader = u32::try_from(i32::MAX).unwrap();
        let child = Child {
            process: Box::new(NeverExits {
                waited: Arc::clone(&waited),
            }),
            group: Group::new(leader, Utc::now(), None),
            exited: None,
            foreground: None,
            ended: false,
        };
        assert!(matches!(end(vec![child]).unwrap()[..], [Ended::Gone]));
        assert!(!waited.load(Ordering::SeqCst));
    }
}
