//! The `[lessons]` table of a repository's `.tjentic/config.toml`, which names the skill that
//! teaches someone a finished change:
//!
//! ```toml
//! [lessons]
//! skill = "learning:explain"   # one of the project's plugins' skills
//! ```

use serde::Deserialize;
use thiserror::Error;

use super::{
    review::FILE,
    settings::{self, File},
};
use crate::{
    domain::{
        forge::Oid,
        review::{Skill, SkillError},
    },
    worktree::Worktree,
};

/// The keys this module reads; the file's other keys belong to other settings.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    lessons: Lessons,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lessons {
    skill: Option<String>,
}

/// The skill that teaches a finished change can't be told.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file can't be read.
    #[error(transparent)]
    File(#[from] settings::ReadError),
    /// It isn't TOML, or its `[lessons]` table holds something else.
    #[error("{FILE} on the base branch must be TOML whose [lessons] table holds only `skill`")]
    Parse(#[source] Box<toml::de::Error>),
    /// The setting names no skill.
    #[error("lessons.skill in {FILE} on the base branch")]
    Name(#[source] SkillError),
}

/// The skill `worktree`'s repository names at `base`, the base branch's tip, so a pull request
/// can't turn its own lesson on or off. `None` where it names none.
pub fn skill(worktree: &Worktree, base: &Oid) -> Result<Option<Skill>, ReadError> {
    let file = File::at(worktree, base, "the base branch")?;
    let document: Document =
        toml::from_str(file.text()).map_err(|source| ReadError::Parse(Box::new(source)))?;
    document
        .lessons
        .skill
        .map(|name| Skill::parse(&name).map_err(ReadError::Name))
        .transpose()
}
