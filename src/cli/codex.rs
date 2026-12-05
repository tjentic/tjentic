//! `tj codex`: a Codex session in the current folder, on TJ's plugins at their pins.

use std::{
    io::{BufRead, IsTerminal, Write},
    path::Path,
    process::ExitCode,
};

use anyhow::{Context, Result};
use tj::{
    codex::{Program, driver::Driver},
    domain::session::Conversation,
    escape::StrExt,
};

use super::{
    Invocation,
    launch::{self, Opening},
    plugins::GitHubApi,
};

/// Start Codex in the current folder, and pass on how it exited.
pub(super) fn run(invocation: &Invocation, api: &GitHubApi) -> Result<ExitCode> {
    launch::open(
        |worker| {
            Ok(Driver::new(
                Program::find()?,
                invocation.folders.codex()?.to_path_buf(),
                std::env::current_exe().context("cannot tell where tj runs from")?,
                worker,
                Box::new(ask),
            ))
        },
        Opening {
            conversation: Conversation::New,
            folder: invocation.directory()?.to_path_buf(),
            title: None,
        },
        "codex",
        invocation,
        api,
    )
}

/// Ask on the terminal whether Codex may trust `folder`, as Codex's own screen would: `None`
/// when standard input isn't a terminal, or the answer can't be read.
fn ask(folder: &Path) -> Option<bool> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let question = format!(
        "Do you trust the files in {}? Codex loads this folder's own settings and hooks, and the plugins its repository selects, only in a folder you trust. [y/N] ",
        folder.display()
    );
    let mut terminal = std::io::stderr().lock();
    write!(terminal, "{}", question.for_terminal()).ok()?;
    terminal.flush().ok()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).ok()?;
    Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"))
}
