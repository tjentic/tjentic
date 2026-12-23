use std::ffi::OsString;

use easy_ext::ext;
use thiserror::Error;

use super::{Tab, Terminal};

/// Where the command goes in a template.
const COMMAND: &str = "{command}";

/// A command of the user's that opens a tab in a terminal TJ has no adapter for.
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
    /// The command `words`, a program and its arguments. In an argument, `{folder}` and
    /// `{title}` stand for the tab's, and `{command}` for the recipient's command: an argument
    /// that is only `{command}` becomes one argument for each of its words, and within a longer
    /// one it is quoted as a POSIX shell reads it.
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

/// A command's words.
#[ext(WordsExt)]
pub(super) impl [OsString] {
    /// The words as a POSIX shell reads them back.
    fn quoted(&self) -> String {
        let words: Vec<_> = self.iter().map(|word| word.to_string_lossy()).collect();
        shlex::try_join(words.iter().map(AsRef::as_ref))
            .expect("a program's path, arguments and variables hold no NUL")
    }
}

impl Terminal for Template {
    fn name(&self) -> &'static str {
        "the [terminal] command"
    }

    fn command(&self, tab: &Tab<'_>) -> (OsString, Vec<OsString>) {
        let command = tab.command_with_environment();
        let folder = tab.folder.to_string_lossy();
        let line = command.quoted();
        let mut arguments = Vec::new();
        for argument in &self.arguments {
            if argument == COMMAND {
                arguments.extend(command.iter().cloned());
                continue;
            }
            // One pass, so a title or folder that holds a placeholder stays as it is.
            let mut filled = String::new();
            let mut rest = argument.as_str();
            while let Some(start) = rest.find('{') {
                filled.push_str(&rest[..start]);
                rest = &rest[start..];
                let (placeholder, value) = [
                    ("{folder}", &*folder),
                    ("{title}", tab.title),
                    (COMMAND, &line),
                ]
                .into_iter()
                .find(|(placeholder, _)| rest.starts_with(placeholder))
                .unwrap_or(("{", "{"));
                filled.push_str(value);
                rest = &rest[placeholder.len()..];
            }
            filled.push_str(rest);
            arguments.push(filled.into());
        }
        (self.program.clone().into(), arguments)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn template(words: &[&str]) -> Result<Template, ParseError> {
        Template::parse(words.iter().map(|word| (*word).to_owned()).collect())
    }

    /// The arguments `words` give for a tab titled `title`.
    fn filled(words: &[&str], title: &str) -> Vec<OsString> {
        let tab = Tab {
            folder: Path::new("/w x"),
            title,
            command: &["tj".into(), "a b".into()],
            environment: &[],
        };
        template(words).unwrap().command(&tab).1
    }

    #[test]
    fn a_command_alone_becomes_its_words_and_within_an_argument_is_quoted() {
        assert_eq!(
            filled(&["wezterm", "--cwd={folder}", "--", "{command}"], "T"),
            ["--cwd=/w x", "--", "tj", "a b"]
        );
        assert_eq!(
            filled(&["sh", "-c", "run {command} {x}"], "T"),
            ["-c", "run tj 'a b' {x}"]
        );
    }

    #[test]
    fn a_title_that_holds_a_placeholder_is_not_filled_in() {
        assert_eq!(
            filled(&["t", "{title}|{folder}", "{command}"], "{folder}")[0],
            "{folder}|/w x"
        );
    }

    #[cfg(unix)]
    #[test]
    fn env_sets_the_variables() {
        let template = template(&["t", "{command}"]).unwrap();

        assert_eq!(
            super::super::tests::opened(&template),
            ["t", "env", "PATH=/bin:/a b", "tj", "claude"]
        );
    }

    #[test]
    fn a_template_without_a_program_or_the_command_is_refused() {
        assert_eq!(template(&[]), Err(ParseError::NoProgram));
        assert_eq!(template(&[" ", "{command}"]), Err(ParseError::NoProgram));
        assert_eq!(template(&["t", "{title}"]), Err(ParseError::NoCommand));
    }
}
