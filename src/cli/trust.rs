//! The `trust` command: whether you trust a repository or folder, for every agent TJ starts.

use std::{
    io::{self, IsTerminal as _, Write as _},
    path::{self, PathBuf},
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use tj::{
    agents::{
        self,
        trust::{Scope, Subject, Trust, advice},
    },
    escape::StrExt as _,
};

use super::Invocation;

/// `tj trust`'s arguments. None answers for you, so nothing but a person at a terminal says yes.
#[derive(Args)]
pub(super) struct Trusting {
    /// The repository or folder [default: the current one]
    folder: Option<PathBuf>,
    /// Trust everything in the folder, now and later, such as the one that holds your projects
    #[arg(long)]
    all: bool,
}

impl Trusting {
    /// Ask about each yes a start in the folder needs, and record the answers.
    pub(super) fn run(self, invocation: &Invocation) -> Result<()> {
        if !invocation.context.is_person(&invocation.caller) {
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
        let standing = if self.all {
            trust.standing_of_all(&folder)?
        } else {
            trust.standing(&folder)?
        };
        for wide in &standing.covering {
            say(&format!(
                "Your yes for everything in {} covers {}. To take it back, answer \"No\" to \
                 this in a terminal{}",
                wide.display(),
                folder.display(),
                advice(Scope::Everything, wide)
            ))?;
        }
        if standing.subjects.is_empty() && standing.covering.is_empty() {
            return say(&format!(
                "There is nothing to trust in {}: an agent loads nothing there that needs your \
                 yes, and you gave none for it.",
                folder.display()
            ));
        }
        // Ctrl-C ends the command itself, with nothing to end first.
        let never = AtomicBool::new(false);
        for subject in standing.subjects {
            if !trust.covering(&subject)?.is_empty() {
                say(&format!(
                    "You also said yes to {subject} on its own. \"No\" takes back only that yes."
                ))?;
            }
            match subject.ask(&never) {
                Some(true) => {
                    trust.record(&subject)?;
                    say(&format!("You trust {subject}."))?;
                }
                Some(false) => {
                    trust.forget(&subject)?;
                    say(&refusal(&trust, &subject)?)?;
                    // What is above the folder was only to be asked about for its sake.
                    if subject.is_everything() {
                        break;
                    }
                }
                None => bail!("no answer came, so nothing changed for {subject}"),
            }
        }
        Ok(())
    }
}

/// What "No" to `subject` leaves: whatever still covers it, and the yeses to single places in it.
fn refusal(trust: &Trust, subject: &Subject) -> Result<String> {
    let covering = trust.covering(subject)?;
    if let Some(wide) = covering.first() {
        return Ok(format!(
            "You have no yes for {subject} on its own now. Your yes for everything in {} still \
             covers it.",
            wide.display()
        ));
    }
    if !subject.is_everything() {
        return Ok(format!(
            "You don't trust {subject}. A conversation already open there goes on until it next \
             starts."
        ));
    }
    let mut text = format!(
        "You don't trust {subject}, so each project in it needs its own yes. A conversation \
         already open there goes on until it next starts."
    );
    let kept = trust.inside(subject)?;
    if !kept.is_empty() {
        text.push_str(
            "\nYou also said yes to these in it on their own, and still trust them. To take one \
             back, run tj trust with its folder, or tj trust --all where it says everything:",
        );
        for kept in kept {
            text.push_str("\n- ");
            text.push_str(&kept.to_string());
        }
    }
    Ok(text)
}

/// Print `text` as a line on standard output, safe for the terminal.
fn say(text: &str) -> Result<()> {
    writeln!(io::stdout().lock(), "{}", text.for_terminal()).context("cannot print the answer")
}
