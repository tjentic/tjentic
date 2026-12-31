//! Opening a tab with a command that may be the terminal itself, which runs for as long as the
//! tab does: it is started so that it never ends with the session that opened it.

#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
mod windows;

use std::{ffi::OsString, sync::atomic::AtomicBool};

use super::{Tab, TabError, Terminal};

#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
use windows as imp;

/// Open `tab` in `terminal` with the variables `environment`, unless `stop` is set first.
pub(super) fn open(
    terminal: &dyn Terminal,
    tab: Tab<'_>,
    environment: &[(OsString, OsString)],
    stop: &AtomicBool,
) -> Result<(), TabError> {
    imp::open(terminal, tab, environment, stop)
}
