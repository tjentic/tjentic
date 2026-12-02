//! Native listener for linked pull request workflows, the session store and recovery.
mod cli;
mod hosts;

use std::{io::Write, process::ExitCode};

use tj_listener::terminal::StrExt;

fn main() -> ExitCode {
    match cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // TJ shows this line to the developer; keep each cause on it.
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("{error:#}").for_terminal()
            );
            ExitCode::FAILURE
        }
    }
}
