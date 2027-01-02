//! The `selection` command: the plugins a project's sessions load, and the commit the
//! marketplace pins each to.

use std::io::Write;

use anyhow::{Context, Result};
use comfy_table::Table;
use display_full_error::DisplayFullErrorExt as _;
use tj::{
    domain::plugin::Name,
    escape::StrExt,
    project::{pinned::Pinned, skills::Skills},
    worktree::Worktree,
};

use super::{Invocation, TableExt, arguments::GitHubApi};

/// Print the plugins the project of the current folder's worktree selects, each with its pin in
/// the marketplace its settings declare, read from GitHub through `api`, and a note for each
/// plugin left out and for the skills an agent has only by opening them.
pub(super) fn run(invocation: &Invocation, api: &GitHubApi) -> Result<()> {
    let directory = invocation.directory()?;
    // Read from the root, or from the folder itself where Git finds none.
    let worktree = Worktree::discover(directory).ok();
    let directory = worktree.as_ref().map_or(directory, Worktree::root);
    let Pinned {
        selection,
        plugins,
        needed_by,
    } = Pinned::read(directory, &invocation.folders, api.url())?;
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
                    needed_by
                        .get(plugin.name())
                        .into_iter()
                        .flatten()
                        .map(Name::as_str)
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
    writeln!(std::io::stdout().lock(), "{printed}").context("cannot print the selection")?;
    // The pins are what was asked for, so a skill that can't be read only adds a note.
    let notes = match Skills::read(selection, &invocation.folders, api.url()) {
        Ok(skills) => skills.unenforced(),
        Err(error) => vec![format!(
            "can't tell whether each skill says when it loads: {}",
            error.display_full()
        )],
    };
    for note in notes {
        eprintln!("note: {}", note.for_terminal());
    }
    Ok(())
}
