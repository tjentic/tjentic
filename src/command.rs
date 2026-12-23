use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    process::{Child, ChildStdin, Command, Output},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use easy_ext::ext;
#[cfg(unix)]
use process_wrap::std::ProcessSession;
use process_wrap::std::{ChildWrapper, CommandWrap, KillOnDrop};
#[cfg(windows)]
use process_wrap::std::{CreationFlags, JobObject};
use wait_timeout::ChildExt as _;

/// How often a wait on a [`Running`] child checks whether it should stop.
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
    /// process the child started, such as the interpreter behind `az.cmd`, holds stdout open past the
    /// deadline. Stderr only explains a failure: if such a process holds it open, it reads as
    /// empty once the deadline passes. A stream that was not piped reads as empty.
    fn output_within(&mut self, timeout: Duration) -> io::Result<Option<Output>> {
        let deadline = Instant::now() + timeout;
        let stdout = self.stdout.take().map(Reading::start);
        let stderr = self.stderr.take().map(Reading::start);
        let status = match self.wait_timeout(timeout) {
            Ok(Some(status)) => status,
            outcome => {
                let _ = self.kill();
                self.wait()?;
                outcome?;
                return Ok(None);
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

/// An environment variable's name.
pub(crate) struct Variable<'a>(pub(crate) &'a OsStr);

impl Variable<'_> {
    /// Whether the variable belongs to one client session, so what outlives that session, such
    /// as the runtime or a handoff's recipient, doesn't take it: a client's markers, such as
    /// `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID` and `CODEX_THREAD_ID`, its other session
    /// variables, and TJ's own. `CODEX_HOME` names the user's Codex profile, which both use.
    pub(crate) fn belongs_to_one_session(&self) -> bool {
        let Some(name) = self.0.to_str() else {
            return false;
        };
        let name = name.to_ascii_uppercase();
        name == "CLAUDECODE"
            || name.starts_with("CLAUDE_CODE_")
            || (name.starts_with("CODEX_") && name != "CODEX_HOME")
            || name.starts_with("TJ_")
    }
}

/// A command that outlives the client session TJ runs in.
#[ext(OutsideExt)]
pub(crate) impl Command {
    /// Without the variables that belong to that session.
    fn outside_the_session(&mut self) -> &mut Self {
        for (name, _) in std::env::vars_os() {
            if Variable(&name).belongs_to_one_session() {
                self.env_remove(name);
            }
        }
        self
    }
}

/// A command that a stop flag or a deadline kills with everything it started.
pub(crate) struct Group(CommandWrap);

impl Group {
    /// The command apart from the terminal: in its own session and process group on Unix, or
    /// its own job and console process group on Windows. The terminal's Ctrl-C reaches TJ and
    /// not it, and it has no terminal to prompt on, so a prompt fails at once.
    pub(crate) fn new(command: Command) -> Self {
        let mut wrapped = CommandWrap::from(command);
        #[cfg(unix)]
        wrapped.wrap(ProcessSession);
        // process-wrap starts the command suspended until it is in the job whichever of these
        // comes first, as `CreationFlags`' documentation says.
        #[cfg(windows)]
        wrapped
            .wrap(JobObject)
            .wrap(CreationFlags(CREATE_NEW_PROCESS_GROUP));
        wrapped.wrap(KillOnDrop);
        Self(wrapped)
    }

    /// The command in TJ's own process group, so the terminal's Ctrl-C stops it with TJ, for
    /// a command that doesn't handle Ctrl-C itself.
    pub(crate) fn shared(command: Command) -> Self {
        let mut wrapped = CommandWrap::from(command);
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

    /// As [`ChildExt::output_within`], and also killed once `stop` is set, which fails with
    /// [`io::ErrorKind::Interrupted`]. At the deadline or a stop it is killed with everything
    /// it started, also when the command has exited and something it started holds a pipe.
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
        let stdout = match stdout {
            Some(reading) => match self.drain(&reading, deadline, stop)? {
                Some(bytes) => bytes,
                None => return Ok(None),
            },
            None => Vec::new(),
        };
        let stderr = match stderr {
            Some(reading) => self.drain(&reading, deadline, stop)?.unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(Some(Output {
            status,
            stdout,
            stderr,
        }))
    }

    /// Everything `reading` delivers once the command has exited, or `None` when something
    /// it started still holds the pipe at `deadline`. That is killed then, or once `stop` is
    /// set.
    fn drain(
        &mut self,
        reading: &Reading,
        deadline: Instant,
        stop: &AtomicBool,
    ) -> io::Result<Option<Vec<u8>>> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some(bytes) = reading.finish_within(left.min(POLL)) {
                return Ok(Some(bytes));
            }
            if stop.load(Ordering::SeqCst) {
                let _ = self.0.start_kill();
                return Err(io::ErrorKind::Interrupted.into());
            }
            if left.is_zero() {
                let _ = self.0.start_kill();
                return Ok(None);
            }
        }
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
        self.finish_within(deadline.saturating_duration_since(Instant::now()))
    }

    /// Everything the stream delivered, if it closes within `wait`.
    fn finish_within(&self, wait: Duration) -> Option<Vec<u8>> {
        match self.0.recv_timeout(wait) {
            Ok(bytes) => Some(bytes),
            Err(RecvTimeoutError::Timeout) => None,
            // The reading thread ended without its bytes, so none will come.
            Err(RecvTimeoutError::Disconnected) => Some(Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    /// Run `unix` with `sh`, or `windows` with PowerShell.
    fn shell(unix: &str, windows: &str) -> Child {
        command(unix, windows)
            .spawn()
            .expect("the platform shell runs")
    }

    /// `unix` for `sh`, or `windows` for PowerShell, with its output piped.
    fn command(unix: &str, windows: &str) -> Command {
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
            .stderr(Stdio::piped());
        command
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
    fn a_child_is_stopped_once_asked_to_stop() {
        let mut child = Group::new(command("sleep 30", "Start-Sleep 30"))
            .spawn()
            .expect("the platform shell runs");
        let started = Instant::now();
        let error = child
            .output_until(Duration::from_mins(1), &AtomicBool::new(true))
            .expect_err("the wait was stopped");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(started.elapsed() < Duration::from_secs(10));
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

    /// The process ID that the command `sh -c script`, run by `group`, printed.
    #[cfg(unix)]
    fn printed(group: fn(Command) -> Group, script: &str) -> String {
        let mut command = Command::new("sh");
        command
            .args(["-c", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = group(command)
            .spawn()
            .expect("sh runs")
            .output_until(Duration::from_secs(30), &AtomicBool::new(false))
            .expect("the child is waited for")
            .expect("the child finished in time");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    #[cfg(unix)]
    #[test]
    fn a_command_apart_leads_its_own_session_so_it_has_no_terminal_to_prompt_on() {
        let said = printed(Group::new, "echo $$ $(ps -o sid= -p $$)");
        let (pid, session) = said.split_once(' ').expect("sh printed two numbers");

        assert_eq!(pid, session.trim());
    }

    #[cfg(unix)]
    #[test]
    fn a_shared_command_is_in_tj_s_process_group() {
        let own = Command::new("ps")
            .args(["-o", "pgid=", "-p", &std::process::id().to_string()])
            .output()
            .expect("ps runs");

        assert_eq!(
            printed(Group::shared, "ps -o pgid= -p $$"),
            String::from_utf8_lossy(&own.stdout).trim()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_after_the_command_exits_kills_what_holds_its_pipe() {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let started = folder.path().join("started");
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 30 & echo $! > \"$1\"", "sh"])
            .arg(&started)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = Group::new(command).spawn().expect("sh runs");
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let asked = std::sync::Arc::clone(&stop);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            asked.store(true, Ordering::SeqCst);
        });
        let begun = Instant::now();

        let error = child
            .output_until(Duration::from_mins(1), &stop)
            .expect_err("the wait was stopped");

        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(begun.elapsed() < Duration::from_secs(10));
        let helper = std::fs::read_to_string(&started).expect("sh wrote the helper's ID");
        let deadline = Instant::now() + Duration::from_secs(10);
        while running(helper.trim()) {
            assert!(Instant::now() < deadline, "the helper outlived the stop");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
