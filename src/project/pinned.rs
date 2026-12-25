//! The plugins a project's sessions load, each at the commit the marketplace pins it to.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use thiserror::Error;
use url::Url;

use super::selection::{self, Checkout};
use crate::{
    domain::plugin::{Plugin, ResolveError, Selection},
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
    /// tommystandards marketplace on GitHub, read through `api` where a development build is
    /// given one. Prints a note for each plugin left out, and one when GitHub couldn't be asked.
    pub fn read(directory: &Path, folders: &Folders, api: Option<&Url>) -> Result<Self, ReadError> {
        let worktree = Worktree::discover(directory).map_err(|source| ReadError::Worktree {
            directory: directory.to_path_buf(),
            source,
        })?;
        let selection = Checkout::new(worktree).selection()?;
        note(&selection, &mut |line| {
            writeln!(io::stderr().lock(), "{}", line.for_terminal())
        })?;
        // A project that selects nothing needs no pins, so it needs no marketplace either.
        if selection.is_empty() {
            return Ok(Self {
                selection,
                plugins: Vec::new(),
            });
        }
        // `tj selection` handles no Ctrl-C, so the terminal's ends it at once.
        let upstream = Upstream::new(api, &selection, &Arc::new(AtomicBool::new(false)))?;
        let reading = upstream::pins(folders.state()?, &upstream)?;
        if let Some(stale) = &reading.stale {
            writeln!(
                std::io::stderr().lock(),
                "{}",
                format!(
                    "used the tommystandards marketplace at {}, as TJ last read it: {stale}",
                    reading.commit.as_str()
                )
                .for_terminal()
            )
            .map_err(PrintError)?;
        }
        let plugins = reading
            .marketplace
            .resolve(&selection)?
            .into_iter()
            .cloned()
            .collect();
        Ok(Self { selection, plugins })
    }
}

/// Tell `say`, a line each, of the settings files of `selection` that couldn't be read and the
/// plugins it left out or doesn't pin, so whoever starts a session sees why it lacks them.
pub fn note(
    selection: &Selection,
    say: &mut dyn FnMut(&str) -> io::Result<()>,
) -> Result<(), PrintError> {
    let unread = selection.unread().iter().map(|location| {
        format!(
            "could not read {location}, where this branch left the default branch: it counts as enabling nothing there"
        )
    });
    let left_out = selection.replaced().map(|(identity, location)| {
        format!(
            "left out {identity}, which {location} enables: the tommystandards marketplace replaced its marketplace"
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
    for note in unread.chain(left_out).chain(others).chain(personal) {
        say(&note).map_err(PrintError)?;
    }
    Ok(())
}
