//! `tj`, the `TJentic` command.
mod cli;
mod hosts;

use std::{env, io::Write, process::ExitCode};

use anyhow::Result;
use clap::Parser;
use tj::{domain::session::Caller, escape::StrExt, folders::Folders, worktree::Worktree};

fn main() -> ExitCode {
    // A usage error exits 2 here, before anything is read.
    let arguments = cli::Cli::parse();
    let failure = arguments.failure();
    // Before any child starts, so none inherits this process's standard handles.
    #[cfg(windows)]
    let ran = tj::processes::withhold_standard_handles()
        .map_err(anyhow::Error::new)
        .and_then(|()| run(arguments));
    #[cfg(not(windows))]
    let ran = run(arguments);
    match ran {
        Ok(code) => code,
        Err(error) => {
            // TJ shows this line to the developer; keep each cause on it.
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("tj: {error:#}").for_terminal()
            );
            failure
        }
    }
}

/// Resolve who is calling, TJ's folders and the current folder once, from the environment, and
/// run the command with them.
fn run(arguments: cli::Cli) -> Result<ExitCode> {
    // Only the commands that use the current folder need it, so a deleted one fails only those.
    let directory = env::current_dir();
    let worktree = directory
        .as_deref()
        .ok()
        .and_then(|folder| Worktree::discover(folder).ok())
        .map(|tree| tree.root().to_path_buf());
    let caller = Caller::new(
        |name| env::var_os(name).map(|value| value.to_string_lossy().into_owned()),
        worktree,
    )?;
    let invocation = cli::Invocation {
        caller,
        folders: Folders::from_environment(),
        directory,
    };
    arguments.run(&invocation)
}
