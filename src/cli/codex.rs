//! `tj codex`: a Codex session in the current folder, on TJ's plugins at their pins.

use std::process::ExitCode;

use anyhow::Result;
use tj::{
    agents::codex::{Program, driver::Driver},
    session::startup::{self, Opening},
    update::program,
};

use super::{Invocation, arguments::GitHubApi};

/// Open `opening` in Codex, and pass on how it exited.
pub(super) fn run(invocation: &Invocation, opening: Opening, api: &GitHubApi) -> Result<ExitCode> {
    let make = |worker| -> Result<_> {
        Ok(Driver::new(
            Program::find()?,
            invocation.folders.codex()?.to_path_buf(),
            program::installed()?,
            worker,
        ))
    };
    Ok(startup::open(
        make,
        opening,
        &invocation.context,
        "codex",
        &invocation.caller,
        &invocation.folders,
        api.url(),
    )?)
}
