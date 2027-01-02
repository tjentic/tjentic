//! The two examples a skill's author gives to show that its keys say what they meant.

use std::fmt;

use thiserror::Error;

use super::{
    coverage::{Coverage, Work},
    step::{Command, Step, Tool, Written},
};

/// Work a skill must come with, and work it must not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    loads_on: Example,
    not_on: Example,
}

/// Work an author gives as an example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Example {
    /// An agent takes this step.
    Step {
        /// The step in words, such as `writing prices.csv`.
        said: String,
        /// What the step does.
        step: Step,
    },
    /// An agent's user writes this message.
    Message(String),
}

/// A skill's keys and its proof disagree.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Mismatch {
    /// Its keys don't bring it where it should load.
    #[error("loads-on: {0} doesn't bring this skill")]
    Missed(String),
    /// Its keys bring it where it shouldn't load.
    #[error("not-on: {0} brings this skill")]
    TooWide(String),
}

impl Proof {
    /// The proof that a skill loads on `loads_on` and not on `not_on`.
    pub fn new(loads_on: Example, not_on: Example) -> Self {
        Self { loads_on, not_on }
    }

    /// Whether `coverage` brings its skill on the one and not on the other.
    pub fn test(&self, coverage: &Coverage) -> Result<(), Mismatch> {
        if coverage.covered(&self.loads_on.work()).is_empty() {
            return Err(Mismatch::Missed(self.loads_on.to_string()));
        }
        if !coverage.covered(&self.not_on.work()).is_empty() {
            return Err(Mismatch::TooWide(self.not_on.to_string()));
        }
        Ok(())
    }
}

impl Example {
    /// An agent writes the file at `path` and adds `text` to it, if any.
    pub fn writing(path: String, text: Option<&str>) -> Self {
        Self::written("writing", path, false, text)
    }

    /// An agent creates the file at `path`, which holds `text`, if any.
    pub fn creating(path: String, text: Option<&str>) -> Self {
        Self::written("creating", path, true, text)
    }

    fn written(doing: &str, path: String, new: bool, text: Option<&str>) -> Self {
        let added = text.map_or(String::new(), |text| format!(" with {text:?}"));
        Self::Step {
            said: format!("{doing} {path}{added}"),
            step: Step::new(
                [Written::new(path, new, text.unwrap_or_default().to_owned())],
                [],
            ),
        }
    }

    /// An agent runs `command`, which starts `programs`.
    pub fn running(command: &str, programs: impl IntoIterator<Item = Command>) -> Self {
        Self::Step {
            said: format!("running {command:?}"),
            step: Step::new([], programs),
        }
    }

    /// An agent uses `tool`, which stands for `commands`.
    pub fn using(tool: Tool, commands: impl IntoIterator<Item = Command>) -> Self {
        Self::Step {
            said: format!("using {}", tool.as_str()),
            step: Step::new([], commands).with_tool(tool),
        }
    }

    /// The work it is.
    pub fn work(&self) -> Work<'_> {
        match self {
            Self::Step { step, .. } => Work::Step(step),
            Self::Message(text) => Work::Message(text),
        }
    }
}

impl fmt::Display for Example {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Step { said, .. } => f.write_str(said),
            Self::Message(text) => write!(f, "the message {text:?}"),
        }
    }
}

#[cfg(test)]
mod tests;
