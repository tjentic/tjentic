//! What a pull request is held to before it can merge.

use std::{collections::BTreeSet, error::Error};

use super::Applied;
use crate::{
    domain::{forge::Oid, standards},
    gates::{Mode, ReadError, Settings},
    plugins::revisions::{self, Tree},
    skills::Selected,
    worktree::Worktree,
};

/// The mode the base branch sets at its `tip`, in `repository`, and why what sets it can't be read.
/// Where the base branch isn't the default one, `main` is the clone whose main branch also counts,
/// and the stricter of the two holds, so that no branch is reviewed under a gate it loosened.
/// Nothing is held to a setting that can't be read.
pub fn mode(repository: &Worktree, tip: &Oid, main: Option<&Worktree>) -> (Mode, Vec<ReadError>) {
    let base = Settings::read_at(repository, tip, "the base branch");
    let mut mode = Mode::Off;
    let mut failures = Vec::new();
    for settings in [Some(base), main.map(Settings::read)].into_iter().flatten() {
        match settings {
            Ok(settings) => mode = mode.stricter(settings.unchecked_skills()),
            Err(error) => failures.push(error),
        }
    }
    (mode, failures)
}

/// The skills of the plugins a review applies.
#[derive(Debug, Default)]
pub struct Skills {
    always_on: BTreeSet<String>,
    selected: Selected,
    failures: Vec<Box<dyn Error + Send + Sync>>,
}

impl Skills {
    /// Those in `trees`. No file needs one whose text can't be read, since no agent could be given
    /// it.
    pub fn of(trees: &[Tree]) -> Self {
        let mut skills = Self::default();
        let mut listed = Vec::new();
        for tree in trees {
            match tree.skills() {
                Ok(read) => {
                    let always_on = standards::Skills::new(read.always_on);
                    skills.always_on.extend(always_on.names());
                    for unusable in read.unusable {
                        skills.failures.push(unusable.into());
                    }
                    for skill in read.listed {
                        match revisions::text(&skill) {
                            Ok(_) => listed.push(skill),
                            Err(error) => skills.failures.push(error.into()),
                        }
                    }
                }
                Err(error) => skills.failures.push(error.into()),
            }
        }
        skills.selected = Selected::new(listed);
        skills
    }

    /// Whether one of them is needed for the file at `path` when some text is added to it.
    pub fn asks_for_text(&self, path: &str) -> bool {
        self.selected.asks_for_text(path)
    }

    /// What each applies to.
    pub fn applied(&self) -> Applied<'_> {
        Applied {
            always_on: &self.always_on,
            selected: &self.selected,
        }
    }

    /// Why each that can't be read can't.
    pub fn failures(&self) -> &[Box<dyn Error + Send + Sync>] {
        &self.failures
    }
}
