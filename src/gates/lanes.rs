//! Gates on the lane a session's work runs on.

pub mod code;

use serde::Deserialize;

use super::Gate;

/// Gates on the lane a session's work runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) code: Gate,
}
