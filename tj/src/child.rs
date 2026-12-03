use std::{
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Output},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use easy_ext::ext;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
use process_wrap::std::{ChildWrapper, CommandWrap, KillOnDrop};
#[cfg(windows)]
use process_wrap::std::{CreationFlags, JobObject};
use wait_timeout::ChildExt as _;

/// How often a wait checks whether it should stop.
const POLL: Duration = Duration::from_millis(100);
/// How long a wait on a [`Running`] child first pauses, doubling to [`POLL`], so a quick child
/// is seen quickly.
const FIRST_PAUSE: Duration = Duration::from_millis(1);
/// Windows' `CREATE_NEW_PROCESS_GROUP`: the console's Ctrl-C and Ctrl-Break for TJ's group miss
/// the child.
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Reading a child process's piped output to completion.
#[ext(ChildExt)]
pub(crate) impl Child {
    /// Wait up to `timeout` for the child to exit and close its piped stdout. A child still
    /// running at the deadline, or one that cannot be waited for, is killed and reaped, so it
    /// cannot finish a request after its caller gave up. Returns `None` then, and also when a
    /// process the child started, such as the Python behind `az.cmd`, holds stdout open past the
    /// deadline. Stderr only explains a failure: if such a process holds it open, it reads as
    /// empty once the deadline passes. A stream that was not piped reads as empty.
    fn output_within(&mut self, timeout: Duration) -> io::Result<Option<Output>> {
        self.output_until(timeout, &AtomicBool::new(false))
    }

    /// As [`output_within`](ChildExt::output_within), and also killed and reaped once `stop`
    /// is set, which fails with [`io::ErrorKind::Interrupted`].
    fn output_until(&mut self, timeout: Duration, stop: &AtomicBool) -> io::Result<Option<Output>> {
        let deadline = Instant::now() + timeout;
        let stdout = self.stdout.take().map(Reading::start);
        let stderr = self.stderr.take().map(Reading::start);
        let status = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.wait_timeout(left.min(POLL)) {
                Ok(Some(status)) => break status,
                Ok(None) if stop.load(Ordering::SeqCst) => {
                    let _ = self.kill();
                    self.wait()?;
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(None) if !left.is_zero() => {}
                outcome => {
                    let _ = self.kill();
                    self.wait()?;
                    outcome?;
                    return Ok(None);
                }
            }
        };
        // std's `wait_with_output` would wait for the pipes without a deadline.
        let stdout = match stdout.map(|reading| reading.finish_by(deadline)) {
            Some(Some(bytes)) => bytes,
            Some(None) => return Ok(None),
            None => Vec::new(),
        };
        let stderr = stderr
            .and_then(|reading| reading.finish_by(deadline))
            .unwrap_or_default();
        Ok(Some(Output {
            status,
            stdout,
            stderr,
        }))
    }
}

/// A command in its own process group on Unix, or its own job and console process group on
/// Windows, so the terminal's Ctrl-C reaches TJ and not it, and killing it kills everything it
/// started.
pub(crate) struct Group(CommandWrap);

impl Group {
    pub(crate) fn new(command: Command) -> Self {
        let mut wrapped = CommandWrap::from(command);
        #[cfg(unix)]
        wrapped.wrap(ProcessGroup::leader());
        #[cfg(windows)]
        wrapped
            .wrap(JobObject)
            .wrap(CreationFlags(CREATE_NEW_PROCESS_GROUP));
        wrapped.wrap(KillOnDrop);
        Self(wrapped)
    }

    /// Start the command. It is killed, with everything it started, when dropped.
    pub(crate) fn spawn(mut self) -> io::Result<Running> {
        self.0.spawn().map(Running)
    }
}

/// A command started in a [`Group`].
pub(crate) struct Running(Box<dyn ChildWrapper>);

impl Running {
    /// Its piped stdin, once.
    pub(crate) fn stdin(&mut self) -> Option<ChildStdin> {
        self.0.stdin().take()
    }

    /// As [`ChildExt::output_until`], killing everything the command started at the deadline
    /// or once `stop` is set.
    pub(crate) fn output_until(
        &mut self,
        timeout: Duration,
        stop: &AtomicBool,
    ) -> io::Result<Option<Output>> {
        let deadline = Instant::now() + timeout;
        let stdout = self.0.stdout().take().map(Reading::start);
        let stderr = self.0.stderr().take().map(Reading::start);
        let mut pause = FIRST_PAUSE;
        let status = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.0.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if stop.load(Ordering::SeqCst) => {
                    let _ = self.0.start_kill();
                    self.0.wait()?;
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(None) if !left.is_zero() => {
                    thread::sleep(pause.min(left));
                    pause = (pause * 2).min(POLL);
                }
                outcome => {
                    let _ = self.0.start_kill();
                    self.0.wait()?;
                    outcome?;
                    return Ok(None);
                }
            }
        };
        let stdout = match stdout.map(|reading| reading.finish_by(deadline)) {
            Some(Some(bytes)) => bytes,
            Some(None) => return Ok(None),
            None => Vec::new(),
        };
        let stderr = stderr
            .and_then(|reading| reading.finish_by(deadline))
            .unwrap_or_default();
        Ok(Some(Output {
            status,
            stdout,
            stderr,
        }))
    }
}

/// Bytes written to a stream on their own thread, so a reader that never reads can't hold the
/// writer past its deadline.
pub(crate) struct Writing(Receiver<io::Result<()>>);

impl Writing {
    /// Write `bytes` to `stream`, then close it.
    pub(crate) fn start(mut stream: impl Write + Send + 'static, bytes: Vec<u8>) -> Self {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(stream.write_all(&bytes));
        });
        Self(receiver)
    }

    /// Whether every byte was written: an error when the write failed, or hadn't ended by
    /// `deadline`.
    pub(crate) fn finish_by(self, deadline: Instant) -> io::Result<()> {
        self.0
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }
}

/// A stream read to its end on its own thread, so a deadline can stop the wait.
pub(crate) struct Reading(Receiver<Vec<u8>>);

impl Reading {
    pub(crate) fn start(mut stream: impl Read + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            // A read error leaves what arrived; the exit status decides the outcome.
            let _ = stream.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
        Self(receiver)
    }

    /// Everything the stream delivered, if it closed by `deadline`.
    pub(crate) fn finish_by(self, deadline: Instant) -> Option<Vec<u8>> {
        self.0
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    /// Run `unix` with `sh`, or `windows` with PowerShell.
    fn shell(unix: &str, windows: &str) -> Child {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("powershell");
            command.args(["-NoProfile", "-Command", windows]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", unix]);
            command
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the platform shell runs")
    }

    #[test]
    fn a_child_that_finishes_in_time_returns_what_it_printed() {
        let output = shell(
            "echo out; echo err 1>&2; exit 3",
            "echo out; [Console]::Error.WriteLine('err'); exit 3",
        )
        .output_within(Duration::from_secs(30))
        .expect("the child is waited for")
        .expect("the child finished in time");
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "out");
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "err");
    }

    #[test]
    fn a_child_still_running_at_the_deadline_is_stopped() {
        let mut child = shell("sleep 30", "Start-Sleep 30");
        let started = Instant::now();
        assert!(
            child
                .output_within(Duration::from_millis(200))
                .expect("the child is waited for")
                .is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(child.try_wait().expect("the child was reaped").is_some());
    }

    #[test]
    fn a_child_is_stopped_and_reaped_once_asked_to_stop() {
        let mut child = shell("sleep 30", "Start-Sleep 30");
        let started = Instant::now();
        let error = child
            .output_until(Duration::from_mins(1), &AtomicBool::new(true))
            .expect_err("the wait was stopped");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(child.try_wait().expect("the child was reaped").is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_grandchild_holding_a_pipe_open_does_not_hold_the_caller() {
        let started = Instant::now();
        let output = shell("sleep 5 & echo started", "")
            .output_within(Duration::from_millis(300))
            .expect("the child is waited for");
        assert!(output.is_none());
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[cfg(unix)]
    #[test]
    fn stderr_held_open_by_a_grandchild_reads_as_empty_after_the_child_exits() {
        let output = shell("sleep 5 >/dev/null & echo token", "")
            .output_within(Duration::from_millis(500))
            .expect("the child is waited for")
            .expect("stdout closed when the child exited");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "token");
        assert_eq!(output.stderr, b"");
    }

    /// Whether process `pid` still runs, or is a zombie no one has reaped yet.
    #[cfg(unix)]
    fn running(pid: &str) -> bool {
        Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    }

    #[cfg(unix)]
    #[test]
    fn stopping_a_command_in_a_group_stops_what_it_started() {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let started = folder.path().join("started");
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 30 & echo $! > \"$1\"; wait", "sh"])
            .arg(&started)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = Group::new(command).spawn().expect("sh runs");
        let deadline = Instant::now() + Duration::from_secs(10);
        let helper = loop {
            match std::fs::read_to_string(&started) {
                Ok(pid) if pid.ends_with('\n') => break pid.trim().to_owned(),
                _ => {
                    assert!(Instant::now() < deadline, "the helper never started");
                    thread::sleep(Duration::from_millis(20));
                }
            }
        };

        let error = child
            .output_until(Duration::from_mins(1), &AtomicBool::new(true))
            .expect_err("the wait was stopped");

        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        // The killed helper is reaped by whoever adopted it, soon after.
        let deadline = Instant::now() + Duration::from_secs(10);
        while running(&helper) {
            assert!(Instant::now() < deadline, "the helper outlived the stop");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_in_a_group_is_outside_the_terminal_s_process_group() {
        let group = |pid: &str| {
            let output = Command::new("ps")
                .args(["-o", "pgid=", "-p", pid])
                .output()
                .expect("ps runs");
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        let mut command = Command::new("sh");
        command
            .args(["-c", "ps -o pgid= -p $$"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = Group::new(command)
            .spawn()
            .expect("sh runs")
            .output_until(Duration::from_secs(30), &AtomicBool::new(false))
            .expect("the child is waited for")
            .expect("the child finished in time");

        let own = group(&std::process::id().to_string());
        assert_ne!(own, "");
        assert_ne!(String::from_utf8_lossy(&output.stdout).trim(), own);
    }
}
