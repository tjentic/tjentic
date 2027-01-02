//! The hidden `hook` command, which the clients TJ starts run before a tool call.

use std::{
    ffi::OsString,
    io::{self, Read as _, Write as _},
    path::Path,
    process::ExitCode,
};

use clap::Args;
use tj::{agents::hook, folders::Folders};

/// `tj hook`'s arguments, as [`hook::arguments`] gives them. They are taken as they come: a usage
/// error's exit code would stop every call of a session that a `tj` replaced since had started.
#[derive(Args)]
pub(crate) struct Hook {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    arguments: Vec<OsString>,
}

impl Hook {
    /// Answer the call on standard input. Whatever fails, it succeeds and says nothing, so the
    /// call goes ahead.
    pub(crate) fn run(&self) -> ExitCode {
        // Before any child starts, so none inherits this process's standard handles and keeps the
        // client waiting for them. A hook that can't withhold them still answers.
        #[cfg(windows)]
        let _ = tj::processes::withhold_standard_handles();
        // Without them a failure can't be recorded, and the call is answered all the same.
        let folders = Folders::from_environment().ok();
        let mut input = Vec::new();
        if let [carrier, launch, part @ ..] = self.arguments.as_slice()
            && let Some(Ok(carrier)) = carrier.to_str().map(str::parse)
            && io::stdin().read_to_end(&mut input).is_ok()
        {
            hook::answer(
                carrier,
                Path::new(launch),
                part.first().and_then(|part| part.to_str()?.parse().ok()),
                input,
                std::env::home_dir(),
                folders.as_ref().and_then(|folders| folders.state().ok()),
                |answer| {
                    // A client that stopped reading takes no answer.
                    let _ = writeln!(io::stdout(), "{answer}");
                },
            );
        }
        ExitCode::SUCCESS
    }
}
