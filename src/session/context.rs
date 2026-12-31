//! Identifies the launch host and determines whether TJ may rename a terminal tab.

use crate::{
    app,
    domain::session::{Caller, Host},
    processes::Ancestor,
    terminal::{self, Renames},
};

/// The host of the current invocation.
#[derive(Clone)]
pub struct Context(Option<Host>);

impl Context {
    /// The recorded host of the tool's calling conversation.
    pub fn recorded(host: Option<Host>) -> Self {
        Self(host)
    }

    /// Resolve the host once, before dispatching a command.
    pub fn current() -> Self {
        Self(app::current())
    }

    /// None: a subagent works out of sight of the app or tab that shows its parent.
    pub(super) fn apart() -> Self {
        Self(None)
    }

    /// The host to associate with this conversation, if known.
    pub fn host(&self) -> Option<&Host> {
        self.0.as_ref()
    }

    /// Whether a person ran this command, so TJ may ask them a question. An agent can have a
    /// terminal too, and would answer for them.
    pub fn is_person(&self, caller: &Caller) -> bool {
        caller.client().is_none() && self.0.is_none()
    }

    pub(super) fn names_tabs(&self) -> bool {
        self.0.is_none()
    }

    pub(super) fn renames(&self) -> Option<Box<dyn Renames>> {
        self.names_tabs()
            .then(|| terminal::renames(|name| std::env::var_os(name), &Ancestor::all()))
            .flatten()
    }
}
