//! The hidden `tj start-terminal`, by which a `tj` that may run for as long as a session starts a
//! terminal that must outlive that session.

use std::{ffi::OsString, process::ExitCode};

use clap::Args;
use display_full_error::DisplayFullErrorExt as _;
use tj::terminal::stay::unix::start;

/// `tj start-terminal`'s arguments.
#[derive(Args)]
pub(crate) struct Arguments {
    /// The terminal's program.
    program: OsString,
    /// Its arguments.
    #[arg(allow_hyphen_values = true, trailing_var_arg = true)]
    arguments: Vec<OsString>,
}

impl Arguments {
    /// Start it, and say only why it didn't start, for the `tj` that asked to tell.
    pub(crate) fn run(&self) -> ExitCode {
        match start(&self.program, &self.arguments) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{}", error.display_full());
                ExitCode::FAILURE
            }
        }
    }
}
