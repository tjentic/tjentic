//! What a project's agents judge lanes by: the skill its `.tjentic/config.toml` names, read from
//! the main branch, so a session can't change what it is judged by:
//!
//! ```toml
//! [lanes]
//! skill = "agent:lanes"   # one of the project's plugins' skills
//! ```

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use super::review::FILE;
use crate::{
    domain::{
        lane::{
            judgement,
            ports::{self, SkillError},
        },
        plugin::replica::Replica,
        review::{self, Skill},
    },
    plugins::revisions::{TaskError, Tree},
    worktree::{DefaultBranchError, FileError, Worktree},
};

/// The keys this module reads; the file's other keys belong to other settings.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    lanes: Lanes,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lanes {
    skill: Option<String>,
}

/// What a session's agents judge lanes by can't be told.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The main branch can't be found.
    #[error("cannot find the repository's main branch to read {FILE}")]
    DefaultBranch(#[source] DefaultBranchError),
    /// The file can't be read there.
    #[error("cannot read {FILE} on the main branch")]
    File(#[source] FileError),
    /// It isn't TOML, or its `[lanes]` table holds something else.
    #[error("{FILE} on the main branch must be TOML whose [lanes] table holds only `skill`")]
    Parse(#[source] Box<toml::de::Error>),
    /// The setting names no skill.
    #[error("[lanes] skill in {FILE} on the main branch")]
    Name(#[source] review::SkillError),
    /// None of the plugins TJ holds for the session is the skill's.
    #[error(
        "[lanes] skill in {FILE} on the main branch is {0}, and TJ holds no plugin {plugin} at a pin for this project",
        plugin = .0.plugin()
    )]
    Plugin(Skill),
    /// The plugin doesn't hold it.
    #[error("[lanes] skill in {FILE} on the main branch is {skill}")]
    Text {
        /// The skill.
        skill: Skill,
        /// Why it can't be read.
        source: Box<TaskError>,
    },
}

/// The skill `worktree`'s project names, or `None` where it names none.
fn named(worktree: &Worktree) -> Result<Option<Skill>, ReadError> {
    let Some(branch) = worktree
        .default_branch()
        .map_err(ReadError::DefaultBranch)?
    else {
        return Ok(None);
    };
    let Some(bytes) = worktree
        .file_at(branch.commit(), FILE)
        .map_err(ReadError::File)?
    else {
        return Ok(None);
    };
    let document: Document =
        toml::from_slice(&bytes).map_err(|source| ReadError::Parse(Box::new(source)))?;
    document
        .lanes
        .skill
        .map(|name| Skill::parse(&name).map_err(ReadError::Name))
        .transpose()
}

/// What the agents of a session in `worktree` judge lanes by, from the `plugins` it loads: the
/// text of the skill its project names, or TJ's own.
pub fn text(worktree: &Worktree, plugins: &[Replica]) -> Result<String, ReadError> {
    let Some(skill) = named(worktree)? else {
        return Ok(judgement::text());
    };
    let Some(plugin) = plugins
        .iter()
        .find(|plugin| plugin.revision().plugin() == skill.plugin())
    else {
        return Err(ReadError::Plugin(skill));
    };
    Tree::new(plugin.revision().clone(), plugin.folder())
        .task(skill.name())
        .map_err(|source| ReadError::Text {
            skill,
            source: Box::new(source),
        })
}

/// The text the agents of one launch judge lanes by, kept in the launch's folder as it starts.
#[derive(Debug)]
pub struct Guide(Option<PathBuf>);

impl Guide {
    const FILE: &str = "lanes.md";

    /// The guide in the folder `launch`, or TJ's own for a session TJ didn't open.
    pub fn new(launch: Option<PathBuf>) -> Self {
        Self(launch.map(|folder| folder.join(Self::FILE)))
    }

    /// Keep `text` for the launch's agents.
    pub fn write(&self, text: &str) -> io::Result<()> {
        self.0.as_ref().map_or(Ok(()), |file| fs::write(file, text))
    }

    /// Give the launch in the folder `open` the text of the one in `prepared`.
    pub(crate) fn renew(open: &Path, prepared: &Path) -> io::Result<()> {
        // In one step, since an agent may be reading it.
        fs::rename(prepared.join(Self::FILE), open.join(Self::FILE))
    }
}

impl ports::Skill for Guide {
    /// Its text. A session that an older build opened kept none, so it gets TJ's own.
    fn text(&self) -> Result<String, SkillError> {
        let Some(file) = &self.0 else {
            return Ok(judgement::text());
        };
        match fs::read_to_string(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(judgement::text()),
            read => read.map_err(|error| SkillError(Box::new(error))),
        }
    }
}
