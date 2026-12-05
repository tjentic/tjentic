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

/// The terminal on standard input while TJ's process group holds its foreground, with the
/// settings it had then, so they can be put back after a client leaves it in raw mode.
pub(super) struct Foreground {
    saved: Termios,
    ours: Pid,
}

impl Foreground {
    /// The terminal's settings now, or `None` when standard input is no terminal or TJ's process
    /// group doesn't hold its foreground, as when `tj` runs in the background, so there is
    /// nothing to hand over.
    pub(super) fn save() -> Result<Option<Self>, TerminalError> {
        let terminal = io::stdin();
        if !terminal.is_terminal() {
            return Ok(None);
        }
        let ours = getpgrp();
        if tcgetpgrp(&terminal).map_err(TerminalError::new("read"))? != ours {
            return Ok(None);
        }
        let saved = tcgetattr(&terminal).map_err(TerminalError::new("read"))?;
        Ok(Some(Self { saved, ours }))
    }

    /// Give `group` the foreground, once [`Foreground::save`] has saved it, then let it run in case it read the terminal before it had
    /// the foreground and was stopped.
    pub(super) fn hand(group: u32) -> Result<(), TerminalError> {
        let group = Pid::from_raw(i32::try_from(group).map_err(|_| TerminalError {
            action: "hand over",
            source: io::Error::from(io::ErrorKind::InvalidInput),
        })?);
        quietly(|| tcsetpgrp(io::stdin(), group)).map_err(TerminalError::new("hand over"))?;
        killpg(group, Signal::SIGCONT).map_err(TerminalError::new("hand over"))
    }

    /// Take the foreground back for TJ's process group and put back the saved settings.
    pub(super) fn take_back(&self) -> Result<(), TerminalError> {
        quietly(|| {
            tcsetpgrp(io::stdin(), self.ours)?;
            tcsetattr(io::stdin(), SetArg::TCSANOW, &self.saved)
        })
        .map_err(TerminalError::new("take back"))
    }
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
