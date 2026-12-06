//! The `selection` command: the plugins a project's sessions load, and the commit the
//! marketplace pins each to.

use std::{io::Write, path::PathBuf};

use anyhow::{Context, Result};
use clap::Args;
use comfy_table::Table;
use tj_listener::{escape::StrExt, marketplace, project::selection::Checkout, worktree::Worktree};

use super::TableExt;

#[derive(Args)]
pub(super) struct Selection {
    /// A directory in the project's Git worktree [default: the current directory]
    #[arg(long)]
    directory: Option<PathBuf>,
    /// A folder holding a copy of the tjentic/marketplace repository
    #[arg(long)]
    marketplace: PathBuf,
}

impl Selection {
    pub(super) fn run(&self) -> Result<()> {
        let directory = match &self.directory {
            Some(directory) => directory.clone(),
            None => std::env::current_dir().context("cannot read the current directory")?,
        };
        let worktree = Worktree::discover(&directory)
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
        let personal = selection.personal().map(|(identity, location)| {
            format!(
                "{identity}, which {location} names, comes from its own marketplace: the client loads it, and TJ neither pins it nor reviews against it"
            )
        });
        for note in unread.chain(left_out).chain(personal) {
            writeln!(std::io::stderr().lock(), "{}", note.for_terminal())
                .context("cannot print a note")?;
        }
        let marketplace = marketplace::Folder::new(&self.marketplace).read()?;
        let plugins = marketplace.resolve(&selection)?;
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
}
