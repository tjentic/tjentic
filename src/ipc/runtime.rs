//! The background runtime of one state folder, as the commands that need it reach it.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use display_full_error::DisplayFullErrorExt as _;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use thiserror::Error;
use tokio::time::timeout;

use super::{
    endpoint::{Endpoint, LocateError},
    link::{ConnectError, Connector, Link},
};
use crate::{
    folders::PathExt as _,
    sqlite::{OpenError, Store},
    update::{
        outdated::Outdated,
        program::{self, UnknownError},
    },
};

/// How long the runtime keeps the computer awake after work that asked it to: enough for the
/// session that waited for the work to start its next turn, and take a hold of its own.
pub const LINGER: Duration = Duration::from_secs(15);

/// The background runtime of one state folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Runtime {
    state: PathBuf,
}

/// The state folder has no path every process names it by.
#[derive(Debug, Error)]
pub enum StateError {
    /// It couldn't be created.
    #[error("cannot create the state folder {}", .state.display())]
    Create {
        /// The folder.
        state: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Its path couldn't be resolved.
    #[error("cannot resolve the state folder {}", .state.display())]
    Resolve {
        /// The folder.
        state: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// Where the runtime listens can't be told.
#[derive(Debug, Error)]
pub enum EndpointError {
    /// The state folder it is for has no path.
    #[error(transparent)]
    State(#[from] StateError),
    /// The system didn't say who runs this process.
    #[error("cannot tell which user tj runs as")]
    User,
    /// Its folder can't be used.
    #[error(transparent)]
    Locate(#[from] LocateError),
}

/// What reaches the runtime, or starts it, can't be made.
#[derive(Debug, Error)]
pub enum ConnectorError {
    /// The program that would start it isn't known.
    #[error(transparent)]
    Program(#[from] UnknownError),
    /// Where it runs isn't known.
    #[error(transparent)]
    State(#[from] StateError),
    /// Where it listens isn't known.
    #[error(transparent)]
    Endpoint(#[from] EndpointError),
}

/// The runtime couldn't be reached.
#[derive(Debug, Error)]
pub enum EnsureError {
    /// This process can't wait for it.
    #[error(transparent)]
    Tokio(#[from] TokioError),
    /// What reaches it couldn't be made.
    #[error(transparent)]
    Connector(#[from] ConnectorError),
    /// None answered.
    #[error(transparent)]
    Connect(#[from] ConnectError),
}

/// Tokio couldn't be started.
#[derive(Debug, Error)]
#[error("cannot start tokio")]
pub struct TokioError(#[source] io::Error);

/// A single-threaded tokio runtime for one command.
pub fn tokio() -> Result<tokio::runtime::Runtime, TokioError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(TokioError)
}

/// The user this process runs as: a user number on Unix, a security identifier on Windows.
fn current_user() -> Option<sysinfo::Uid> {
    let pid = sysinfo::get_current_pid().ok()?;
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        false,
        ProcessRefreshKind::nothing().with_user(UpdateKind::Always),
    );
    system.process(pid)?.user_id().cloned()
}

impl Runtime {
    /// The runtime of the state folder `state`.
    pub fn of(state: &Path) -> Self {
        Self {
            state: state.to_path_buf(),
        }
    }

    /// The state folder as every process names it, so the same folder always keys the same
    /// runtime. A fresh one is created first, since only an existing folder resolves.
    pub fn canonical_state(&self) -> Result<PathBuf, StateError> {
        self.state
            .create_private()
            .map_err(|source| StateError::Create {
                state: self.state.clone(),
                source,
            })?;
        std::fs::canonicalize(&self.state).map_err(|source| self.unresolved(source))
    }

    /// The state folder's path couldn't be resolved, for this reason.
    fn unresolved(&self, source: io::Error) -> StateError {
        StateError::Resolve {
            state: self.state.clone(),
            source,
        }
    }

    /// The endpoint of this state folder's runtime, from this process's environment:
    /// `XDG_RUNTIME_DIR`, the temporary folder and the user it runs as.
    pub fn endpoint(&self) -> Result<Endpoint, EndpointError> {
        let state = self.canonical_state()?;
        let user = current_user().ok_or(EndpointError::User)?;
        #[cfg(unix)]
        let endpoint = {
            let runtime = std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|folder| !folder.is_empty())
                .map(PathBuf::from);
            Endpoint::locate(runtime.as_deref(), &std::env::temp_dir(), *user, &state)?
        };
        #[cfg(windows)]
        let endpoint = Endpoint::locate(&user.to_string(), &state)?;
        Ok(endpoint)
    }

    /// What connects a session to this state folder's runtime, starting one when none answers.
    pub fn connector(&self) -> Result<Connector, ConnectorError> {
        let program = program::installed()?;
        // The runtime finds the same state folder from the environment it inherits, and runs
        // in it, given absolute but not canonical.
        let state = std::path::absolute(&self.state).map_err(|source| self.unresolved(source))?;
        let arguments: Vec<OsString> = vec!["runtime".into()];
        let endpoint = self.endpoint()?;
        Ok(Connector::new(endpoint, program, arguments, state))
    }

    /// Connect to this state folder's runtime, starting one when none answers, and check that it
    /// speaks this build's protocol. A runtime whose program was replaced retires first.
    pub fn ensure(&self) -> Result<(), EnsureError> {
        let link: Link = tokio()?.block_on(self.connector()?.connect(None))?;
        drop(link);
        Ok(())
    }

    /// Have the runtime keep the computer awake a little longer, before this process lets go of
    /// its own hold. Where it can't, the work goes on, and the computer may sleep.
    pub fn linger(&self) {
        let _: Option<()> = tokio().ok().and_then(|runtime| {
            runtime.block_on(async {
                let connector = self.connector().ok()?;
                let asked = async { connector.connect(None).await.ok()?.linger().await.ok() };
                timeout(LINGER, asked).await.ok()?
            })
        });
    }

    /// Reach the runtime for a command that needs nothing of it, so it polls no wait for this.
    fn greet(&self) -> Result<(), EnsureError> {
        tokio()?.block_on(self.connector()?.quietly().connect(None))?;
        Ok(())
    }

    /// Open this state folder's store, as every command that uses it does, and then reach the
    /// runtime, so an older build's retires or is ended. The store comes first, since updating it
    /// from an earlier build's may take longer than a session waits for its runtime. The command
    /// that updated it starts the new runtime, so waits are still polled, and names the sessions to
    /// restart. With no socket no runtime runs, and one is started only for waits, which a `tj`
    /// stopped as it updated the store leaves with nothing polling them. A runtime that can't be
    /// reached doesn't stop a command that needs none.
    pub fn store(&self) -> Result<Store, OpenError> {
        let mut store = Store::open(&self.state)?;
        Outdated::announce(&mut store);
        let reached = self
            .endpoint()
            .map_err(|error| EnsureError::Connector(error.into()))
            .and_then(|endpoint| {
                if store.was_updated() {
                    self.ensure()
                } else if endpoint.socket().as_path().exists() || endpoint.recorded().is_some() {
                    self.greet()
                } else if store.waits().is_ok_and(|waits| !waits.is_empty()) {
                    self.ensure()
                } else {
                    Ok(())
                }
            });
        if let Err(error) = reached {
            eprintln!(
                "tj: cannot reach TJ's background runtime: {}",
                error.display_full()
            );
        }
        Ok(store)
    }
}
