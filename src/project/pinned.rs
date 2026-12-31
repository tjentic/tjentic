//! The plugins a project's sessions load, each at the commit the marketplace pins it to.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use thiserror::Error;
use url::Url;

use super::selection::{self, Checkout};
use crate::{
    domain::plugin::{Name, Plugin, ResolveError, Resolved, Selection, Unpinned, Unvouched},
    escape::StrExt as _,
    folders::{Folders, UnknownError},
    plugins::upstream::{self, AddressError, Upstream},
    worktree::{DiscoverError, Worktree},
};

/// The plugins a project selects and everything each needs, with their pins.
#[derive(Debug)]
pub struct Pinned {
    /// What the project selects.
    pub selection: Selection,
    /// Each plugin a session loads, in name order; none when the project selects none.
    pub plugins: Vec<Plugin>,
    /// Which plugins, pinned or not, need each one that any of them needs.
    pub needed_by: BTreeMap<Name, BTreeSet<Name>>,
}

/// A note couldn't be printed.
#[derive(Debug, Error)]
#[error("cannot print a note")]
pub struct PrintError(#[source] io::Error);

/// A project's plugins and their pins couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The folder is in no Git worktree, which a project is.
    #[error("{} selects no plugins", .directory.display())]
    Worktree {
        /// The folder.
        directory: PathBuf,
        /// Why.
        source: DiscoverError,
    },
    /// What it selects couldn't be read.
    #[error(transparent)]
    Selection(#[from] selection::ReadError),
    /// A note couldn't be printed.
    #[error(transparent)]
    Print(#[from] PrintError),
    /// GitHub can't be read at the address given.
    #[error(transparent)]
    Address(#[from] AddressError),
    /// TJ's state folder, which keeps the pins read last, isn't known.
    #[error(transparent)]
    State(#[from] UnknownError),
    /// The pins couldn't be read.
    #[error(transparent)]
    Pins(#[from] upstream::ReadError),
    /// The marketplace doesn't pin all of them.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
}

impl Pinned {
    /// The plugins the project of the worktree at `directory` selects, each with its pin in the
    /// marketplace its settings declare, read from GitHub through `api` where a development build
    /// is given one. Prints a note for each plugin left out, and one when GitHub couldn't be
    /// asked.
    pub fn read(directory: &Path, folders: &Folders, api: Option<&Url>) -> Result<Self, ReadError> {
        let worktree = Worktree::discover(directory).map_err(|source| ReadError::Worktree {
            directory: directory.to_path_buf(),
            source,
        })?;
        let selection = Checkout::new(worktree).selection()?;
        print_notes(&selection)?;
        // A project that selects nothing needs no pins, so it needs no marketplace either.
        let Some(origin) = selection.marketplace() else {
            return Ok(Self {
                selection,
                plugins: Vec::new(),
                needed_by: BTreeMap::new(),
            });
        };
        // `tj selection` handles no Ctrl-C, so the terminal's ends it at once.
        let upstream = Upstream::new(api, &selection, &Arc::new(AtomicBool::new(false)))?;
        let reading = upstream::pins(folders.state()?, &upstream, origin)?;
        if let Some(stale) = &reading.stale {
            writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "used the {} marketplace at {}, as TJ last read it: {stale}",
                    origin.name(),
                    reading.commit.as_str()
                )
                .for_terminal()
            )
            .map_err(PrintError)?;
        }
        let Resolved {
            plugins,
            unpinned,
            needed_by,
        } = reading.marketplace.resolve(&selection)?;
        print_unpinned(Some(origin.name()), &unpinned)?;
        let plugins = plugins.into_iter().cloned().collect();
        Ok(Self {
            selection,
            plugins,
            needed_by,
        })
    }
}

/// Print to standard error a note for each settings file of `selection` that couldn't be read
/// and each plugin it left out or doesn't pin, so whoever starts a session sees why it lacks
/// them.
pub fn print_notes(selection: &Selection) -> Result<(), PrintError> {
    let unread = selection.unread().iter().map(|location| {
        format!(
            "could not read {location}, where this branch left the default branch: it counts as holding nothing there"
        )
    });
    let pinned = match selection.marketplace() {
        Some(origin) => format!(
            "TJ pins one marketplace per session, {} here",
            origin.name()
        ),
        None => "TJ pins only a marketplace declared on GitHub, with no `path` of its own, under extraKnownMarketplaces in .claude/settings.json or in the clone's own tjentic/config.toml".to_owned(),
    };
    let others = selection.others().map(|(identity, location)| {
        format!("left out {identity}, which {location} enables: {pinned}")
    });
    let unnamed = selection.unnamed().map(|(identity, location)| {
        format!(
            "TJ can't pin {identity}, which {location} enables, since it can't hold a plugin of that name: the client loads it as its own settings say"
        )
    });
    let personal = selection.personal().map(|(identity, location)| {
        format!(
            "TJ neither pins {identity}, which {location} names, nor reviews against it: the client loads it as its own settings say"
        )
    });
    let unvouched = selection
        .marketplace()
        .zip(selection.unvouched())
        .map(|(origin, unvouched)| {
            let (name, repository) = (origin.name(), origin.repository());
            match unvouched {
                Unvouched::Branch => format!(
                    "only this branch takes the marketplace {name} from {repository}: Codex runs none of its plugins' hooks until the default branch declares it there, and Claude runs them in a folder you trust"
                ),
                Unvouched::NoDefault => format!(
                    "TJ can't tell whether the default branch declares the marketplace {name} from {repository}, since this clone records no default branch of a remote called origin: Codex runs none of its plugins' hooks, and Claude runs them in a folder you trust. For Codex to run them, record the branch with `git remote set-head origin --auto` where there is such a remote, make the first commit where there is none, or declare the marketplace in the clone's own tjentic/config.toml"
                ),
            }
        });
    let mut errors = std::io::stderr().lock();
    for note in unread
        .chain(unnamed)
        .chain(others)
        .chain(personal)
        .chain(unvouched)
    {
        writeln!(errors, "{}", note.for_terminal()).map_err(PrintError)?;
    }
    Ok(())
}

/// Print to standard error a note for each of `unpinned`, the plugins of
/// `marketplace` that TJ leaves to the client.
pub fn print_unpinned(
    marketplace: Option<&str>,
    unpinned: &BTreeMap<Name, Unpinned>,
) -> Result<(), PrintError> {
    let marketplace = marketplace.unwrap_or_default();
    let mut errors = io::stderr().lock();
    for (plugin, reason) in unpinned {
        let note = format!(
            "TJ can't pin {plugin}@{marketplace}, since {reason}: the client loads it as its own settings say"
        );
        writeln!(errors, "{}", note.for_terminal()).map_err(PrintError)?;
    }
    Ok(())
}
