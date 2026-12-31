//! The job TJ runs its client in would end the terminal with the sender's session, so the
//! desktop's own process starts it.

use std::{ffi::OsString, io, sync::atomic::AtomicBool};

use crate::terminal::{Tab, TabError, Terminal, script::Script, system::System};

pub(super) fn open(
    terminal: &dyn Terminal,
    tab: Tab<'_>,
    environment: &[(OsString, OsString)],
    stop: &AtomicBool,
) -> Result<(), TabError> {
    let name = terminal.name();
    let (program, arguments) = terminal.command(tab);
    let path = environment
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| value);
    let folder = std::env::current_dir().unwrap_or_default();
    let found = which::which_in(&program, path, folder).map_err(|error| TabError::Run {
        terminal: name,
        program: program.clone(),
        source: io::Error::new(io::ErrorKind::NotFound, error),
    })?;
    let folder = tab.script.path().parent().unwrap_or(tab.script.path());
    let script =
        Script::starting(folder, &found, &arguments).map_err(|source| TabError::Start {
            terminal: name,
            source,
        })?;
    let tab = Tab {
        title: tab.title,
        script: &script,
    };
    super::super::open(&System::Explorer, tab, environment, stop)
}
