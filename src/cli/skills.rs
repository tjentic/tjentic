//! The `skills` commands: whether a publisher's skills say when they load, and which skills a step
//! brings.

use std::{io::Write as _, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use comfy_table::Table;
use tj::{
    domain::standards::proof::Example,
    escape::StrExt as _,
    plugins::{
        example,
        format::{self, Checked},
    },
    project::{selection::Checkout, skills::Skills},
    skills::Need,
    worktree::Worktree,
};

use super::{Invocation, TableExt as _, arguments::GitHubApi};

/// What to do with skills.
#[derive(Subcommand)]
pub(super) enum Command {
    /// Check that each skill of the plugins in a folder says when it loads, and proves it.
    ///
    /// Every SKILL.md under each plugin's folder is read as a session reads it. A skill is always
    /// on, or says under its metadata what it covers and gives two steps: one that must bring it
    /// and one that must not. Run it in a publisher's CI. It reads only the folder. Exits 0 when
    /// every skill passes and 1 when one doesn't.
    Check {
        /// The folder that holds the plugins [default: the current folder]
        folder: Option<PathBuf>,
    },
    /// Print which skills this project gives an agent before a step, and what brings each.
    ///
    /// The skills are those of the plugins the project pins, as `tj selection` lists them, apart
    /// from the always-on ones, which every conversation starts with.
    For(For),
}

/// `tj skills for`'s arguments.
#[derive(Args)]
pub(super) struct For {
    #[command(subcommand)]
    step: Step,
    #[command(flatten)]
    api: GitHubApi,
}

/// A step, in the words a skill's proof uses.
#[derive(Subcommand)]
enum Step {
    /// An agent writes a file that the main branch already has.
    Write(File),
    /// An agent creates a file.
    Create(File),
    /// An agent runs a command.
    Run {
        /// The command, as one argument, such as 'gh pr create --fill'
        command: String,
    },
    /// An agent uses a server's tool.
    Use {
        /// The tool, as SERVER/TOOL, such as `mail/send_message`
        tool: String,
    },
    /// Its user says something.
    Say {
        /// The message
        message: String,
    },
}

#[derive(Args)]
struct File {
    /// The file, from the root of its repository
    path: String,
    /// What the file gains
    #[arg(long)]
    text: Option<String>,
}

impl Command {
    /// Do it.
    pub(super) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        match self {
            Self::Check { folder } => {
                let folder = match folder {
                    Some(folder) => folder,
                    None => invocation.directory()?.to_owned(),
                };
                check(&format::check(&folder)?)
            }
            Self::For(asked) => asked.run(invocation).map(|()| ExitCode::SUCCESS),
        }
    }
}

/// Print what `checked` found wrong, or that nothing is.
fn check(checked: &Checked) -> Result<ExitCode> {
    let Checked {
        plugins,
        skills,
        always_on,
        faults,
    } = checked;
    let mut out = std::io::stdout().lock();
    for fault in faults {
        writeln!(out, "{}", fault.to_string().for_terminal())?;
    }
    if faults.is_empty() {
        writeln!(
            out,
            "{skills} skills in {plugins} plugins say when they load, {always_on} of them always"
        )?;
        Ok(ExitCode::SUCCESS)
    } else {
        let (failing, manifests) = checked.failing();
        let counts = [
            (failing, format!("{failing} of {skills} skills")),
            (
                manifests,
                format!("{manifests} of {plugins} plugins' manifests"),
            ),
        ];
        let counts = counts.into_iter().filter(|(failing, _)| *failing > 0);
        let counts: Vec<String> = counts.map(|(_, said)| said).collect();
        writeln!(out, "{} don't pass", counts.join(" and "))?;
        Ok(ExitCode::FAILURE)
    }
}

impl Step {
    fn example(self) -> Result<Example> {
        Ok(match self {
            Self::Write(File { path, text }) => Example::writing(path, text.as_deref()),
            Self::Create(File { path, text }) => Example::creating(path, text.as_deref()),
            Self::Run { command } => {
                let Some(example) = example::running(&command) else {
                    bail!("{command:?} isn't a command TJ can read: write it as Bash takes it");
                };
                example
            }
            Self::Use { tool } => example::using(&tool)?,
            Self::Say { message } => Example::Message(message),
        })
    }
}

impl For {
    fn run(self, invocation: &Invocation) -> Result<()> {
        let example = self.step.example()?;
        let directory = invocation.directory()?;
        let worktree = Worktree::discover(directory)
            .with_context(|| format!("{} selects no plugins", directory.display()))?;
        let selection = Checkout::new(worktree).selection()?;
        let skills = Skills::read(selection, &invocation.folders, self.api.url())?;
        for line in skills.unenforced() {
            eprintln!("note: {}", line.for_terminal());
        }
        let work = example.work();
        let needed = skills.selected.needed(&work);
        let mut out = std::io::stdout().lock();
        if needed.is_empty() {
            return writeln!(out, "no skill covers this").context("cannot print the skills");
        }
        let mut table = Table::new();
        table.set_header(["skill", "brought by"]);
        for Need { skill, by } in needed {
            let by: Vec<String> = by
                .iter()
                .map(|reason| reason.key().for_terminal())
                .collect();
            table.add_row([skill.to_string(), by.join(", ")]);
        }
        writeln!(out, "{}", table.aligned()).context("cannot print the skills")
    }
}
