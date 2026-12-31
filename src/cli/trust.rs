//! The `trust` command: whether you trust every project, or a folder, for every agent TJ starts.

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
        trust::{Standing, Subject, Trust},
    },
    escape::StrExt as _,
};

use super::Invocation;

/// `tj trust`'s arguments. None answers for you, so nothing but a person at a terminal says yes.
#[derive(Args)]
pub(super) struct Trusting {
    /// The folder to trust with everything in it [default: every project on this computer]
    folder: Option<PathBuf>,
}

impl Trusting {
    /// Ask about each yes the folder, or every project, needs, and record the answers.
    pub(super) fn run(self, invocation: &Invocation) -> Result<()> {
        if !invocation.context.is_person(&invocation.caller) {
            bail!("tj trust asks you, not an agent: run it in a terminal of your own");
        }
        if !io::stdin().is_terminal() {
            bail!("tj trust asks on a terminal, and this one takes no answer");
        }
        let folders = &invocation.folders;
        let trust = Trust::new(folders.state()?, folders.home(), agents::files());
        let subjects = match self.folder {
            None => vec![Subject::computer()],
            Some(folder) => {
                let folder = path::absolute(&folder)
                    .with_context(|| format!("cannot find the folder {}", folder.display()))?;
                let Standing {
                    covering,
                    recorded,
                    repository,
                    subjects,
                } = trust.standing(&folder)?;
                for wide in &covering {
                    say(&format!(
                        "Your yes for {wide} covers {}. To take it back, answer \"No\" to this \
                         in a terminal{}",
                        folder.display(),
                        wide.advice()
                    ))?;
                }
                if let Some(repository) = repository {
                    say(&format!(
                        "{} is a worktree of {repository}. To trust that repository with all its \
                         worktrees, run this in a terminal instead{}",
                        folder.display(),
                        repository.advice()
                    ))?;
                }
                if recorded {
                    say(&format!(
                        "You already said yes to {}. \"No\" here takes that back.",
                        folder.display()
                    ))?;
                }
                subjects
            }
        };
        // Ctrl-C ends the command itself, with nothing to end first.
        let never = AtomicBool::new(false);
        for subject in subjects {
            match subject.ask(&never) {
                Some(true) => {
                    trust.record(&subject)?;
                    say(&format!("You trust {subject}."))?;
                }
                Some(false) => {
                    trust.forget(&subject)?;
                    // Whatever is left to ask about was only for the sake of this one.
                    return say(&refusal(&trust, &subject)?);
                }
                None => bail!("no answer came, so nothing changed for {subject}"),
            }
        }
        Ok(())
    }
}

/// What "No" to `subject` leaves: whatever still covers it, and the other yeses in it.
fn refusal(trust: &Trust, subject: &Subject) -> Result<String> {
    let holding = trust.holding(subject)?;
    let left = if holding.is_empty() {
        "so TJ asks again before it starts an agent there. A conversation already open there goes \
         on until it next starts."
    } else {
        "but these still cover it. To take one back too, answer \"No\" to its command in a \
         terminal:"
    };
    let mut lines = vec![format!("You have no yes for {subject} now, {left}")];
    lines.extend(
        holding
            .iter()
            .map(|wide| format!("- {wide}{}", wide.advice())),
    );
    let kept = trust.covered(subject)?;
    if !kept.is_empty() {
        lines.push(
            "You still trust these, each by a yes of its own. To take one back, run tj trust with \
             its folder and answer no:"
                .to_owned(),
        );
    }
    lines.extend(kept.iter().map(|kept| format!("- {kept}")));
    Ok(lines.join("\n"))
}

/// Print `text` as a line on standard output, safe for the terminal.
fn say(text: &str) -> Result<()> {
    writeln!(io::stdout().lock(), "{}", text.for_terminal()).context("cannot print the answer")
}
