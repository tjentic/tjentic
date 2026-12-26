//! What judging work needs from outside: where judgements are saved, and the text to judge by.

use std::error::Error;

use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::judgement::Judgement;

/// A judgement couldn't be saved.
#[derive(Debug, Error)]
#[error("cannot save the judgement")]
pub struct SaveError(#[source] pub Box<dyn Error + Send + Sync>);

/// A judgement couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read the judgement")]
pub struct FindError(#[source] pub Box<dyn Error + Send + Sync>);

/// The text to judge by couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read what to judge the work by")]
pub struct SkillError(#[source] pub Box<dyn Error + Send + Sync>);

/// Every judgement TJ asked for.
pub trait Judgements {
    /// Save a new one.
    fn add(&mut self, judgement: &Judgement) -> Result<(), SaveError>;

    /// The one with this ID, if there is one.
    fn find(&mut self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError>;

    /// Save whose agent read the text of `judgement`, and when, only while the saved one has no
    /// answer: `false` when it has.
    fn show(&mut self, judgement: &Judgement) -> Result<bool, SaveError>;

    /// Save the answer `judgement` has, only while the saved one has none: `false` when it has.
    fn answer(&mut self, judgement: &Judgement) -> Result<bool, SaveError>;
}

/// The text an agent judges by: the skill its repository names, or TJ's own.
pub trait Skill {
    /// The text.
    fn text(&self) -> Result<String, SkillError>;
}
