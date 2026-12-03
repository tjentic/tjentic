use std::{
    error::Error,
    path::{Path, PathBuf},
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
    /// A worktree of the repository, holding this branch, or no branch when `HEAD` is detached.
    Worktree(Option<String>),
    /// Something else is there: a folder that is not a worktree of the repository.
    Other,
}

/// Where a recreated worktree's branch came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Recreation {
    /// The local branch of this name.
    Local(String),
    /// A remote branch, such as `origin/fix/42`, which the new local branch now tracks.
    Remote(String),
}

/// The repository's worktrees could not be read or recreated.
#[derive(Debug, Error)]
pub enum WorktreeError {
    /// Git could not answer.
    #[error("git could not read the worktree at {}", .folder.display())]
    Git {
        /// The folder asked about.
        folder: PathBuf,
        /// Why.
        #[source]
        source: Cause,
    },
    /// There is no branch to recreate the worktree from.
    #[error("neither the local nor a remote branch `{0}` exists")]
    NoBranch(String),
    /// The branch is checked out in a worktree that exists.
    #[error("branch `{branch}` is checked out in {}", .at.display())]
    CheckedOut {
        /// The branch.
        branch: String,
        /// The worktree holding it.
        at: PathBuf,
    },
    /// Remotes more than one have the branch, and none is `origin`.
    #[error("branch `{0}` is on several remotes and none is origin")]
    Ambiguous(String),
}

/// The repository whose sessions are reopened, as Git sees its worktrees.
pub trait Worktrees {
    /// Whether `folder` belongs to this repository, by its registered worktrees.
    fn contains(&self, folder: &Path) -> bool;

    /// What is at `folder`.
    fn inspect(&self, folder: &Path) -> Result<Folder, WorktreeError>;

    /// Make `folder` a worktree again, on `branch`, which must exist locally or on a remote. A
    /// local branch is used as it is and never moved.
    fn recreate(&self, folder: &Path, branch: &str) -> Result<Recreation, WorktreeError>;

    /// The checkout of the repository that holds `folder`, even a folder that is gone, or `None`
    /// when no folder above it is in a repository.
    fn repository_of(&self, folder: &Path) -> Option<PathBuf>;
}

/// A tab could not be opened.
#[derive(Debug, Error)]
pub enum TabError {
    /// TJ is not running in a terminal it can open tabs in.
    #[error("not running in a Kitty window: {0}")]
    NoTerminal(String),
    /// The window TJ runs in is not one the terminal lists.
    #[error("Kitty lists no window {window}")]
    WindowGone {
        /// The window `KITTY_WINDOW_ID` names.
        window: u32,
    },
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
    fn check(&self) -> Result<(), TabError>;

    /// Open a tab and return without waiting for what runs in it.
    fn open(&self, opening: &Opening) -> Result<(), TabError>;
}
