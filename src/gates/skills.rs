//! Gates on a project's skills.

pub mod unchecked;
pub mod unread;

use serde::Deserialize;

use super::{Gate, Mode};

/// Gates on a project's skills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    pub(super) unchecked: Gate,
    pub(super) unread: Unread,
}

/// The gate before work whose skills its agent hasn't read, which alone refuses unless it is set
/// otherwise: a warning would leave the work done without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Unread {
    pub(super) mode: Mode,
}

impl Default for Unread {
    fn default() -> Self {
        Self { mode: Mode::Refuse }
    }
}
