//! The `selection` command: the plugins a project's sessions load, and the commit the
//! marketplace pins each to.

use std::{
    io::Write,
    sync::{Arc, atomic::AtomicBool},
};

use anyhow::{Context, Result};
use comfy_table::Table;
use tj::{
    domain::plugin::{Loader, Selection, Unheld, Unvouched},
    escape::StrExt,
    project::selection::Checkout,
    worktree::Worktree,
};

use super::{
    Invocation, TableExt,
    plugins::{self, GitHubApi},
};

/// Print the plugins the project of the current folder's worktree selects, each with its pin
/// in the marketplace it declares, read on GitHub through `api`, and a note for each plugin
/// left out.
pub(super) fn run(invocation: &Invocation, api: &GitHubApi) -> Result<()> {
    let directory = match invocation.caller.worktree() {
        Some(worktree) => worktree,
        None => invocation.directory()?,
    };
    let worktree = Worktree::discover(directory)
        .with_context(|| format!("{} selects no plugins", directory.display()))?;
    let selection = Checkout::new(worktree).selection()?;
    print_notes(&selection)?;
    // A project that selects nothing needs no pins, so it needs no marketplace either.
    let plugins = if selection.origin().is_none() || selection.is_empty() {
        Vec::new()
    } else {
        // `tj selection` handles no Ctrl-C, so the terminal's ends it at once.
        let stop = Arc::new(AtomicBool::new(false));
        let upstream = api.upstream(&selection, &stop)?;
        // Held as a session holds them, since a plugin's own manifest can name more it needs.
        let prepared = plugins::prepare(
            selection.clone(),
            // The stricter client, so the notes tell of a plugin Claude alone can't load pinned.
            Loader::Claude,
            invocation.folders.state()?,
            &upstream,
            &stop,
        )?;
        if let Some(stale) = &prepared.stale {
            writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "used the marketplace {} at {}, as TJ last read it: {}",
                    stale.repository,
                    stale.commit.as_str(),
                    stale.reason
                )
                .for_terminal()
            )
            .context("cannot print a note")?;
        }
        print_unheld(&prepared.unheld)?;
        prepared.plugins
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

/// Print to standard error a note for each settings file of `selection` that couldn't be read
/// and each plugin it left out or doesn't pin, so whoever starts a session sees why it lacks
/// them.
pub(super) fn print_notes(selection: &Selection) -> Result<()> {
    let unread = selection.unread().iter().map(|location| {
        format!(
            "could not read {location}, where this branch left the default branch: it counts as enabling nothing there"
        )
    });
    let others = selection.others().map(|(identity, location)| {
        format!(
            "left out {identity}, which {location} enables: it comes from another marketplace, which TJ's pins don't cover"
        )
    });
    let personal = selection.personal().map(|(identity, location)| {
        format!(
            "{identity}, which {location} names, comes from its own marketplace: TJ neither pins it nor reviews against it, and the client loads it as its own settings say"
        )
    });
    let dropped = selection.dropped().map(|identity| {
        format!(
            "turned off {identity}, which this branch still enables and the default branch no longer does: it stays on only where your own settings enable it"
        )
    });
    let branch = selection
        .origin()
        .zip(selection.unvouched())
        .map(|(origin, unvouched)| {
            let (name, repository) = (origin.name(), origin.repository());
            match unvouched {
                Unvouched::Branch => format!(
                    "only this branch takes the marketplace {name} from {repository}: in Codex none of its plugins' hooks run until the default branch declares it there, and Claude runs them in a folder you trust"
                ),
                Unvouched::NoDefault => format!(
                    "this clone doesn't know its remote's default branch, so TJ can't tell whether that declares the marketplace {name} from {repository}: in Codex none of its plugins' hooks run until it does, and Claude runs them in a folder you trust. `git remote set-head <remote> --auto` records the branch. With several remotes only origin's counts for this, so name the main one that with `git remote rename <remote> origin`"
                ),
            }
        });
    let mut errors = std::io::stderr().lock();
    for note in unread
        .chain(others)
        .chain(personal)
        .chain(dropped)
        .chain(branch)
    {
        writeln!(errors, "{}", note.for_terminal()).context("cannot print a note")?;
    }
    Ok(())
}

/// Print to standard error a note for each selected plugin TJ leaves to the client.
pub(super) fn print_unheld(unheld: &[Unheld]) -> Result<()> {
    let mut errors = std::io::stderr().lock();
    for plugin in unheld {
        writeln!(errors, "{}", plugin.to_string().for_terminal()).context("cannot print a note")?;
    }
    Ok(())
}
