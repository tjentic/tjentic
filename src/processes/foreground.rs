use std::io::{self, IsTerminal as _};

use nix::{
    sys::{
        signal::{SigSet, SigmaskHow, Signal, killpg, pthread_sigmask},
        termios::{SetArg, Termios, tcgetattr, tcsetattr},
    },
    unistd::{Pid, getpgrp, tcgetpgrp, tcsetpgrp},
};
use thiserror::Error;

/// The terminal couldn't be read, handed over or taken back.
#[derive(Debug, Error)]
#[error("cannot {action} the terminal")]
pub struct TerminalError {
    /// What failed: read, hand over or take back.
    action: &'static str,
    source: io::Error,
}

impl TerminalError {
    fn new(action: &'static str) -> impl FnOnce(nix::Error) -> Self {
        move |errno| Self {
            action,
            source: io::Error::from(errno),
        }
    }
}

/// The terminal on standard input, with the settings it had when TJ started a child at it, so
/// they can be put back after a client leaves it in raw mode, and TJ's process group, whose
/// foreground TJ hands the child and takes back.
pub(super) struct Foreground {
    saved: Termios,
    ours: Pid,
}

impl Foreground {
    /// The terminal's settings now, or `None` when standard input is no terminal, so there is
    /// nothing to hand over. TJ needn't hold the terminal's foreground: started in the
    /// background, it hands it over once its shell gives it the foreground.
    pub(super) fn save() -> Result<Option<Self>, TerminalError> {
        let terminal = io::stdin();
        if !terminal.is_terminal() {
            return Ok(None);
        }
        let saved = tcgetattr(&terminal).map_err(TerminalError::new("read"))?;
        Ok(Some(Self {
            saved,
            ours: getpgrp(),
        }))
    }

    /// Whether TJ's process group holds the terminal's foreground, so it is TJ's to hand over.
    pub(super) fn ours(&self) -> bool {
        Self::holds(self.ours)
    }

    /// Whether the process group `group` holds the terminal's foreground.
    fn holds(group: Pid) -> bool {
        tcgetpgrp(io::stdin()).is_ok_and(|holder| holder == group)
    }

    /// Give `group` the foreground if TJ's group holds it, then let it run in case it read the
    /// terminal before it had the foreground and was stopped. When TJ's group doesn't hold it,
    /// it isn't TJ's to give, and nothing changes.
    pub(super) fn hand(&self, group: u32) -> Result<(), TerminalError> {
        if !self.ours() {
            return Ok(());
        }
        let group = pid(group).map_err(TerminalError::new("hand over"))?;
        quietly(|| tcsetpgrp(io::stdin(), group)).map_err(TerminalError::new("hand over"))?;
        killpg(group, Signal::SIGCONT).map_err(TerminalError::new("hand over"))
    }

    /// Take the foreground back from `group` for TJ's process group and put back the saved
    /// settings, if `group` holds it: when it doesn't, the terminal is the shell's or another
    /// job's, and TJ leaves it alone.
    pub(super) fn take_back(&self, group: u32) -> Result<(), TerminalError> {
        let group = pid(group).map_err(TerminalError::new("take back"))?;
        if !Self::holds(group) {
            return Ok(());
        }
        quietly(|| {
            tcsetpgrp(io::stdin(), self.ours)?;
            tcsetattr(io::stdin(), SetArg::TCSANOW, &self.saved)
        })
        .map_err(TerminalError::new("take back"))
    }
}

/// A process or group ID as the system calls take it.
fn pid(id: u32) -> nix::Result<Pid> {
    i32::try_from(id)
        .map(Pid::from_raw)
        .map_err(|_| nix::Error::EINVAL)
}

/// Run `operation` with `SIGTTOU` blocked on this thread: a process outside the foreground that
/// changes the terminal's foreground or settings is otherwise stopped.
fn quietly<T>(operation: impl FnOnce() -> nix::Result<T>) -> nix::Result<T> {
    let mut blocked = SigSet::empty();
    blocked.add(Signal::SIGTTOU);
    let mut before = SigSet::empty();
    pthread_sigmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut before))?;
    let done = operation();
    pthread_sigmask(SigmaskHow::SIG_SETMASK, Some(&before), None)?;
    done
}
