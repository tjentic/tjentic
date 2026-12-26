use std::{
    fs::{File, OpenOptions},
    io,
    os::fd::AsFd as _,
    thread,
    time::{Duration, Instant},
};

use nix::{
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::{
        signal::{SigSet, SigmaskHow, Signal, killpg, pthread_sigmask},
        termios::{SetArg, Termios, tcgetattr, tcsetattr},
    },
    unistd::{Pid, getpgrp, tcgetpgrp, tcsetpgrp},
};
use thiserror::Error;

use crate::domain::session::Group;

/// The controlling terminal couldn't be opened.
#[derive(Debug, Error)]
#[error("cannot open the terminal")]
pub struct OpenError(#[source] io::Error);

/// The terminal couldn't be handed to a group.
#[derive(Debug, Error)]
pub enum HandError {
    /// Its foreground or its settings couldn't be read.
    #[error("cannot read the terminal")]
    Read(#[source] io::Error),
    /// The group couldn't be given the foreground, or continued in it.
    #[error("cannot hand over the terminal")]
    HandOver(#[source] io::Error),
}

/// The terminal couldn't be taken back from a group.
#[derive(Debug, Error)]
#[error("cannot take back the terminal")]
pub(super) struct TakeBackError(#[source] io::Error);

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
    pub(super) fn open() -> Result<Option<Self>, OpenError> {
        match OpenOptions::new().read(true).write(true).open("/dev/tty") {
            Ok(terminal) => Ok(Some(Self {
                terminal,
                ours: getpgrp(),
                saved: None,
            })),
            // No controlling terminal.
            Err(error) if error.raw_os_error() == Some(nix::Error::ENXIO as i32) => Ok(None),
            Err(source) => Err(OpenError(source)),
        }
    }

    /// Whether TJ's process group holds the terminal's foreground, so it is TJ's to hand over.
    pub(super) fn ours(&self) -> nix::Result<bool> {
        Ok(tcgetpgrp(&self.terminal)? == self.ours)
    }

    /// Wait up to `wait` for the terminal to go, as when its tab closes, and return whether it
    /// has. A terminal that closes signals only its first process and its foreground, which is
    /// the client's, so a `tj` under a shell or a script isn't told otherwise.
    pub(super) fn is_gone_within(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        let mut looks = [PollFd::new(self.terminal.as_fd(), PollFlags::empty())];
        let timeout = PollTimeout::try_from(wait).unwrap_or(PollTimeout::MAX);
        let polled = poll(&mut looks, timeout);
        let said = looks[0].revents().unwrap_or(PollFlags::empty());
        // Its first process may have ended and left it open, which only its foreground says.
        if said.intersects(PollFlags::POLLHUP | PollFlags::POLLERR)
            || tcgetpgrp(&self.terminal).is_err()
        {
            return true;
        }
        // macOS can't wait on a terminal, and says so at once.
        if polled.is_ok_and(|ready| ready > 0) {
            thread::sleep(until.saturating_duration_since(Instant::now()));
        }
        false
    }

    /// Give `group` the foreground if TJ's group holds it, saving the terminal's settings first,
    /// then let it run in case it read the terminal before it had the foreground and was
    /// stopped. When TJ's group doesn't hold it, it isn't TJ's to give, and nothing changes.
    pub(super) fn hand(&mut self, group: Group) -> Result<(), HandError> {
        let read = |errno: nix::Error| HandError::Read(errno.into());
        let hand_over = |errno: nix::Error| HandError::HandOver(errno.into());
        if !self.ours().map_err(read)? {
            return Ok(());
        }
        let group =
            Pid::try_from(group).map_err(|error| HandError::HandOver(io::Error::other(error)))?;
        self.saved = Some(tcgetattr(&self.terminal).map_err(read)?);
        quietly(|| tcsetpgrp(&self.terminal, group)).map_err(hand_over)?;
        killpg(group, Signal::SIGCONT).map_err(hand_over)
    }

    /// Take the foreground back from `group` for TJ's process group and put back the settings
    /// saved when it was handed over, if TJ ever handed it over and `group` holds it, or the
    /// group holding it has emptied, as when `group` has exited: otherwise the terminal is the
    /// shell's or another job's, and TJ leaves it alone.
    pub(super) fn take_back(&self, group: Group) -> Result<(), TakeBackError> {
        let Some(saved) = &self.saved else {
            return Ok(());
        };
        let take_back = |errno: nix::Error| TakeBackError(errno.into());
        let group = Pid::try_from(group).map_err(|error| TakeBackError(io::Error::other(error)))?;
        let holder = tcgetpgrp(&self.terminal).map_err(take_back)?;
        if holder != group && killpg(holder, None) != Err(nix::Error::ESRCH) {
            return Ok(());
        }
        quietly(|| {
            tcsetpgrp(&self.terminal, self.ours)?;
            tcsetattr(&self.terminal, SetArg::TCSANOW, saved)
        })
        .map_err(take_back)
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
