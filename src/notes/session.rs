//! The memory notes of the clone a command runs in, as a launch checks them and TJ's tool saves
//! them.

use std::{
    io::{self, Write as _},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;
use tokio::task::JoinError;

use super::{
    Folder, PrepareError, ReadError,
    claude::{self as memory, NamedError, Own},
};
use crate::{
    domain::note::{Briefing, Checked, service},
    escape::StrExt as _,
    folders::{Folders, UnknownError},
    github::replacements::Replacements,
    processes::signals::{AtomicBoolExt as _, Endings},
    worktree::{GitError, Worktree},
};

/// How long a launch waits for GitHub to say what became of the notes' replacements.
const LIMIT: Duration = Duration::from_secs(10);

/// Where a repository's notes are can't be told.
#[derive(Debug, Error)]
pub enum LocateError {
    /// TJ's state folder isn't known.
    #[error(transparent)]
    State(#[from] UnknownError),
    /// Git couldn't tell the clone's own folder.
    #[error("cannot find where this repository's memory notes go")]
    Clone(#[source] GitError),
}

/// A repository's notes couldn't be made.
#[derive(Debug, Error)]
pub enum ReadyError {
    /// Whether they are made already couldn't be told.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// Git couldn't tell the clone's main worktree.
    #[error(transparent)]
    Git(#[from] GitError),
    /// Claude's profile isn't known.
    #[error(transparent)]
    Profile(#[from] UnknownError),
    /// Claude's settings, which may name its own notes, couldn't be read.
    #[error("cannot look for the memory notes Claude keeps for this repository")]
    Named(#[source] NamedError),
    /// Claude's own couldn't be copied.
    #[error(transparent)]
    Prepare(#[from] PrepareError),
    /// What was copied couldn't be said.
    #[error(transparent)]
    Print(io::Error),
}

/// A repository has no notes to save into.
#[derive(Debug, Error)]
pub enum FolderError {
    /// Where they are can't be told.
    #[error(transparent)]
    Locate(#[from] LocateError),
    /// They couldn't be made.
    #[error("cannot make this repository's memory notes ready")]
    Ready(#[source] ReadyError),
}

/// A session can't be told of its notes.
#[derive(Debug, Error)]
pub enum BriefError {
    /// What is wrong with them couldn't be said.
    #[error(transparent)]
    Print(io::Error),
    /// Checking them ended without an answer.
    #[error(transparent)]
    Check(#[from] JoinError),
}

/// The notes of `worktree`'s clone, or of `directory` outside Git.
fn locate(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<Folder, LocateError> {
    Folder::of(worktree, directory, folders.state()?).map_err(LocateError::Clone)
}

/// Make `notes` where they aren't made yet: a copy of those Claude kept for the repository in its
/// own default folder. Claude's settings are read only then, to say what they name instead.
fn ready(
    notes: &Folder,
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<(), ReadyError> {
    if notes.made()? {
        return Ok(());
    }
    let root = match worktree {
        Some(worktree) => worktree
            .main_root()?
            .unwrap_or_else(|| worktree.root().to_path_buf()),
        None => dunce::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf()),
    };
    let profile = folders.claude()?;
    let named = memory::named(profile).map_err(ReadyError::Named)?;
    let (own, unknown) = match memory::own(profile, &root) {
        Own::Folder(folder) => (Some(folder), false),
        Own::Missing => (None, false),
        Own::Unknown => (None, true),
    };
    // Without the copy, Claude would start on an empty folder and the notes would be missed.
    let Some(copied) = notes.prepare(own.as_deref())? else {
        return Ok(());
    };
    if let Some(own) = own {
        say(&format!(
            "copied {} files of Claude's memory notes from {}, which are unchanged",
            copied.files,
            own.display()
        ))
        .map_err(ReadyError::Print)?;
        for path in copied.left_out {
            say(&format!("did not copy {}", path.display())).map_err(ReadyError::Print)?;
        }
    }
    if unknown {
        say(&format!(
            "copied none of Claude's memory notes: this repository's path is too long to tell \
             its folder in {} from another repository's, so copy any notes you want into {} \
             yourself",
            profile.join("projects").display(),
            notes.notes().display()
        ))
        .map_err(ReadyError::Print)?;
    }
    if let Some(named) = named {
        say(&format!(
            "copied nothing from {named}, which your Claude settings name for its memory notes: \
             move the notes you want from there into {} yourself",
            notes.notes().display()
        ))
        .map_err(ReadyError::Print)?;
    }
    Ok(())
}

/// The notes of `worktree`'s clone, or of `directory` outside Git, made where they weren't, for
/// TJ's tool to save into.
pub fn folder(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<Folder, FolderError> {
    let notes = locate(worktree, directory, folders)?;
    ready(&notes, worktree, directory, folders).map_err(FolderError::Ready)?;
    Ok(notes)
}

/// The notes a session in `directory` starts with, checked first. Nothing that fails here stops
/// the session: TJ says what failed, and the session starts without what couldn't be read. A
/// folder that isn't `admitted`, one you don't trust, gives the session none of its notes' text.
/// `None` when TJ can't tell where the notes are.
pub fn brief(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
    admitted: bool,
    runtime: &tokio::runtime::Runtime,
    endings: &Endings,
) -> Result<Option<Briefing>, BriefError> {
    let notes = match locate(worktree, directory, folders) {
        Ok(notes) => notes,
        Err(error) => {
            say(&format!(
                "this session starts without memory notes: {}",
                error.display_full()
            ))
            .map_err(BriefError::Print)?;
            return Ok(None);
        }
    };
    if !admitted {
        return Ok(Some(notes.briefing(Checked::default())));
    }
    if let Err(error) = ready(&notes, worktree, directory, folders) {
        say(&format!(
            "could not make this repository's memory notes ready, so this session starts without \
             them: {}",
            error.display_full()
        ))
        .map_err(BriefError::Print)?;
        return Ok(Some(notes.briefing(Checked::default())));
    }
    let mut briefing = notes.briefing(check(&notes, runtime, endings)?);
    match notes.index() {
        Ok(index) => briefing.index = index,
        Err(error) => say(&format!(
            "this session starts without the memory notes' index: {}",
            error.display_full()
        ))
        .map_err(BriefError::Print)?,
    }
    for part in briefing.checked.found() {
        say(&part).map_err(BriefError::Print)?;
    }
    Ok(Some(briefing))
}

/// Check `notes` before a session loads them, asking GitHub for at most [`LIMIT`] or until this
/// process is asked to end.
fn check(
    notes: &Folder,
    runtime: &tokio::runtime::Runtime,
    endings: &Endings,
) -> Result<Checked, BriefError> {
    let stop = Arc::new(AtomicBool::new(false));
    let checked = runtime.block_on(async {
        let (notes, stopped) = (notes.clone(), Arc::clone(&stop));
        let mut checking = tokio::task::spawn_blocking(move || {
            service::check(&notes, &Replacements::new(&stopped), Utc::now())
        });
        tokio::select! {
            checked = &mut checking => return checked,
            () = tokio::time::sleep(LIMIT) => {}
            () = endings.flag().until_set() => {}
        }
        stop.store(true, Ordering::SeqCst);
        checking.await
    })?;
    // Every note is still in the notes or the archive, so the session can start.
    match checked {
        Ok(checked) => Ok(checked),
        Err(error) => {
            say(&format!(
                "could not check the memory notes: {}",
                error.display_full()
            ))
            .map_err(BriefError::Print)?;
            Ok(Checked::default())
        }
    }
}

/// Print `text` on standard error, safe for the terminal, whatever a note or a path holds.
fn say(text: &str) -> io::Result<()> {
    writeln!(io::stderr().lock(), "tj: {}", text.for_terminal())
}
