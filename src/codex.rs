//! Codex, as TJ starts it: the program on `PATH`, the settings that make it load TJ's plugins
//! and tools, its app-server's calls, and the thread a launch started.

/// Which thread a new launch started.
pub mod binding;
/// The developer instructions TJ gives a thread.
pub mod instructions;
/// A `codex app-server` TJ talks to.
pub mod server;
/// The `-c` settings TJ passes.
pub mod settings;
/// Which folders Codex's own settings trust.
pub mod trust;
/// The app-server calls TJ makes, written by hand.
pub mod wire;

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

use thiserror::Error;

use crate::{ipc::link::VariableNameExt as _, worktree::REPOSITORY_VARIABLES};

/// Codex isn't on `PATH`.
#[derive(Debug, Error)]
#[error("Install the native Codex CLI and put it on PATH")]
pub struct MissingError(#[source] which::Error);

/// The Codex program on `PATH`, run by its resolved path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program(PathBuf);

impl Program {
    /// The program `codex`, or `codex.exe` on Windows, which runs without a shell where npm's
    /// `codex.cmd` wouldn't, first on `PATH`.
    pub fn find() -> Result<Self, MissingError> {
        let name = if cfg!(windows) { "codex.exe" } else { "codex" };
        let found = which::which(name).map_err(MissingError)?;
        Ok(Self(std::fs::canonicalize(&found).unwrap_or(found)))
    }

    /// The program at `path`.
    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A command running it with this process's environment, but without a parent session's
    /// variables, so it carries only its own, nor a hook's that would point Git at another
    /// repository than its folder's.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.0);
        for (name, _) in std::env::vars_os() {
            if name.belongs_to_one_session() {
                command.env_remove(name);
            }
        }
        for name in REPOSITORY_VARIABLES {
            command.env_remove(OsStr::new(name));
        }
        command
    }
}
