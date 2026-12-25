//! Asking for a judgement and taking its answer: the one path of every way an agent starts work.

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    Setting,
    judgement::{Answer, Call, Judgement, Outcome, Refusal, State, Work},
    ports::{FindError, Judgements, SaveError, Skill, SkillError},
};
use crate::domain::session::Handle;

/// What the agent gets back: nothing has started yet.
#[derive(Debug)]
pub struct Asked {
    /// The judgement its answer names.
    pub judgement: TypedUuid<Judgement>,
    /// The text to judge by.
    pub skill: String,
}

/// Nothing was asked.
#[derive(Debug, Error)]
pub enum AskError {
    /// The text couldn't be read.
    #[error(transparent)]
    Skill(#[from] SkillError),
    /// The judgement couldn't be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// Ask `asker` to judge `work`, which it would start with `call`.
pub fn ask(
    judgements: &mut impl Judgements,
    skill: &impl Skill,
    asker: Handle,
    work: Work,
    call: Call,
    now: DateTime<Utc>,
) -> Result<Asked, AskError> {
    let skill = skill.text()?;
    let judgement = Judgement::ask(asker, work, call, now);
    judgements.add(&judgement)?;
    Ok(Asked {
        judgement: judgement.id(),
        skill,
    })
}

/// The text wasn't given.
#[derive(Debug, Error)]
pub enum ShowError {
    /// There is no such judgement.
    #[error("no judgement {0}")]
    Unknown(TypedUuid<Judgement>),
    /// It isn't the caller's to read, or needs no answer any more.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The text couldn't be read.
    #[error(transparent)]
    Skill(#[from] SkillError),
    /// The judgement couldn't be read.
    #[error(transparent)]
    Find(#[from] FindError),
    /// Who read it couldn't be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// Give the agent of `by` what to judge the work of `judgement` by, which a notice named or it lost
/// again. Its tab had the conversation `before` open when its client started.
pub fn show(
    judgements: &mut impl Judgements,
    skill: &impl Skill,
    judgement: TypedUuid<Judgement>,
    by: Handle,
    before: Option<Handle>,
    now: DateTime<Utc>,
) -> Result<(Judgement, Asked), ShowError> {
    loop {
        let mut found = judgements
            .find(judgement)?
            .ok_or(ShowError::Unknown(judgement))?;
        found.show(by, before, now)?;
        let skill = skill.text()?;
        // Lost to an answer given meanwhile, which the next look finds.
        if judgements.show(&found)? {
            return Ok((found, Asked { judgement, skill }));
        }
    }
}

/// The answer wasn't taken, so nothing starts.
#[derive(Debug, Error)]
pub enum AnswerError {
    /// There is no such judgement.
    #[error("no judgement {0}; ask again")]
    Unknown(TypedUuid<Judgement>),
    /// The answer doesn't count.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The judgement couldn't be read.
    #[error(transparent)]
    Find(#[from] FindError),
    /// The answer couldn't be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// What an answer is given with.
#[derive(Debug)]
pub struct Given<'a> {
    /// The conversation that answers.
    pub by: Handle,
    /// What it runs on now, as its client last recorded it.
    pub running: Option<&'a Setting>,
    /// The model and effort its lane has now.
    pub setting: &'a Setting,
    /// The call that answers.
    pub call: Call,
    /// The answer.
    pub answer: Answer,
}

/// Take the answer to `judgement`, once: the judgement as saved, and what TJ does with it.
/// The same answer again gives the same.
pub fn answer(
    judgements: &mut impl Judgements,
    judgement: TypedUuid<Judgement>,
    given: &Given<'_>,
    now: DateTime<Utc>,
) -> Result<(Judgement, Outcome), AnswerError> {
    loop {
        let mut found = judgements
            .find(judgement)?
            .ok_or(AnswerError::Unknown(judgement))?;
        let new = matches!(found.state(), State::Asked { .. });
        found.answer(
            given.by,
            &given.call,
            given.answer.clone(),
            given.running,
            given.setting,
            now,
        )?;
        // Lost to another answer given meanwhile, which the next look compares with this one.
        if new && !judgements.answer(&found)? {
            continue;
        }
        let State::Answered { outcome, .. } = found.state() else {
            unreachable!("a judgement that took an answer is answered");
        };
        let outcome = outcome.clone();
        return Ok((found, outcome));
    }
}
