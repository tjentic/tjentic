//! Codex's part.

use std::{path::Path, process::ExitCode};

use newtype_uuid::TypedUuid;
use serde::Deserialize;
use serde_json::{Map, Value};
use thiserror::Error;
use uuid::Uuid;

use super::{
    AGENT, FindError, KNOWN, PROFILE, Program, binding, driver::Driver, screens::Open,
    server::Server, watch::Queue,
};
use crate::{
    agents::{
        notices::Transport,
        part::{Cause, From, Part},
        prepare::{self, OpenError, Opening},
    },
    domain::{
        agent::{Known, NativeId},
        session::{Caller, Handle, Launch},
    },
    folders::Folders,
    history::{
        History, ProfileError, Screens,
        codex::{AppServer, ServerError},
    },
    plugins,
    project::selection::SettingsFile,
    update::program,
};

/// Codex, as TJ drives it.
pub struct Codex;

/// What Codex says of its session in a tool call's `_meta`.
#[derive(Deserialize)]
struct Meta {
    #[serde(rename = "threadId")]
    thread: Option<Uuid>,
}

/// A tool call's thread can't be read.
#[derive(Debug, Error)]
#[error("Codex's thread ID isn't a UUID")]
struct ThreadError(#[source] serde_json::Error);

/// Which thread a launch started first couldn't be told.
#[derive(Debug, Error)]
enum FirstError {
    #[error("cannot start Codex to read its threads")]
    Server(#[source] super::server::Error),
    #[error("cannot find the launch's first Codex thread")]
    Threads(#[source] binding::SearchError),
}

impl Part for Codex {
    fn known(&self) -> &Known {
        &KNOWN
    }

    fn open(&self, opening: Opening, from: From<'_>) -> Result<ExitCode, OpenError> {
        let make = |worker| -> Result<_, Cause> {
            Ok(Driver::new(
                Program::find()?,
                from.folders.profile(PROFILE)?.to_path_buf(),
                program::installed()?,
                worker,
            ))
        };
        prepare::open(self, make, opening, from)
    }

    fn plugin_settings(&self) -> Option<&'static SettingsFile> {
        Some(&plugins::codex::SETTINGS)
    }

    fn transport(&self) -> &dyn Transport {
        &Queue
    }

    fn history(&self, folders: &Folders) -> Result<Option<Box<dyn History>>, ProfileError> {
        let profile = folders.profile(PROFILE)?;
        // Found as `tj codex` finds it, so Windows' npm install starts its program, not
        // `codex.cmd`.
        let program = match Program::find() {
            Ok(program) => program,
            Err(FindError::Missing) => return Ok(None),
            Err(error) => return Err(ProfileError::Read(Box::new(error))),
        };
        match AppServer::start(
            &[program.path().as_os_str().to_owned()],
            profile,
            env!("CARGO_PKG_VERSION"),
        ) {
            Ok(server) => Ok(Some(Box::new(server))),
            Err(ServerError::Start(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(ProfileError::Read(Box::new(error))),
        }
    }

    fn starts_to_read(&self) -> bool {
        true
    }

    fn screens(&self, _: &Folders) -> Box<dyn Screens> {
        Box::new(Open::read().ok())
    }

    fn calling(&self, meta: &Map<String, Value>, _: &Caller) -> Result<Option<Handle>, Cause> {
        let meta = Meta::deserialize(meta).map_err(ThreadError)?;
        Ok(meta.thread.map(|thread| Handle::new(AGENT, thread)))
    }

    fn first(
        &self,
        folder: &Path,
        since: i64,
        launch: TypedUuid<Launch>,
    ) -> Result<Option<NativeId>, Cause> {
        let program = Program::find()?;
        let mut server = Server::start(program.command(), env!("CARGO_PKG_VERSION"))
            .map_err(FirstError::Server)?;
        let first =
            binding::first(&mut server, folder, since, launch).map_err(FirstError::Threads)?;
        server.close();
        Ok(first.map(NativeId::from))
    }

    fn reviews(&self) -> Result<(), &'static str> {
        Err("its read-only sandbox can read every file on this machine, your credentials included")
    }
}
