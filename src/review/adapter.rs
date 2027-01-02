//! The boundary between TJ's review and each agent's confined headless protocol.

use thiserror::Error;

use super::{Pass, Returned, Schema, brief::Brief, claude::Claude, codex::Codex, unreadable};
use crate::domain::{
    lane::{Ladder, Lane, Stated},
    review::{
        Candidate, Change, Findings, Model, Reviewer, Standards,
        ports::{Cause, PassError, Passes},
        record::Record,
    },
    session::Caller,
    slug::Slug,
};

/// Only implementations shipped with TJ can run a review. A name in settings or on the
/// command line never names an executable.
/// Each invocation owns its agents, so a verified account never outlives the attempt.
pub fn adapters() -> Vec<Box<dyn Adapter>> {
    vec![Box::new(Claude), Box::new(Codex::default())]
}

/// A local reason an account or model cannot be used. No account data or client output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Error)]
pub enum Unavailable {
    /// The agent isn't installed.
    #[error("the reviewer is not installed")]
    MissingProgram,
    /// No usable sign-in.
    #[error("the reviewer is signed out")]
    SignedOut,
    /// This run has no authority to use that account.
    #[error("this account was not chosen for review")]
    Unapproved,
    /// The agent can't provide the model or effort requested.
    #[error("the reviewer does not offer this model and effort")]
    UnsupportedModel,
    /// A confirmed usage or spend limit.
    #[error("the review model is at its limit")]
    AtLimit,
    /// No reliable answer.
    #[error("could not verify that the reviewer is available")]
    Unknown,
    /// The agent can't meet the checkout boundary.
    #[error("the reviewer cannot be confined to the review inputs")]
    NoConfinement,
}

/// A trusted implementation of one agent's review protocol.
pub trait Adapter: Sync {
    /// The name by which a user selects the agent.
    fn name(&self) -> &'static str;

    /// A shell's model and effort for this lane, without touching any account.
    fn default_model(&self, ladder: &Ladder, lane: Lane) -> Option<Model>;

    /// Whether the user named the lane's model, independently of any effort override.
    fn model_provided(&self, _ladder: &Ladder, _lane: Lane) -> bool {
        false
    }

    /// Verify the caller and return its active model, or None when that verified turn
    /// has no model information. An unverified caller or conflicting evidence is an error.
    fn current(&self, _pass: &Pass, _caller: &Caller) -> Result<Option<String>, Cause> {
        Err("the reviewer cannot verify the calling session".into())
    }

    /// Probe only an authorized account. Resolve a family to what will run, preserving an
    /// exact model ID. Never send the change, prompt for sign-in or start a model here.
    fn readiness(&self, _pass: &Pass, _model: &Model) -> Result<Model, Unavailable> {
        Err(Unavailable::Unknown)
    }

    /// Bind both passes to this model. Refuse here if the agent lacks a native review
    /// operation or cannot confine both passes.
    fn prepare(&self, pass: &Pass, model: &Model) -> Result<Box<dyn Confined>, Cause>;

    /// Permitted alternatives on this agent, in order, for a confirmed limit only.
    fn stand_ins(&self, _model: &Model) -> Vec<Model> {
        Vec::new()
    }
}

/// A prepared agent. Both passes may see only the detached review inputs, with no shell,
/// external tools, profile or repository settings. A protocol or isolation failure is an
/// error, never a request to try with fewer restrictions.
pub trait Confined {
    /// Invoke the agent's native review command or API for [`Candidate::reviewed_range`].
    /// Verify completion and the response against the agent's protocol before returning
    /// the evidence. A failed operation, ordinary reply or malformed result must return
    /// an error, which prevents the standards pass from running.
    fn review(&self, candidate: &Candidate) -> Result<String, PassError>;

    /// Apply the instructions and return the JSON document itself, without a client envelope.
    fn judge(&self, brief: &str, schema: &str) -> Result<String, PassError>;

    /// Whether this agent gets the detached files in its prompt instead of reading them.
    fn in_prompt(&self) -> bool {
        false
    }
}

/// One attempt at both passes. Only a prepared agent can enter the review service.
pub struct Selected<'a> {
    adapter: &'a dyn Adapter,
    pass: Pass,
    confined: Box<dyn Confined>,
    reviewer: Reviewer,
    stand_ins: Vec<Model>,
    reason: Option<String>,
}

impl<'a> Selected<'a> {
    /// Bind the report to exactly the agent and model prepared for this run.
    pub fn prepare(
        adapter: &'a dyn Adapter,
        pass: &Pass,
        stated: Stated,
        model: Model,
    ) -> Result<Self, Cause> {
        let agent = Slug::parse(adapter.name())?;
        let confined = adapter.prepare(pass, &model)?;
        Ok(Self {
            adapter,
            pass: pass.clone(),
            confined,
            reviewer: Reviewer::new(agent, stated, model),
            stand_ins: Vec::new(),
            reason: None,
        })
    }

    /// Only a choice that allows substitutions supplies alternatives.
    #[must_use]
    pub fn with_stand_ins(mut self, models: Vec<Model>) -> Self {
        self.stand_ins = models;
        self
    }

    /// Explain this choice on the local terminal alone.
    #[must_use]
    pub fn because(mut self, reason: String) -> Self {
        self.reason = Some(reason);
        self
    }

    /// The optional explanation, never included in the report.
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// Who is about to run, for the local choice notice.
    pub fn reviewer(&self) -> &Reviewer {
        &self.reviewer
    }
}

impl Passes for Selected<'_> {
    fn reviewer(&self) -> &Reviewer {
        self.reviewer()
    }

    fn stand_in(&self) -> Result<Option<Self>, PassError> {
        let failed = |source: Cause| PassError::Start {
            program: self.reviewer.agent().to_owned(),
            source,
        };
        for (index, candidate) in self.stand_ins.iter().enumerate() {
            let model = match self.adapter.readiness(&self.pass, candidate) {
                Ok(model) => model,
                Err(Unavailable::AtLimit) => continue,
                Err(reason) => return Err(failed(reason.into())),
            };
            let confined = self.adapter.prepare(&self.pass, &model).map_err(failed)?;
            return Ok(Some(Self {
                adapter: self.adapter,
                pass: self.pass.clone(),
                confined,
                reviewer: self.reviewer.standing_in(model),
                stand_ins: self.stand_ins[index + 1..].to_vec(),
                reason: None,
            }));
        }
        Ok(None)
    }

    fn review(&self, candidate: &Candidate) -> Result<String, PassError> {
        let text = self.confined.review(candidate)?;
        if text.trim().is_empty() {
            return Err(unreadable("review")("the native review returned nothing"));
        }
        Ok(text)
    }

    fn judge(
        &self,
        candidate: &Candidate,
        change: &Change,
        native: &str,
        standards: &Standards,
        record: &Record,
    ) -> Result<Findings, PassError> {
        let brief = Brief::new(candidate, change, native, standards, record)
            .in_prompt(self.confined.in_prompt());
        let schema = Schema::new(standards.conventions(), record, self.pass.parts());
        let text = self
            .confined
            .judge(&brief.to_string(), &schema.to_string())?;
        let returned: Returned = super::JsonObject::parse(&text).map_err(unreadable("findings"))?;
        let findings = Findings::try_from(returned).map_err(unreadable("findings"))?;
        schema.check(&findings).map_err(unreadable("findings"))?;
        Ok(findings.spelled_as(|entry| brief.path(entry)))
    }
}
