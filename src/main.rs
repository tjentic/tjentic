//! `tj`, the `TJentic` command.
mod cli;
mod hosts;

use std::{io::Write, process::ExitCode};

use tj::escape::StrExt;

fn main() -> ExitCode {
    // Before any child starts, so none inherits this process's standard handles.
    #[cfg(windows)]
    let ran = tj::processes::withhold_standard_handles()
        .map_err(anyhow::Error::new)
        .and_then(|()| cli::run());
    #[cfg(not(windows))]
    let ran = cli::run();
    match ran {
        Ok(code) => code,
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
