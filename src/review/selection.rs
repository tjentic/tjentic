//! Choose a registered agent only when a new review actually needs one.

use super::{
    Pass,
    adapter::{Adapter, Selected},
};
use crate::domain::{
    lane::{Ladder, Lane},
    review::ports::Cause,
};

/// What is known about the calling session. An unidentified model is distinct from a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Active<'a> {
    /// The calling agent.
    pub agent: &'a str,
    /// The active turn's model when known.
    pub model: Option<&'a str>,
}

/// Resolve an explicit host against TJ's own registry, before fetching the pull request.
pub fn named<'a>(adapters: &'a [Box<dyn Adapter>], host: &str) -> Result<&'a dyn Adapter, Cause> {
    adapters
        .iter()
        .map(AsRef::as_ref)
        .find(|agent| agent.name() == host)
        .ok_or_else(|| {
            let names = adapters
                .iter()
                .map(|agent| agent.name())
                .collect::<Vec<_>>()
                .join(", ");
            format!("no confined reviewer named {host:?}; choose --host from: {names}").into()
        })
}

/// A shell names its reviewer. Until another agent meets the confinement boundary, the
/// single registered reviewer also handles reviews from a session.
pub fn select<'a>(
    adapters: &'a [Box<dyn Adapter>],
    host: Option<&str>,
    active: Option<Active<'_>>,
    lane: Lane,
    ladder: &Ladder,
    pass: &Pass,
) -> Result<Selected<'a>, Cause> {
    let adapter = match (host, active, adapters) {
        (_, Some(_), [only]) if host.is_none_or(|name| name == only.name()) => only.as_ref(),
        (_, Some(_), _) => return Err("cannot verify the calling session's review model".into()),
        (Some(host), None, _) => named(adapters, host)?,
        (None, None, _) => return Err("pass --host to name the reviewer in a shell".into()),
    };
    let model = adapter
        .default_model(ladder, lane)
        .ok_or_else(|| format!("{} has no model for review lane {lane}", adapter.name()))?;
    let alternatives = adapter.stand_ins(&model);
    let resolved = adapter.readiness(pass, &model)?;
    let selected = Selected::prepare(adapter, pass, lane, resolved)?;
    Ok(selected.with_stand_ins(alternatives))
}
