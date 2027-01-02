//! Gates on a project's skills.

pub mod unchecked;
pub mod unread;

use serde::Deserialize;

use super::Gate;

/// Gates on a project's skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) unchecked: Gate,
    pub(super) unread: Gate,
}
