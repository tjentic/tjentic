//! The skills a project's sessions start with, and those TJ can't give an agent before its work.

use std::sync::{Arc, atomic::AtomicBool};

use thiserror::Error;
use url::Url;

use crate::{
    domain::plugin::Selection,
    folders::{Folders, UnknownError},
    plugins::{
        revisions::{Tree, TreeSkillsError, Unusable},
        upstream::{self, AddressError, PrepareError, Upstream},
    },
    skills::Selected,
};

/// The skills of the plugins a selection pins.
#[derive(Debug, Default)]
pub struct Skills {
    /// Those that aren't always on.
    pub selected: Selected,
    /// Those whose keys TJ can't use.
    pub unusable: Vec<Unusable>,
}

/// A selection's skills can't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// GitHub can't be read at the address given.
    #[error(transparent)]
    Address(#[from] AddressError),
    /// TJ's state folder, which holds its copies of the plugins, isn't known.
    #[error(transparent)]
    State(#[from] UnknownError),
    /// The plugins couldn't be held at their pins.
    #[error(transparent)]
    Prepare(#[from] PrepareError),
    /// A plugin's skills are refused, as a session refuses them.
    #[error(transparent)]
    Skills(#[from] TreeSkillsError),
}

impl Skills {
    /// Those of `selection`, read from TJ's copies, which are got from GitHub, through `api` where a
    /// development build is given one, when TJ hasn't them yet.
    pub fn read(
        selection: Selection,
        folders: &Folders,
        api: Option<&Url>,
    ) -> Result<Self, ReadError> {
        if selection.marketplace().is_none() {
            return Ok(Self::default());
        }
        // The commands that read them handle no Ctrl-C, so the terminal's ends them at once.
        let stop = Arc::new(AtomicBool::new(false));
        let upstream = Upstream::new(api, &selection, &stop)?;
        let prepared = upstream::prepare(selection, folders.state()?, &upstream, &stop)?;
        let mut listed = Vec::new();
        let mut unusable = Vec::new();
        for copy in &prepared.replicas {
            let skills = Tree::new(copy.revision().clone(), copy.folder()).skills()?;
            listed.extend(skills.listed);
            unusable.extend(skills.unusable);
        }
        Ok(Self {
            selected: Selected::new(listed),
            unusable,
        })
    }

    /// What to say of the skills an agent has only by opening them itself, a line each. Empty where
    /// every skill says when it loads.
    pub fn unenforced(&self) -> Vec<String> {
        let silent: Vec<String> = self
            .selected
            .iter()
            .filter(|skill| skill.coverage().is_empty())
            .map(ToString::to_string)
            .filter(|skill| {
                !self
                    .unusable
                    .iter()
                    .any(|unusable| unusable.skill() == skill)
            })
            .collect();
        let silent = (!silent.is_empty()).then(|| {
            format!(
                "these skills don't say when they load, so an agent has to open each itself: {}",
                silent.join(", ")
            )
        });
        let unusable = self.unusable.iter().map(ToString::to_string);
        unusable.chain(silent).collect()
    }
}
