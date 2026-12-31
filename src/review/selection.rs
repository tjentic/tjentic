//! Choose a registered agent before fetching a pull request. Verify the caller and
//! account only if this attempt needs a new review, never for a saved publication.

pub(super) mod codex;

use super::{
    Pass,
    adapter::{Adapter, Selected, Unavailable},
};
use crate::domain::{
    lane::{Ladder, Stated},
    review::{Model, ports::Cause},
    session::Caller,
};

/// Keep the same agent through caller verification, readiness and both passes.
pub struct Request<'a> {
    adapter: &'a dyn Adapter,
    session: Option<&'a Caller>,
}

impl<'a> Request<'a> {
    /// An incomplete session cannot authorize a review as a plain shell.
    pub fn new(
        adapters: &'a [Box<dyn Adapter>],
        host: Option<&str>,
        caller: &'a Caller,
    ) -> Result<Self, Cause> {
        let (name, session) = match (caller.client(), host) {
            (Some(client), Some(name)) if client.as_str() != name => {
                return Err(
                    "--host conflicts with the active agent. Run from that agent or omit --host"
                        .into(),
                );
            }
            (Some(client), _) => (client.as_str(), Some(caller)),
            (None, None) => return Err("pass --host to name the reviewer in a shell".into()),
            (None, Some(name)) => {
                if crate::app::current().is_some()
                    || super::SESSION_VARIABLES
                        .iter()
                        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
                {
                    return Err("cannot identify the calling agent. Retry from an active session or a plain shell".into());
                }
                (name, None)
            }
        };
        let mut matching = adapters
            .iter()
            .map(AsRef::as_ref)
            .filter(|agent| agent.name() == name);
        let Some(adapter) = matching.next() else {
            let names = adapters
                .iter()
                .map(|agent| agent.name())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(
                format!("no confined reviewer named {name:?}. Choose --host from {names}").into(),
            );
        };
        if matching.next().is_some() {
            return Err(format!("more than one reviewer named {name:?} is registered").into());
        }
        Ok(Self { adapter, session })
    }

    /// The stated lane supplies the effort even when the calling turn supplies the model.
    pub fn prepare(
        self,
        stated: Stated,
        ladder: &Ladder,
        pass: &Pass,
    ) -> Result<Selected<'a>, Cause> {
        let lane = stated.lane;
        let adapter = self.adapter;
        let name = adapter.name();
        let setting = adapter
            .default_model(ladder, lane)
            .ok_or_else(|| format!("{name} has no model for review lane {lane}. Check tj lanes"))?;
        // A model override never substitutes for verifying the calling session.
        let current = self
            .session
            .map(|caller| adapter.current(pass, caller))
            .transpose()
            .map_err(|error| explain(name, error))?
            .flatten();
        let (requested, exact, reason) = if adapter.model_provided(ladder, lane) {
            (setting, false, "using the configured lane model")
        } else if let Some(model) = current {
            (
                Model::new(model, setting.effort().clone())?,
                true,
                "using the current turn's model",
            )
        } else if self.session.is_some() {
            (
                setting,
                false,
                "using the lane default because no turn model was supplied",
            )
        } else {
            (setting, false, "using the lane default for --host")
        };
        let resolved = adapter
            .readiness(pass, &requested)
            .map_err(|reason| explain(name, reason.into()))?;
        if resolved.effort() != requested.effort() || (exact && resolved.name() != requested.name())
        {
            return Err(format!(
                "{name} changed the selected model or effort. Check the current model and retry"
            )
            .into());
        }
        let alternatives = adapter.stand_ins(&requested);
        let selected = Selected::prepare(adapter, pass, stated, resolved)?;
        Ok(selected
            .with_stand_ins(alternatives)
            .because(reason.to_owned()))
    }
}

pub(super) fn explain(name: &str, error: Cause) -> Cause {
    let Some(reason) = error.downcast_ref::<Unavailable>() else {
        return error;
    };
    let remedy = match reason {
        Unavailable::MissingProgram => "install the pinned client and retry",
        Unavailable::SignedOut => "sign in to the intended account and retry",
        Unavailable::Unapproved => "retry from the intended managed account and workspace",
        Unavailable::UnsupportedModel => {
            "check the active model and the model and effort in tj lanes"
        }
        Unavailable::AtLimit => "retry when the limit resets. Reviews require included allowance",
        Unavailable::Unknown => {
            "verify the active login, workspace and included allowance and retry"
        }
        Unavailable::NoConfinement => {
            "check the pinned client version and disable custom providers, instructions and tools"
        }
    };
    format!("{name} {reason}. {remedy}").into()
}
