use std::{
    io::{self, Read},
    process::{Child, Output},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use easy_ext::ext;
use wait_timeout::ChildExt as _;

/// How often a wait checks whether it should stop.
const POLL: Duration = Duration::from_millis(100);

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
    use std::process::{Command, Stdio};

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
            .output_until(Duration::from_secs(60), &AtomicBool::new(true))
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
}
