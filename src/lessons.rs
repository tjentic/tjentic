//! The one lesson TJ offers on each finished change, so nobody has to remember to.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use crate::domain::{forge::PullRef, review::Skill};

/// What tells an agent to offer its user the lesson on a pull request.
#[derive(Debug)]
pub struct Offer<'a> {
    /// The skill that teaches it.
    pub skill: &'a Skill,
    /// The finished change.
    pub pull: &'a PullRef,
}

impl fmt::Display for Offer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { skill, pull } = self;
        write!(
            f,
            "TJ offers the user one lesson on this change, now that its review passed. End your \
             report of the change to them with this line:\n\
             To learn how this change works, start a new chat with: Use {skill} to teach me the \
             change in {pull}"
        )
    }
}

/// Where this computer keeps that a pull request's lesson was offered: an empty file, there once
/// it was. Whoever reads and sets it holds the pull request's turn to be reviewed.
#[derive(Debug)]
pub struct Offered(PathBuf);

impl Offered {
    /// The file in TJ's `state` folder for `pull`.
    pub fn new(state: &Path, pull: &PullRef) -> Self {
        let repository = pull.repository();
        Self(state.join("lessons").join(format!(
            "{}+{}-{}",
            repository.owner(),
            repository.name(),
            pull.number()
        )))
    }

    /// Whether the lesson was offered.
    pub fn is_set(&self) -> io::Result<bool> {
        self.0.try_exists()
    }

    /// Keep that it was offered.
    pub fn set(&self) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.0, [])
    }
}
