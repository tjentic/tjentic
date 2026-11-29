use std::{
    io::{self, Read},
    process::{Child, Output},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use easy_ext::ext;
use wait_timeout::ChildExt as _;

/// Reading a child process's piped output to completion.
#[ext(ChildExt)]
pub(crate) impl Child {
    /// Wait up to `timeout` for the child to exit and for its piped stdout and stderr to close.
    /// A child still running at the deadline is killed. Returns `None` then, and also when a
    /// process the child started, such as the Python behind `az.cmd`, keeps a pipe open past the
    /// deadline. A stream that was not piped reads as empty.
    fn output_within(&mut self, timeout: Duration) -> io::Result<Option<Output>> {
        let deadline = Instant::now() + timeout;
        let stdout = self.stdout.take().map(read_all);
        let stderr = self.stderr.take().map(read_all);
        let Some(status) = self.wait_timeout(timeout)? else {
            let _ = self.kill();
            self.wait()?;
            return Ok(None);
        };
        // std's `wait_with_output` would wait for the pipes without a deadline.
        let read = |stream: Option<Receiver<Vec<u8>>>| match stream {
            Some(stream) => stream
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok(),
            None => Some(Vec::new()),
        };
        let (Some(stdout), Some(stderr)) = (read(stdout), read(stderr)) else {
            return Ok(None);
        };
        Ok(Some(Output {
            status,
            stdout,
            stderr,
        }))
    }
}

/// Everything `stream` delivers, read on its own thread so a deadline can stop the wait.
fn read_all(mut stream: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read error leaves what arrived; the exit status decides the outcome.
        let _ = stream.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver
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
}
