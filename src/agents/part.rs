//! What TJ needs of an agent, whichever it is: each agent's own folder implements [`Part`], and
//! only [`super::Agents`] lists them.

use std::{error::Error, path::Path, process::ExitCode};

use newtype_uuid::TypedUuid;
use serde_json::{Map, Value};
use url::Url;

use super::{
    notices::Transport,
    prepare::{OpenError, Opening},
};
use crate::{
    domain::{
        agent::{Agent, Known, NativeId},
        lane::{Lane, Setting},
        owner::{Owner, ProfileError as OwnerError},
        review::ports::Passes,
        session::{Caller, Handle, Launch},
    },
    folders::{Folders, UnknownError},
    history::{History, ProfileError, Record, Screens},
    notes::{Kept, KeptError},
    project::selection::SettingsFile,
    review::Pass,
};

/// Why an agent's part couldn't do what was asked, in its own words.
pub type Cause = Box<dyn Error + Send + Sync>;

/// What the command that opens an agent's screen runs with.
#[derive(Debug, Clone, Copy)]
pub struct From<'a> {
    /// Who runs it.
    pub caller: &'a Caller,
    /// TJ's folders and the agents' own.
    pub folders: &'a Folders,
    /// Where a development build reads GitHub's REST API; `None` for GitHub's own.
    pub api: Option<&'a Url>,
}

/// One agent's part of TJ: what is true of that agent alone.
pub trait Part: Send + Sync {
    /// What TJ knows of it before it starts one.
    fn known(&self) -> &Known;

    /// Open `opening` on the agent's own screen, and pass on how it exited.
    fn open(&self, opening: Opening, from: From<'_>) -> Result<ExitCode, OpenError>;

    /// The file in which a repository says which plugins it turns on, if TJ reads one.
    fn plugin_settings(&self) -> Option<&'static SettingsFile> {
        None
    }

    /// How its running sessions are given what waits for them.
    fn transport(&self) -> &dyn Transport;

    /// The memory notes it keeps itself, without TJ, for the repository at `root`, if it keeps
    /// any.
    fn kept_notes(&self, folders: &Folders, root: &Path) -> Result<Option<Kept>, KeptError> {
        let _ = (folders, root);
        Ok(None)
    }

    /// Its saved conversations, or `None` when the program that reads them isn't installed.
    fn history(&self, folders: &Folders) -> Result<Option<Box<dyn History>>, ProfileError>;

    /// Whether reading a saved conversation starts the agent, so a name that only helps to
    /// recognise a session isn't worth it.
    fn starts_to_read(&self) -> bool {
        false
    }

    /// What it writes of a conversation as it runs, if TJ can read that.
    fn record(&self, folders: &Folders) -> Result<Option<Box<dyn Record>>, UnknownError> {
        let _ = folders;
        Ok(None)
    }

    /// What it has open now.
    fn screens(&self, folders: &Folders) -> Box<dyn Screens>;

    /// The conversation that calls one of TJ's tools: named in the call's `_meta`, or by what
    /// started the tools, `caller`. `None` when neither does.
    fn calling(&self, meta: &Map<String, Value>, caller: &Caller) -> Result<Option<Handle>, Cause> {
        let _ = meta;
        Ok(caller.conversation())
    }

    /// The first conversation that `launch` started in `folder` at or after `since`, in seconds
    /// since the Unix epoch, for an agent whose new conversation isn't known until its screen
    /// exits.
    fn first(
        &self,
        folder: &Path,
        since: i64,
        launch: TypedUuid<Launch>,
    ) -> Result<Option<NativeId>, Cause> {
        let _ = (folder, since, launch);
        Ok(None)
    }

    /// Why it can't review a pull request, or `Ok` when it can.
    fn reviews(&self) -> Result<(), &'static str> {
        Err("TJ has no reviewer that runs on it")
    }

    /// Its two passes over a pull request, each run as `pass` says at `setting`, that of `lane`.
    /// Only asked of an agent that [reviews](Self::reviews).
    fn passes(&self, pass: Pass, setting: &Setting, lane: Lane) -> Result<Box<dyn Passes>, Cause> {
        let _ = (pass, setting, lane);
        self.reviews()?;
        Err("TJ has no passes for it".into())
    }
}

impl dyn Part + '_ {
    /// Its name.
    pub fn agent(&self) -> &Agent {
        &self.known().agent
    }

    /// Its product's name.
    pub fn product(&self) -> &str {
        &self.known().product
    }

    /// The folder that tells its accounts apart: its own, or TJ's state folder for one whose
    /// folder TJ doesn't know.
    pub fn profile<'f>(&self, folders: &'f Folders) -> Result<&'f Path, UnknownError> {
        match self.known().profile {
            Some(profile) => folders.profile(profile),
            None => folders.state(),
        }
    }

    /// Its conversation `id`, in the profile `folders` names.
    pub fn owner(&self, id: NativeId, folders: &Folders) -> Result<Owner, OwnerProfileError> {
        let profile = self.profile(folders)?.to_path_buf();
        Ok(Owner::new(self.agent().clone(), profile, id)?)
    }
}

/// An agent's profile can't name whom a session's notices are for.
#[derive(Debug, thiserror::Error)]
pub enum OwnerProfileError {
    /// The profile isn't known.
    #[error(transparent)]
    Unknown(#[from] UnknownError),
    /// It can't be recorded.
    #[error(transparent)]
    Profile(#[from] OwnerError),
}
