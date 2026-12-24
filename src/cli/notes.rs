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
    claude::memory,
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

/// The notes of `worktree`'s clone, or of `directory` outside Git. The first time, they are a
/// copy of those Claude kept for the repository.
pub(super) fn folder(
    worktree: Option<&Worktree>,
    directory: &Path,
    folders: &Folders,
) -> Result<Folder> {
    let notes = Folder::of(worktree, directory, folders.state()?)
        .context("cannot find where this repository's memory notes go")?;
    let root = match worktree {
        Some(worktree) => worktree
            .main_root()?
            .unwrap_or_else(|| worktree.root().to_path_buf()),
        None => dunce::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf()),
    };
    let own = memory::own(folders.claude()?, &root)
        .context("cannot look for the memory notes Claude keeps for this repository")?;
    // Without the copy, Claude would start on an empty folder and the notes would be missed.
    let copied = notes
        .prepare(own.as_deref())
        .context("cannot make this repository's memory notes ready")?;
    if let (Some(copied), Some(own)) = (copied, own) {
        let mut stderr = io::stderr().lock();
        writeln!(
            stderr,
            "tj: copied {} files of Claude's memory notes from {}, which are unchanged",
            copied.files,
            own.display()
        )?;
        for path in copied.left_out {
            writeln!(stderr, "tj: did not copy {}", path.display())?;
        }
    }
    Ok(notes)
}

/// Check `notes` before a session loads them, asking GitHub for at most [`LIMIT`] or until this
/// process is asked to end, and say on standard error what moved and what needs attention.
pub(super) fn brief(
    notes: &Folder,
    runtime: &tokio::runtime::Runtime,
    endings: &Endings,
) -> Result<Briefing> {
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
    let mut stderr = io::stderr().lock();
    // Every note is still in the notes or the archive, so the session can start.
    let checked = match checked {
        Ok(checked) => checked,
        Err(error) => {
            writeln!(
                stderr,
                "tj: could not check the memory notes: {:#}",
                anyhow::Error::new(error)
            )?;
            Checked::default()
        }
    };
    let briefing = notes.briefing(checked)?;
    for part in briefing.checked.found() {
        writeln!(stderr, "tj: {}", part.for_terminal())?;
    }
    Ok(briefing)
}
