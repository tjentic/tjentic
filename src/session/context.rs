//! The host selected once for this launch, independently of the agent driver.

use crate::{
    environment::{
        t3,
        terminal::{self, Renames},
    },
    processes::Ancestor,
};

pub(super) enum Context {
    T3,
    Terminal,
}

impl Context {
    pub(super) fn current() -> Self {
        if t3::thread::is_current() {
            Self::T3
        } else {
            Self::Terminal
        }
    }

    pub(super) fn names_tabs(&self) -> bool {
        matches!(self, Self::Terminal)
    }

    pub(super) fn renames(&self) -> Option<Box<dyn Renames>> {
        match self {
            Self::T3 => None,
            Self::Terminal => terminal::renames(|name| std::env::var_os(name), &Ancestor::all()),
        }
    }
}
