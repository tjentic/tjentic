//! Gates on pull requests.

pub mod overlap;

use serde::Deserialize;

use super::Gate;

/// Gates on pull requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) overlap: Gate,
}
