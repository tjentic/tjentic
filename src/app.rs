//! How TJ interacts with the application hosting a session.

use crate::{domain::session::Terminal, session::presence::Presence};

mod t3code;

/// The app thread hosting this invocation, if any.
pub(crate) fn current() -> Option<Terminal> {
    t3code::current()
}

/// A terminal has no app status. An unreachable app has an unknown status.
pub(crate) fn presence(host: &Terminal) -> Option<Presence> {
    t3code::presence(host)
}

/// App-specific variables a new terminal must never inherit from its sender.
pub const SESSION_VARIABLES: [&str; 2] = t3code::SESSION_VARIABLES;
