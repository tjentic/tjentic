//! The `selection` command: the plugins a project's sessions load, and the commit the
//! marketplace pins each to.

use std::{io::Write, sync::atomic::AtomicBool};

use anyhow::{Context, Result};
use comfy_table::Table;
use tj::{escape::StrExt, project::selection::Checkout, worktree::Worktree};

use super::{
    Invocation, TableExt,
    plugins::{self, GitHubApi},
};

/// Print the plugins the project of the current folder's worktree selects, each with its pin
/// in the tjentic marketplace on GitHub through `api`, and a note for each plugin left out.
pub(super) fn run(invocation: &Invocation, api: &GitHubApi) -> Result<()> {
    let directory = match invocation.caller.worktree() {
        Some(worktree) => worktree,
        None => invocation.directory()?,
    };
    let worktree = Worktree::discover(directory)
        .with_context(|| format!("{} selects no plugins", directory.display()))?;
    let selection = Checkout::new(worktree).selection()?;
    let unread = selection.unread().iter().map(|location| {
        format!(
            "could not read {location}, where this branch left the default branch: it counts as enabling nothing there"
        )
    });
    let left_out = selection.replaced().map(|(identity, location)| {
        format!(
            "left out {identity}, which {location} enables: the tjentic marketplace replaced its marketplace"
        )
    });
    let others = selection.others().map(|(identity, location)| {
        format!(
            "left out {identity}, which {location} enables: it comes from another marketplace, which TJ's pins don't cover"
        )
    });
    for note in unread.chain(left_out).chain(others) {
        writeln!(std::io::stderr().lock(), "{}", note.for_terminal())
            .context("cannot print a note")?;
    }
    // A project that selects nothing needs no pins, so it needs no marketplace either.
    let plugins = if selection.names().next().is_none() {
        Vec::new()
    } else {
        // `tj selection` handles no Ctrl-C, so the terminal's ends it at once.
        let upstream = api.upstream(&AtomicBool::new(false))?;
        let reading = plugins::pins(invocation.folders.state()?, &upstream)?;
        if let Some(stale) = &reading.stale {
            writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "used the tjentic marketplace at {}, as TJ last read it: {stale}",
                    reading.commit.as_str()
                )
                .for_terminal()
            )
            .context("cannot print a note")?;
        }
        reading
            .marketplace
            .resolve(&selection)?
            .into_iter()
            .cloned()
            .collect()
    };
    let printed = if plugins.is_empty() {
        "this project selects no plugins".to_owned()
    } else {
        let mut table = Table::new();
        table.set_header(["plugin", "pin", "selected by"]);
        for plugin in &plugins {
            let selected_by = match selection.location(plugin.name()) {
                Some(location) => location.to_string(),
                None => format!(
                    "needed by {}",
                    plugins
                        .iter()
                        .filter(|other| other.dependencies().contains(plugin.name()))
                        .map(|other| other.name().as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            table.add_row([
                plugin.name().to_string(),
                plugin.pin().commit().as_str().to_owned(),
                selected_by.for_terminal(),
            ]);
        }
        table.aligned()
    };
    writeln!(std::io::stdout().lock(), "{printed}").context("cannot print the selection")
}
