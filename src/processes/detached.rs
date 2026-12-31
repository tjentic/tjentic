#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{io, process::Command};

use process_wrap::std::ChildWrapper;

#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
use windows as imp;

/// Start the command `make` builds, which closing the tab or app that starts it doesn't end. A
/// system that refuses the first start gets another command, so `make` can be called twice.
pub(crate) fn start(make: impl Fn() -> io::Result<Command>) -> io::Result<Box<dyn ChildWrapper>> {
    imp::start(make)
}
