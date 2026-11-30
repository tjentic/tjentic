//! Native listener for linked pull request workflows, the session store and recovery.
mod cli;
mod hosts;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // TJ shows this line to the developer; keep each cause on it.
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
