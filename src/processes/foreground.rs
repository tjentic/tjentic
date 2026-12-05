use std::{
    fs::{File, OpenOptions},
    io,
};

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

/// The controlling terminal, `/dev/tty`, whatever standard input is, and TJ's process group,
/// whose foreground TJ hands a child and takes back, with the settings the terminal had when TJ
/// last handed it over, so they can be put back after a client leaves it in raw mode.
pub(super) struct Foreground {
    terminal: File,
    ours: Pid,
    saved: Option<Termios>,
}

impl Foreground {
    /// The controlling terminal, or `None` when this process has none, so there is nothing to
    /// hand over, nor can a child of it stop on reading one. TJ needn't hold the terminal's
    /// foreground: started in the background, it hands it over once its shell gives it the
    /// foreground.
    pub(super) fn open() -> Result<Option<Self>, TerminalError> {
        match OpenOptions::new().read(true).write(true).open("/dev/tty") {
            Ok(terminal) => Ok(Some(Self {
                terminal,
                ours: getpgrp(),
                saved: None,
            })),
            // No controlling terminal.
            Err(error) if error.raw_os_error() == Some(nix::Error::ENXIO as i32) => Ok(None),
            Err(source) => Err(TerminalError {
                action: "open",
                source,
            }),
        }
    }

    /// Whether TJ's process group holds the terminal's foreground, so it is TJ's to hand over.
    pub(super) fn ours(&self) -> bool {
        self.holds(self.ours)
    }

    /// Whether the process group `group` holds the terminal's foreground.
    fn holds(&self, group: Pid) -> bool {
        tcgetpgrp(&self.terminal).is_ok_and(|holder| holder == group)
    }

    /// Give `group` the foreground if TJ's group holds it, saving the terminal's settings first,
    /// then let it run in case it read the terminal before it had the foreground and was
    /// stopped. When TJ's group doesn't hold it, it isn't TJ's to give, and nothing changes.
    pub(super) fn hand(&mut self, group: u32) -> Result<(), TerminalError> {
        if !self.ours() {
            return Ok(());
        }
        let group = pid(group).map_err(TerminalError::new("hand over"))?;
        self.saved = Some(tcgetattr(&self.terminal).map_err(TerminalError::new("read"))?);
        quietly(|| tcsetpgrp(&self.terminal, group)).map_err(TerminalError::new("hand over"))?;
        killpg(group, Signal::SIGCONT).map_err(TerminalError::new("hand over"))
    }

    /// Take the foreground back from `group` for TJ's process group and put back the settings
    /// saved when it was handed over, if TJ ever handed it over and `group` holds it, or the
    /// group holding it has emptied, as when `group` has exited: otherwise the terminal is the
    /// shell's or another job's, and TJ leaves it alone.
    pub(super) fn take_back(&self, group: u32) -> Result<(), TerminalError> {
        let Some(saved) = &self.saved else {
            return Ok(());
        };
        let group = pid(group).map_err(TerminalError::new("take back"))?;
        let Ok(holder) = tcgetpgrp(&self.terminal) else {
            return Ok(());
        };
        if holder != group && killpg(holder, None) != Err(nix::Error::ESRCH) {
            return Ok(());
        }
        quietly(|| {
            tcsetpgrp(&self.terminal, self.ours)?;
            tcsetattr(&self.terminal, SetArg::TCSANOW, saved)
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
