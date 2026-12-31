use std::{io, process::Command};

use process_wrap::std::{ChildWrapper, CommandWrap, ProcessSession};

/// Start it in a session of its own, with no terminal.
pub(super) fn start(make: impl Fn() -> io::Result<Command>) -> io::Result<Box<dyn ChildWrapper>> {
    CommandWrap::from(make()?).wrap(ProcessSession).spawn()
}
