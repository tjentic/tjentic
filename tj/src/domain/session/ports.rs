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

    /// The worktrees TJ recorded at `folder`.
    fn checkouts(&mut self, session: Handle, folder: &Path) -> Result<Checkouts, RecordError>;
}

/// A worktree's own Git folder, `.git/worktrees/<id>`, and when it was created. A worktree made
/// again at the same path has a new creation time, though it may reuse the folder's name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identity {
    /// The worktree's own Git folder.
    pub git_dir: PathBuf,
    /// The Git folder of the repository it belongs to, which every worktree of it shares.
    pub common_dir: PathBuf,
    /// When that folder was created, or `None` where the filesystem doesn't say.
    pub created_at: Option<DateTime<Utc>>,
}

impl Identity {
    /// Whether both name the same worktree: the same Git folder, made at the same time when both
    /// know it.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.git_dir == other.git_dir
            && match (self.created_at, other.created_at) {
                (Some(this), Some(that)) => this == that,
                _ => true,
            }
    }
}

/// The worktrees TJ recorded at one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkouts {
    /// Those the session started in, checked branches out in or committed in.
    pub linked: Vec<Identity>,
    /// All of them, whoever used them.
    pub at_the_path: Vec<Identity>,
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
    /// Which worktree it is.
    pub identity: Identity,
}

/// Where a recreated worktree's branch came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Recreation {
    /// The local branch of this name.
    Local(String),
    /// A remote branch, such as `origin/fix/42`, which the new local branch now tracks.
    Remote(String),
    /// Nothing was made: Git still registered the worktree, so its folder was written again from
    /// its own index, on the branch or commit it held when it was deleted.
    Restored,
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
}

/// A worktree could not be made again where Git no longer registers it.
#[derive(Debug, Error)]
pub enum RecreateError {
    /// Git could not make the worktree, or could not answer the questions before it.
    #[error("git could not make the worktree at {}", .folder.display())]
    Git {
        /// The folder to make.
        folder: PathBuf,
        /// Why.
        #[source]
        source: Cause,
    },
    /// Git made the worktree, and then failed, as when a hook refused it: the folder is there.
    #[error("git made the worktree at {} and then failed", .folder.display())]
    Created {
        /// The folder made.
        folder: PathBuf,
        /// What it was made from.
        recreation: Recreation,
        /// Why git failed.
        #[source]
        source: Cause,
    },
    /// The folder is not directly under the repository's `.worktrees` folder.
    #[error(
        "{} is not directly under this repository's .worktrees folder",
        .0.display()
    )]
    NotItsOwn(PathBuf),
    /// The folder that would hold it is not there, as when its drive is not mounted.
    #[error("{} is not there, so the worktree is not made in it", .0.display())]
    NoParent(PathBuf),
    /// There is no branch to recreate the worktree from.
    #[error("neither the local nor a remote branch `{0}` exists")]
    NoBranch(String),
    /// Another registered worktree holds the branch, whether or not its folder is there now.
    #[error("branch `{branch}` is held by the worktree registered at {}", .at.display())]
    CheckedOut {
        /// The branch.
        branch: String,
        /// The worktree registered as holding it.
        at: PathBuf,
    },
    /// Remotes more than one have the branch, and none is `origin`.
    #[error("branch `{0}` is on several remotes and none is origin")]
    Ambiguous(String),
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

/// The repository whose sessions are reopened, as Git sees its worktrees.
pub trait Worktrees {
    /// Whether `folder` belongs to this repository, by its registered worktrees.
    fn contains(&self, folder: &Path) -> bool;

    /// What is at `folder`.
    fn inspect(&self, folder: &Path) -> Result<Folder, InspectError>;

    /// Whether a folder is there.
    fn is_dir(&self, folder: &Path) -> bool;

    /// Write a deleted folder of a worktree Git still registers again, from the worktree's own
    /// index and where its registration says it is, keeping its branch or detached `HEAD` and any
    /// rebase state. `None` when Git registers no worktree there, and nothing was done. The
    /// registration is never changed, and a folder this made and could not finish is removed.
    fn restore(&self, folder: &Path) -> Result<Option<Recreation>, RestoreError>;

    /// Whether `common_dir` is the Git folder of this repository.
    fn is_common_dir(&self, common_dir: &Path) -> bool;

    /// Make `folder`, which Git no longer registers, a worktree again, on `branch`, which must
    /// exist locally or on a remote. A local branch is used as it is and never moved. Only a
    /// folder directly under the repository's `.worktrees` folder is made, and Git refuses a
    /// branch that any worktree holds.
    fn recreate(&self, folder: &Path, branch: &str) -> Result<Recreation, RecreateError>;

    /// The checkout of the repository that holds `folder`, even a folder that is gone, or `None`
    /// when no folder above it is in a repository.
    fn repository_of(&self, folder: &Path) -> Option<PathBuf>;
}

/// The terminal window cannot be driven, so no tab is opened.
#[derive(Debug, Error)]
pub enum CheckError {
    /// TJ is not running in a terminal it can open tabs in.
    #[error("not running in a Kitty window: {0}")]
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
    /// TJ is not running in a terminal it can open tabs in.
    #[error("not running in a Kitty window: {0}")]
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
