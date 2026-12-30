//! Turns a configured terminal command into a launch command for a handoff recipient.

use std::ffi::OsString;

use thiserror::Error;

use super::{Tab, Terminal, script::SliceExt as _};

/// Where the recipient's command goes in a template.
const COMMAND: &str = "{command}";

/// A command of the user's that opens a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    program: String,
    arguments: Vec<String>,
}

/// Why a command can't open a tab.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// It names no program.
    #[error("the command names no program")]
    NoProgram,
    /// Nothing says where the recipient's command goes, so the tab would run none.
    #[error("no argument of the command holds {COMMAND}, the recipient's command")]
    NoCommand,
}

impl Template {
    /// The command `words`, a program and its arguments. `{command}` stands for the recipient's
    /// command: an argument that is only that becomes one argument for each of its words, and
    /// within a longer one it is quoted as a POSIX shell reads it.
    pub fn parse(words: Vec<String>) -> Result<Self, ParseError> {
        let mut words = words.into_iter();
        let program = words
            .next()
            .filter(|program| !program.trim().is_empty())
            .ok_or(ParseError::NoProgram)?;
        let arguments: Vec<String> = words.collect();
        if !arguments.iter().any(|argument| argument.contains(COMMAND)) {
            return Err(ParseError::NoCommand);
        }
        Ok(Self { program, arguments })
    }
}

impl Terminal for Template {
    fn name(&self) -> &'static str {
        "the [terminal] command"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        let words = tab.script.words();
        let line = words.quoted();
        let arguments = self
            .arguments
            .iter()
            .flat_map(|argument| {
                if argument == COMMAND {
                    words.clone()
                } else {
                    let mut whole = OsString::new();
                    for (index, part) in argument.split(COMMAND).enumerate() {
                        if index > 0 {
                            whole.push(&line);
                        }
                        whole.push(part);
                    }
                    vec![whole]
                }
            })
            .collect();
        (self.program.clone().into(), arguments)
    }

    fn may_stay(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(words: &[&str]) -> Result<Template, ParseError> {
        Template::parse(words.iter().map(|word| (*word).to_owned()).collect())
    }

    #[cfg(unix)]
    #[test]
    fn the_command_alone_becomes_its_words_and_within_an_argument_is_quoted() {
        let opened = |words| super::super::tests::opened(&template(words).unwrap());

        assert_eq!(
            opened(&["wezterm", "--", "{command}"]),
            ["wezterm", "--", "sh", "/s x/id.command"]
        );
        assert_eq!(
            opened(&["sh", "-c", "run {command}"]),
            ["sh", "-c", "run sh '/s x/id.command'"]
        );
    }

    #[test]
    fn a_template_without_a_program_or_the_command_is_refused() {
        assert_eq!(template(&[]), Err(ParseError::NoProgram));
        assert_eq!(template(&[" ", "{command}"]), Err(ParseError::NoProgram));
        assert_eq!(template(&["t", "x"]), Err(ParseError::NoCommand));
    }
}
