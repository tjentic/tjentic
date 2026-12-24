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

use anyhow::{Context as _, Result};
use chrono::Utc;
use tj::{
    claude::memory::{self, Places},
    domain::note::{Briefing, Checked, service},
    escape::StrExt as _,
    folders::Folders,
    github::replacements::Replacements,
    notes::Folder,
    processes::signals::Endings,
    worktree::Worktree,
};

use super::plugins::AtomicBoolExt as _;

/// How long a launch waits for GitHub to say what became of the notes' replacements.
const LIMIT: Duration = Duration::from_secs(10);

/// The notes of `worktree`'s clone, or of `directory` outside Git.
fn locate(worktree: Option<&Worktree>, directory: &Path, folders: &Folders) -> Result<Folder> {
    Folder::of(worktree, directory, folders.state()?)
        .context("cannot find where this repository's memory notes go")
}

/// Make `notes` where they aren't made yet: a copy of those Claude kept for the repository.
/// Claude's settings are read only then.
fn ready(
    notes: &Folder,
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<()> {
    if notes.made()? {
        return Ok(());
    }
    let launched = dunce::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    let root = match worktree {
        Some(worktree) => worktree
            .main_root()?
            .unwrap_or_else(|| worktree.root().to_path_buf()),
        None => launched.clone(),
    };
    let own = memory::own(Places {
        profile: folders.claude()?,
        state: folders.claude_state()?,
        managed: memory::managed(),
        root: &root,
        folder: &launched,
    })
    .context("cannot look for the memory notes Claude keeps for this repository")?;
    for settings in own.untrusted {
        say(&format!(
            "did not copy notes from the folder {} names, since Claude hasn't recorded that you \
             trust this repository",
            settings.display()
        ))?;
    }
    // Without the copy, Claude would start on an empty folder and the notes would be missed.
    let copied = notes.prepare(own.folder.as_deref())?;
    if let (Some(copied), Some(own)) = (copied, own.folder) {
        say(&format!(
            "copied {} files of Claude's memory notes from {}, which are unchanged",
            copied.files,
            own.display()
        ))?;
        for path in copied.left_out {
            say(&format!("did not copy {}", path.display()))?;
        }
    }
    Ok(())
}

/// The notes of `worktree`'s clone, or of `directory` outside Git, made where they weren't, for
/// TJ's tool to save into.
pub(super) fn folder(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<Folder> {
    let notes = locate(worktree, directory, folders)?;
    ready(&notes, worktree, directory, folders)
        .context("cannot make this repository's memory notes ready")?;
    Ok(notes)
}

/// The notes a session in `directory` starts with, checked first. Nothing that fails here stops
/// the session: TJ says what failed, and the session starts without what couldn't be read. A
/// folder that isn't `admitted`, one you don't trust, gives the session none of its notes' text.
/// `None` when TJ can't tell where the notes are.
pub(super) fn brief(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
    admitted: bool,
    runtime: &tokio::runtime::Runtime,
    endings: &Endings,
) -> Result<Option<Briefing>> {
    let notes = match locate(worktree, directory, folders) {
        Ok(notes) => notes,
        Err(error) => {
            say(&format!(
                "this session starts without memory notes: {error:#}"
            ))?;
            return Ok(None);
        }
    };
    if !admitted {
        return Ok(Some(notes.briefing(Checked::default())));
    }
    if let Err(error) = ready(&notes, worktree, directory, folders) {
        say(&format!(
            "could not make this repository's memory notes ready, so this session starts without \
             them: {error:#}"
        ))?;
        return Ok(Some(notes.briefing(Checked::default())));
    }
    let mut briefing = notes.briefing(check(&notes, runtime, endings)?);
    match notes.index() {
        Ok(index) => briefing.index = index,
        Err(error) => say(&format!(
            "this session starts without the memory notes' index: {:#}",
            anyhow::Error::new(error)
        ))?,
    }
    for part in briefing.checked.found() {
        say(&part)?;
    }
    Ok(Some(briefing))
}

/// Check `notes` before a session loads them, asking GitHub for at most [`LIMIT`] or until this
/// process is asked to end.
fn check(notes: &Folder, runtime: &tokio::runtime::Runtime, endings: &Endings) -> Result<Checked> {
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
                "could not check the memory notes: {:#}",
                anyhow::Error::new(error)
            ))?;
            Ok(Checked::default())
        }
    }
}

/// Print `text` on standard error, safe for the terminal, whatever a note or a path holds.
fn say(text: &str) -> io::Result<()> {
    writeln!(io::stderr().lock(), "tj: {}", text.for_terminal())
}
