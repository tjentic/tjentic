//! The host selected once for this launch, independently of the agent driver.

use crate::{
    app,
    domain::session::Terminal,
    processes::Ancestor,
    terminal::{self, Renames},
};

/// The host of the current invocation.
#[derive(Clone)]
pub struct Context(Option<Terminal>);

impl Context {
    /// Resolve the host once, before dispatching a command.
    pub fn current() -> Self {
        Self(app::current())
    }

    /// None: a subagent works out of sight of the app or tab that shows its parent.
    pub(super) fn apart() -> Self {
        Self(None)
    }

    /// The app thread to associate with this conversation, if known.
    pub fn host(&self) -> Option<&Terminal> {
        self.0.as_ref()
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
