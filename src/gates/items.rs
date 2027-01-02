//! Gates on work items.

pub mod duplicates;
pub mod ownership;

use serde::Deserialize;

use super::Gate;

/// Gates on work items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) duplicates: Gate,
    pub(super) ownership: Gate,
}
