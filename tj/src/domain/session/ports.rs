use std::{
    error::Error,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Boot, Handle, Launch, Session};

/// What an adapter met, kept as an error's source so its own explanation survives.
pub type Cause = Box<dyn Error + Send + Sync>;

/// The process table could not be read, so liveness is unknown; it never means "stopped".
#[derive(Debug, Error)]
#[error("cannot read the process table")]
pub struct ProcessTableError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Reads the operating system's process table.
pub trait Processes {
    /// When the process with this PID started, or `None` when no such process runs.
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError>;

    /// The boot the process with this PID started in, and when after it: `None` when no such
    /// process runs, or on a system that doesn't report them. Only Linux does.
    fn boot(&self, _pid: u32) -> Result<Option<Boot>, ProcessTableError> {
        Ok(None)
    }
}

/// A recorded fact could not be read, so the session's state is unknown.
#[derive(Debug, Error)]
#[error("cannot read the recorded sessions")]
pub struct RecordError(#[source] pub Cause);

/// What TJ recorded about sessions and their launches.
pub trait Records {
    /// Every recorded session.
    fn sessions(&mut self) -> Result<Vec<Session>, RecordError>;

    /// The launches that bound a session, newest first.
    fn launches(&mut self, session: Handle) -> Result<Vec<Launch>, RecordError>;

    /// The branches TJ saw a session check out in the checkout at `folder`, newest first.
    fn branches(&mut self, session: Handle, folder: &Path) -> Result<Vec<String>, RecordError>;
}

/// What Git says about the folder a session ran in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Folder {
    /// Nothing is there.
    Missing,
    /// A worktree of the repository.
    Worktree(Checkout),
    /// Something else is there: a folder that is not a worktree of the repository.
    Other,
}

/// A worktree of the repository, as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Checkout {
    /// The branch it holds, or `None` when `HEAD` is detached.
    pub branch: Option<String>,
}

/// What became of a missing folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Restoration {
    /// Git still registered the worktree, so its folder was written again from its own index, on
    /// the branch or commit it held when it was deleted.
    Restored,
    /// Git no longer registers a worktree there, so nothing was done.
    Forgotten,
}

/// What is at a folder could not be read.
#[derive(Debug, Error)]
#[error("git could not read the worktree at {}", .folder.display())]
pub struct InspectError {
    /// The folder asked about.
    pub folder: PathBuf,
    /// Why.
    #[source]
    pub source: Cause,
}

/// `path` as a shell reads it as one word, for a command a person is told to run. A Windows
/// path holds no double quote, and its backslashes are not escapes.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        return format!("\"{text}\"");
    }
    match shlex::try_quote(&text) {
        Ok(quoted) => quoted.into_owned(),
        Err(_) => text.clone().into_owned(),
    }
}

/// A worktree's folder could not be written again where Git still registers it.
#[derive(Debug, Error)]
pub enum RestoreError {
    /// Git, or the files, could not do a step, or answer the questions before it.
    #[error("the worktree at {} could not be written again", .folder.display())]
    Git {
        /// The folder to write.
        folder: PathBuf,
        /// Why.
        #[source]
        source: Cause,
    },
    /// The folder's registration is locked, so Git keeps it.
    #[error("the worktree registered at {} is locked", .0.display())]
    Locked(PathBuf),
    /// The registered worktree was in the middle of a merge or rebase: its index holds unmerged
    /// entries, which a folder written from it would not show.
    #[error(
        "the worktree registered at {} was in the middle of a merge or rebase",
        .0.display()
    )]
    Unmerged(PathBuf),
    /// The folder that would hold it is not there, as when its drive is not mounted.
    #[error("{} is not there, so the worktree is not written into it", .0.display())]
    NoParent(PathBuf),
    /// The worktree was moved by hand, and Git still registers it at its old path.
    #[error("it was moved to {}: run `git worktree repair {}`", .0.display(), quoted(.0))]
    Moved(PathBuf),
}

/// A host's saved conversations could not be read.
#[derive(Debug, Error)]
#[error("cannot read the host's saved conversations")]
pub struct ConversationError(#[source] pub Cause);

/// The conversations the hosts hold, which a session can only be resumed from, and whether a
/// host process has one open.
pub trait Conversations {
    /// Whether the host still has the session's conversation, with at least one turn in it: the
    /// transcript for Claude, and the rollout of the recorded thread for Codex.
    fn is_resumable(&mut self, session: Handle) -> Result<bool, ConversationError>;

    /// Whether a process outside TJ has the session open, as `sessions open` refuses.
    fn is_open_outside_tj(&mut self, session: Handle) -> Result<bool, ConversationError>;
}

/// A repository's worktrees as Git sees them, or the folders no repository holds.
pub trait Worktrees {
    /// Whether `folder` belongs to this repository: one that is there, when its Git folder is
    /// this one's, and one that is gone, when Git registered a worktree there or it was in a folder
    /// TJ places worktrees in.
    fn contains(&self, folder: &Path) -> bool;

    /// What is at `folder`.
    fn inspect(&self, folder: &Path) -> Result<Folder, InspectError>;

    /// Whether a folder is there.
    fn is_dir(&self, folder: &Path) -> bool;

    /// Write a deleted folder of a worktree Git still registers again, from the worktree's own
    /// index and where its registration says it is, keeping its branch or detached `HEAD` and any
    /// rebase state. `Forgotten` when Git registers no worktree there, and nothing was done. The
    /// registration is never changed, and a folder this made and could not finish is removed.
    fn restore(&self, folder: &Path) -> Result<Restoration, RestoreError>;

    /// The Git folder every worktree of the repository shares, which tells repositories apart, or
    /// `None` for the folders no repository holds.
    fn key(&self) -> Option<PathBuf>;

    /// A checkout of the repository, which names it, or `None` for the folders no repository holds.
    fn checkout(&self) -> Option<PathBuf>;

    /// Whether a checkout of the repository, whichever worktree Git registers, is `directory` or
    /// lies below it.
    fn has_checkout_under(&self, directory: &Path) -> bool;
}

/// Another `tj recover` holds the repository, or its lock could not be taken.
#[derive(Debug, Error)]
pub enum LockError {
    /// Another run holds it, and wrote its process ID in the lock when it took it.
    #[error(
        "another `tj recover`{} is running for this repository",
        .0.map_or_else(String::new, |pid| format!(" (pid {pid})"))
    )]
    Busy(Option<u32>),
    /// The lock file could not be opened or locked.
    #[error("cannot lock the repository for `tj recover`")]
    Io(#[source] Cause),
}

/// The repositories sessions ran in, which `tj recover` handles one at a time.
pub trait Repositories {
    /// What holds a folder: a repository's worktrees, or no repository.
    type Place: Worktrees;
    /// A repository's lock, held until it is dropped.
    type Lock;

    /// The place that holds `folder`, even when it is gone, as far as the layout TJ places
    /// worktrees in says: the repository of the checkout the folder is in, or no repository.
    fn holding(&self, folder: &Path) -> Self::Place;

    /// Take the place's lock for one `tj recover` at a time, which two runs would otherwise share
    /// the folders they write, and the sessions they open. The folders no repository holds share
    /// one lock.
    fn lock(&self, place: &Self::Place) -> Result<Self::Lock, LockError>;

    /// Whether `folder` is `directory` or lies below it, as the folders really are.
    fn is_under(&self, folder: &Path, directory: &Path) -> bool;
}

/// The terminal window cannot be driven, so no tab is opened.
#[derive(Debug, Error)]
pub enum CheckError {
    /// TJ is not in a Kitty window it can use.
    #[error("TJ is not in a Kitty window it can use: {0}")]
    NoTerminal(String),
    /// The window TJ runs in is not one the terminal lists.
    #[error("Kitty lists no window {window}")]
    WindowGone {
        /// The window `KITTY_WINDOW_ID` names.
        window: u32,
    },
    /// Kitty could not be reached, or did not list its windows.
    #[error("cannot reach Kitty")]
    Unreachable(#[source] Cause),
}

/// A tab could not be opened.
#[derive(Debug, Error)]
pub enum OpenError {
    /// TJ is not in a Kitty window it can use.
    #[error("TJ is not in a Kitty window it can use: {0}")]
    NoTerminal(String),
    /// The terminal refused or failed to open the tab.
    #[error("Kitty could not open the tab")]
    Launch(#[source] Cause),
}

/// A tab to open in the terminal's window, running TJ's command for one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    /// Where the tab starts.
    pub folder: PathBuf,
    /// The tab's title.
    pub title: String,
    /// The session the tab reopens, which the tab records as a variable.
    pub session: Handle,
    /// The program and its arguments.
    pub command: Vec<String>,
}

/// The terminal window TJ runs in.
pub trait Tabs {
    /// Check that the window can be driven, before anything opens.
    fn check(&self) -> Result<(), CheckError>;

    /// Open a tab and return without waiting for what runs in it.
    fn open(&self, opening: &Opening) -> Result<(), OpenError>;
}

/// Time passing, for what waits for something to happen.
pub trait Clock {
    /// The time now.
    fn now(&self) -> Instant;

    /// Wait for `time`.
    fn sleep(&self, time: Duration);
}
