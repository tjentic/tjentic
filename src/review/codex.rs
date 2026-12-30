//! The pinned Codex app-server, with no execution environment. Both independent
//! ephemeral threads receive the same detached Git objects as inert text.
//!
//! The trusted client still owns the login. Confinement relies on its pinned
//! empty-environments protocol, a restricted model catalog and the absence of
//! active extensions, instructions or alternate providers. Check all of these
//! before submitting a prompt. Raw events are independent, later evidence of
//! what ran. They can invalidate a result but cannot prevent an earlier disclosure.
//! Only the completed native review and judgment leave the connection.
//!
//! The ignored loopback case uses the real local client without a login. Managed
//! account transitions are simulated separately. A session must also match
//! the active tool call in the indexed rollout before review can begin.

mod account;
mod input;
mod profile;
mod server;

use std::{
    cell::OnceCell,
    fs::File,
    io::BufReader,
    sync::{OnceLock, atomic::Ordering},
    time::Instant,
};

use uuid::Uuid;

use self::{
    account::Binding,
    input::Material,
    profile::{Environment, Profile},
};
use super::{
    Pass,
    adapter::{Adapter, Confined, Unavailable},
    unreadable,
};
use crate::domain::{
    client::Client,
    lane::{Ladder, Lane},
    review::{
        Candidate, Model,
        ports::{Cause, PassError},
    },
};

/// One invocation's Codex account. Never share an instance between reviews.
#[derive(Default)]
pub struct Codex {
    binding: OnceLock<Binding>,
    ready: OnceLock<Model>,
}

impl Codex {
    fn bind(&self, binding: &Binding) -> Result<&Binding, Unavailable> {
        let saved = self.binding.get_or_init(|| binding.clone());
        if saved != binding {
            return Err(Unavailable::Unapproved);
        }
        Ok(saved)
    }

    /// Verify the managed login and open only the caller's indexed rollout. The
    /// caller checks the metadata and exact tool call in that file. Missing model
    /// metadata is distinct from an unverified caller.
    pub fn current_model(
        &self,
        pass: &Pass,
        thread: Uuid,
        session: Uuid,
        call: &str,
        parse: impl FnOnce(BufReader<File>, Uuid, Uuid, &str, &str) -> Result<Option<String>, Cause>,
    ) -> Result<Option<String>, Cause> {
        let profile = Profile::find(pass)?;
        let environment = Environment::new(profile.clone(), pass)?;
        let mut server = environment.open(pass, true)?;
        let binding = Binding::read(profile, &mut server)?;
        let input = binding.rollout(&mut server, thread, session)?;
        let model = parse(input, thread, session, call, "openai")?;
        binding.check(&mut server)?;
        self.bind(&binding)?;
        Ok(model)
    }
}

impl Adapter for Codex {
    fn name(&self) -> &'static str {
        Client::Codex.as_str()
    }

    fn default_model(&self, ladder: &Ladder, lane: Lane) -> Option<Model> {
        let setting = ladder.setting(lane, Client::Codex);
        Model::new(setting.family().to_string(), setting.effort().clone()).ok()
    }

    fn model_provided(&self, ladder: &Ladder, lane: Lane) -> bool {
        ladder.explicit_model(lane, Client::Codex).is_some()
    }

    fn current(
        &self,
        pass: &Pass,
        caller: &crate::domain::session::Caller,
    ) -> Result<Option<String>, Cause> {
        let missing = "cannot verify the current Codex tool call. Retry from an active Codex turn";
        let thread = caller.conversation().ok_or(missing)?.native_id();
        let session = std::env::var("CODEX_SESSION_ID")
            .ok()
            .and_then(|id| Uuid::parse_str(&id).ok())
            .ok_or(missing)?;
        let call = std::env::var("CODEX_TOOL_CALL_ID")
            .ok()
            .filter(|id| !id.trim().is_empty())
            .ok_or(missing)?;
        self.current_model(
            pass,
            thread,
            session,
            &call,
            |input, thread, session, call, provider| {
                super::selection::codex::model(input, thread, session, call, provider)
                    .map_err(Into::into)
            },
        )
    }

    fn readiness(&self, pass: &Pass, model: &Model) -> Result<Model, Unavailable> {
        let profile = Profile::find(pass)?;
        let environment =
            Environment::new(profile.clone(), pass).map_err(|_| Unavailable::NoConfinement)?;
        let mut server = environment
            .open(pass, false)
            .map_err(|_| Unavailable::NoConfinement)?;
        let binding = self.bind(&Binding::read(profile, &mut server)?)?;
        let resolved = binding.offered(&mut server, model)?;
        if self.ready.get_or_init(|| resolved.clone()) != &resolved {
            return Err(Unavailable::UnsupportedModel);
        }
        Ok(resolved)
    }

    fn prepare(&self, pass: &Pass, model: &Model) -> Result<Box<dyn Confined>, Cause> {
        let binding = self.binding.get().ok_or(Unavailable::Unapproved)?;
        if self.ready.get() != Some(model) || Profile::find(pass)? != binding.profile {
            return Err(Unavailable::Unapproved.into());
        }
        let mut environment = Environment::new(binding.profile.clone(), pass)?;
        environment.restrict(pass, model)?;
        let prepared = Prepared {
            pass: pass.clone(),
            model: model.clone(),
            binding: binding.clone(),
            environment,
            inputs: OnceCell::new(),
        };
        // Prove the thread has no environment before TJ can set pending.
        prepared.open(&prepared.pass, Instant::now())?;
        Ok(Box::new(prepared))
    }
}

struct Prepared {
    pass: Pass,
    model: Model,
    binding: Binding,
    environment: Environment,
    inputs: OnceCell<Material>,
}

fn startup_error(source: Cause) -> PassError {
    match source.downcast::<PassError>() {
        Ok(error) => *error,
        Err(source) => PassError::Start {
            program: "codex".into(),
            source: super::selection::explain("codex", source),
        },
    }
}

impl Prepared {
    fn stopped(&self, started: Instant) -> Option<PassError> {
        if self.pass.interrupted.load(Ordering::SeqCst) {
            return Some(PassError::Interrupted);
        }
        (started.elapsed() >= self.pass.deadline).then(|| PassError::Timeout {
            program: "codex".into(),
            limit: self.pass.deadline,
        })
    }

    fn open<'a>(&self, pass: &'a Pass, setup: Instant) -> Result<server::Server<'a>, Cause> {
        if Profile::find(pass)? != self.binding.profile {
            return Err(Unavailable::Unapproved.into());
        }
        let mut server = self.environment.open_at(pass, false, setup)?;
        self.binding.check(&mut server)?;
        self.environment.thread(&mut server, &self.model)?;
        self.binding.check(&mut server)?;
        Ok(server)
    }

    fn ask(
        &self,
        started: Instant,
        prompt: &str,
        schema: Option<&str>,
    ) -> Result<String, PassError> {
        let mut pass = self.pass.clone();
        pass.deadline = self
            .pass
            .deadline
            .checked_sub(started.elapsed())
            .ok_or_else(|| PassError::Timeout {
                program: "codex".into(),
                limit: self.pass.deadline,
            })?;
        let setup = Instant::now();
        let open = || {
            self.open(&pass, setup).map_err(|source| {
                self.stopped(started)
                    .unwrap_or_else(|| startup_error(source))
            })
        };
        open()?
            .run(
                prompt,
                schema,
                || open()?.instructions(),
                |server| {
                    self.binding
                        .allowance(server, &self.model)
                        .map_err(|reason| {
                            self.stopped(started)
                                .unwrap_or_else(|| startup_error(reason.into()))
                        })
                },
                |server| self.binding.check(server),
            )
            .map_err(|error| match error {
                PassError::Unreadable { source, .. } => {
                    let what = if schema.is_some() {
                        "Codex standards response"
                    } else {
                        "Codex native review response"
                    };
                    unreadable(what)(source)
                }
                other => other,
            })
    }
}

impl Confined for Prepared {
    fn in_prompt(&self) -> bool {
        true
    }

    fn review(&self, candidate: &Candidate) -> Result<String, PassError> {
        let started = Instant::now();
        if self.inputs.get().is_some() {
            return Err(unreadable("review")("the change has already been reviewed"));
        }
        let inputs = Material::read(&self.pass, candidate).map_err(|source| {
            self.stopped(started)
                .unwrap_or_else(|| unreadable("Codex native review inputs")(source))
        })?;
        let prompt = inputs
            .prompt(&format!(
                "Review the change {}.",
                candidate.reviewed_range()
            ))
            .map_err(unreadable("Codex native review inputs"))?;
        let review = self.ask(started, &prompt, None)?;
        self.inputs
            .set(inputs)
            .map_err(|_| unreadable("review")("the change has already been reviewed"))?;
        Ok(review)
    }

    fn judge(&self, brief: &str, schema: &str) -> Result<String, PassError> {
        let started = Instant::now();
        let inputs = self
            .inputs
            .get()
            .ok_or_else(|| unreadable("review")("missing change review"))?;
        let prompt = inputs
            .prompt(brief)
            .map_err(unreadable("Codex standards inputs"))?;
        self.ask(started, &prompt, Some(schema))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::lane::Override;

    #[test]
    fn server_deadline_survives_a_longer_pass_budget() {
        let limit = std::time::Duration::from_secs(60);
        let source = PassError::Timeout {
            program: "codex app-server".into(),
            limit,
        };
        assert!(
            matches!(startup_error(source.into()), PassError::Timeout { limit: actual, .. } if actual == limit)
        );
    }

    #[test]
    fn naming_the_default_is_an_explicit_model_but_naming_the_effort_alone_is_not() {
        let adapter = Codex::default();
        let ladder = |name, effort| {
            Ladder::default().with_overrides([Override::parse(
                Client::Codex,
                Lane::L1,
                name,
                effort,
            )
            .unwrap()])
        };
        let explicit = ladder(Some("astra"), None);
        let effort = ladder(None, Some("high".into()));
        assert!(adapter.model_provided(&explicit, Lane::L1));
        assert!(!adapter.model_provided(&effort, Lane::L1));
        assert_eq!(
            adapter.default_model(&explicit, Lane::L1),
            adapter.default_model(&Ladder::default(), Lane::L1)
        );
        assert_eq!(
            adapter
                .default_model(&effort, Lane::L1)
                .unwrap()
                .effort()
                .as_str(),
            "high"
        );
    }
}
