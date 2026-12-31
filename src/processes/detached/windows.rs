use std::{io, process::Command};

use process_wrap::std::{ChildWrapper, CommandWrap, CreationFlags};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Start it with a console of its own that has no window, so the programs it runs open no window
/// either, in a process group of its own, and out of the starter's job where the job allows that.
/// A job that forbids breaking away refuses the start, so it starts inside the job instead.
pub(super) fn start(make: impl Fn() -> io::Result<Command>) -> io::Result<Box<dyn ChildWrapper>> {
    let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
    let start = |flags| {
        // A command keeps one set of flags, so each try is a new command.
        CommandWrap::from(make()?)
            .wrap(CreationFlags(flags))
            .spawn()
    };
    match start(flags | CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => start(flags),
        started => started,
    }
}
