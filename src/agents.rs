//! The agents TJ drives, a part for each, and what every one of them gets.

/// Claude Code's own screen, as TJ starts it.
pub mod claude;
/// Codex, as TJ starts it.
pub mod codex;
/// Giving a session its review notices and messages, through whichever agent runs it.
pub mod notices;
pub mod part;
pub mod prepare;
/// Whether you trust the folder an agent starts in.
pub mod trust;

use std::path::Path;

use thiserror::Error;

use crate::{
    domain::{
        agent::{Agent, Known, NativeIdError, Profile},
        session::{self, Handle},
    },
    folders::Folders,
    notes::{Kept, KeptError},
    project::selection::SettingsFile,
};
use part::Part;

/// The agents TJ comes with, in the order it lists them. Nothing else lists them.
static BUILT_IN: [&dyn Part; 2] = [&claude::part::Claude, &codex::part::Codex];

/// The agents this process can drive. `main` makes it once and passes it to each command, which
/// finds the agent it acts for here.
#[derive(Clone)]
pub struct Agents(Vec<&'static dyn Part>);

/// The text names no agent TJ drives.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("unknown agent {name:?}: expected one of {names}")]
pub struct UnknownError {
    name: String,
    names: String,
}

/// The text names no session of an agent TJ drives.
#[derive(Debug, Error)]
pub enum HandleError {
    /// It isn't `agent:id`.
    #[error(transparent)]
    Shape(#[from] session::HandleError),
    /// TJ doesn't drive that agent.
    #[error(transparent)]
    Agent(#[from] UnknownError),
    /// The agent gives no such ID.
    #[error(transparent)]
    Id(#[from] NativeIdError),
}

impl Agents {
    /// The agents TJ comes with.
    pub fn built_in() -> Self {
        Self(BUILT_IN.to_vec())
    }

    /// Each agent's part, in the order TJ lists them.
    pub fn iter(&self) -> impl Iterator<Item = &'static dyn Part> {
        self.0.iter().copied()
    }

    /// The part of `agent`, whose name may come from the store or from text a person wrote. Any
    /// name but an agent's exact one is an error, never a default agent.
    pub fn find(&self, agent: &str) -> Result<&'static dyn Part, UnknownError> {
        self.iter()
            .find(|part| part.agent().as_str() == agent)
            .ok_or_else(|| UnknownError {
                name: agent.to_owned(),
                names: self.names(", "),
            })
    }

    /// The part of `agent`.
    pub fn of(&self, agent: &Agent) -> Result<&'static dyn Part, UnknownError> {
        self.find(agent.as_str())
    }

    /// The session `text` names as `agent:id`, for an agent this process drives and an ID of the
    /// form that agent gives, in the spelling TJ keeps.
    pub fn handle(&self, text: &str) -> Result<Handle, HandleError> {
        let handle = Handle::parse(text)?;
        let known = self.of(handle.agent())?.known();
        let id = known.id(handle.native_id().as_str())?;
        Ok(Handle::new(known.agent.clone(), id))
    }

    /// The agents' names, joined by `separator`.
    pub fn names(&self, separator: &str) -> String {
        let names: Vec<&str> = self.iter().map(|part| part.agent().as_str()).collect();
        names.join(separator)
    }

    /// What TJ knows of each.
    pub fn known(&self) -> impl Iterator<Item = &'static Known> {
        self.iter().map(Part::known)
    }
}

/// Every variable by which an agent marks the processes it starts, which TJ removes from each
/// agent it starts, so a TJ session carries only its own.
pub fn markers() -> impl Iterator<Item = &'static str> {
    BUILT_IN
        .iter()
        .flat_map(|part| part.known().markers.iter().map(|marker| marker.variable()))
}

/// Whether the variable `name`, in capitals, belongs to one session of an agent, such as a marker.
/// The one that names an agent's profile is the user's.
pub fn belongs_to_one_session(name: &str) -> bool {
    BUILT_IN.iter().any(|part| {
        let known = part.known();
        known.variables.iter().any(|start| name.starts_with(start))
            && known.profile.is_none_or(|profile| profile.variable != name)
    })
}

/// The folder each agent keeps its own settings and conversations in, where TJ reads it.
pub fn profiles() -> impl Iterator<Item = Profile> {
    BUILT_IN.iter().filter_map(|part| part.known().profile)
}

/// The tables of `config.toml` that hold one agent's own settings.
pub fn tables() -> impl Iterator<Item = &'static str> {
    BUILT_IN
        .iter()
        .map(|part| part.known())
        .filter(|known| known.has_settings)
        .map(|known| known.agent.as_str())
}

/// The file of each agent in which a repository says which plugins it turns on.
pub(crate) fn plugin_settings() -> impl Iterator<Item = &'static SettingsFile> {
    BUILT_IN.iter().filter_map(|part| part.plugin_settings())
}

/// The memory notes each agent keeps itself for the repository at `root`.
pub(crate) fn kept_notes(
    folders: &Folders,
    root: &Path,
) -> impl Iterator<Item = Result<Kept, KeptError>> {
    BUILT_IN
        .iter()
        .filter_map(move |part| part.kept_notes(folders, root).transpose())
}

/// The commands that start each agent without TJ, as a sentence lists them, with `last` before the
/// last one.
pub fn commands(last: &str) -> String {
    let names: Vec<&str> = BUILT_IN.iter().map(|part| part.agent().as_str()).collect();
    match names.split_last() {
        Some((end, rest)) if !rest.is_empty() => format!("{} {last} {end}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// What any agent TJ starts loads from a folder by itself, whichever one starts.
pub fn files() -> impl Iterator<Item = &'static str> {
    BUILT_IN
        .iter()
        .flat_map(|part| part.known().files.iter().copied())
}
