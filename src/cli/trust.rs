//! The `trust` command: whether you trust a repository or folder, for every agent TJ starts.

use std::{
    io::{self, IsTerminal as _, Write as _},
    path::{self, PathBuf},
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use tj::{
    agents::{self, trust::Trust},
    escape::StrExt as _,
};

use super::Invocation;

/// `tj trust`'s arguments. None answers for you, so nothing but a person at a terminal says yes.
#[derive(Args)]
pub(super) struct Trusting {
    /// The repository or folder [default: the current one]
    folder: Option<PathBuf>,
}

impl Trusting {
    /// Ask about each yes a start in the folder needs, and record the answers.
    pub(super) fn run(self, invocation: &Invocation) -> Result<()> {
        if invocation.caller.client().is_some() || invocation.context.host().is_some() {
            bail!("tj trust asks you, not an agent: run it in a terminal of your own");
        }
        if !io::stdin().is_terminal() {
            bail!("tj trust asks on a terminal, and this one takes no answer");
        }
        let folder = match self.folder {
            // The current folder is known only where one is needed.
            Some(folder) => path::absolute(&folder)
                .with_context(|| format!("cannot find the folder {}", folder.display()))?,
            None => invocation.directory()?.to_path_buf(),
        };
        let folders = &invocation.folders;
        let trust = Trust::new(folders.state()?, folders.home(), agents::files());
        let subjects = trust.subjects(&folder)?;
        if subjects.is_empty() {
            return say(&format!(
                "There is nothing to trust in {}: an agent loads nothing there that needs your \
                 yes, and you gave none for it.",
                folder.display()
            ));
        }
        // Ctrl-C ends the command itself, with nothing to end first.
        let never = AtomicBool::new(false);
        for subject in subjects {
            let folder = subject.folder().display();
            match subject.ask(&never) {
                Some(true) => {
                    trust.record(&subject)?;
                    say(&format!("You trust {folder}."))?;
                }
                Some(false) => {
                    trust.forget(&subject)?;
                    say(&format!(
                        "You don't trust {folder}. A conversation already open there goes on \
                         until it next starts."
                    ))?;
                }
                None => bail!("no answer came, so nothing changed for {folder}"),
            }
        }
        Ok(())
    }
}

/// Print `text` as a line on standard output, safe for the terminal.
fn say(text: &str) -> Result<()> {
    writeln!(io::stdout().lock(), "{}", text.for_terminal()).context("cannot print the answer")
}
