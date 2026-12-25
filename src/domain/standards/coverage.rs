//! What a skill covers: the files and commands that an agent's step may touch only once the
//! agent has the skill's text.

use std::{fmt, path::PathBuf};

use easy_ext::ext;
use thiserror::Error;

use super::{
    SkillNameError, TagName, TwiceError,
    step::{Command, Step},
};
use crate::domain::review::subject::{PathPatterns, PatternError};

/// The files and commands a skill says it covers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Coverage {
    files: PathPatterns,
    commands: Vec<CommandPattern>,
}

/// A skill's patterns can't be used.
#[derive(Debug, Error)]
pub enum ParseError {
    /// A file pattern isn't one a path could match.
    #[error(transparent)]
    File(PatternError),
    /// A file pattern has a brace, which globs here don't expand.
    #[error("{0:?} has a brace, which a pattern doesn't expand: write one pattern for each choice")]
    Braces(String),
    /// A command pattern doesn't start with a program's name.
    #[error(
        "{0:?} covers no command: start with the program's name, without its folder, as in \
         \"git commit\""
    )]
    Command(String),
}

impl Coverage {
    /// The coverage of the globs `files` and the commands `commands`, refusing the first pattern
    /// that could cover nothing.
    pub fn parse<'a>(
        files: impl IntoIterator<Item = &'a str>,
        commands: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, ParseError> {
        let files = files
            .into_iter()
            .map(|pattern| {
                if pattern.contains(['{', '}']) {
                    return Err(ParseError::Braces(pattern.to_owned()));
                }
                Ok(pattern)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            files: PathPatterns::parse(files).map_err(ParseError::File)?,
            commands: commands
                .into_iter()
                .map(CommandPattern::parse)
                .collect::<Result<_, _>>()?,
        })
    }

    /// Its file patterns, as [`Self::parse`] takes them.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.as_strs()
    }

    /// Its command patterns, as [`Self::parse`] takes them.
    pub fn commands(&self) -> impl Iterator<Item = &str> {
        self.commands.iter().map(|pattern| pattern.0.as_str())
    }

    /// What of `step` it covers: each file, and each command by its pattern, since a command's
    /// own words can be long. Empty when it covers nothing of the step.
    pub fn covered<'a>(&'a self, step: &'a Step) -> Vec<&'a str> {
        let files = step.files().filter(|file| self.files.matches(file));
        let commands = self
            .commands
            .iter()
            .filter(|pattern| {
                step.commands()
                    .iter()
                    .any(|command| pattern.covers(command))
            })
            .map(|pattern| pattern.0.as_str());
        files.chain(commands).collect()
    }
}

/// The first words of the commands a skill covers, such as `git commit`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CommandPattern(String);

impl CommandPattern {
    fn parse(text: &str) -> Result<Self, ParseError> {
        match text.split_whitespace().next() {
            Some(program) if !program.starts_with('-') && !program.contains(['/', '\\']) => {
                Ok(Self(text.to_owned()))
            }
            _ => Err(ParseError::Command(text.to_owned())),
        }
    }

    /// Whether `command` starts with its words. Options may stand between them, each with the
    /// value after it, and a word of its own that starts with `-` may stand anywhere later.
    fn covers(&self, command: &Command) -> bool {
        let mut pattern = self.0.split_whitespace();
        let Some((program, mut rest)) = command.split() else {
            return false;
        };
        if pattern.next() != Some(program) {
            return false;
        }
        pattern.all(|word| {
            if word.starts_with('-') {
                return rest.iter().flatten().any(|given| {
                    given
                        .strip_prefix(word)
                        .is_some_and(|value| value.is_empty() || value.starts_with('='))
                });
            }
            let mut after_option = false;
            for (index, given) in rest.iter().enumerate() {
                let given = given.as_deref();
                if given == Some(word) {
                    rest = &rest[index + 1..];
                    return true;
                }
                let option = given.is_some_and(|given| given.starts_with('-'));
                if !option && !after_option {
                    return false;
                }
                // `--name=value` holds its value, so the word after it is the command's own.
                after_option = option && !given.is_some_and(|given| given.contains('='));
            }
            false
        })
    }
}

/// A skill an agent needs before the steps it covers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Covered {
    plugin: TagName,
    name: String,
    file: PathBuf,
    coverage: Coverage,
}

impl Covered {
    /// The skill `name` of `plugin`, whose `SKILL.md` is `file`. Its name goes in a skill's tag,
    /// as [`TagName`] says.
    pub fn new(
        plugin: TagName,
        name: String,
        file: PathBuf,
        coverage: Coverage,
    ) -> Result<Self, SkillNameError> {
        TagName::parse(&name)?;
        Ok(Self {
            plugin,
            name,
            file,
            coverage,
        })
    }

    /// Its plugin's name.
    pub fn plugin(&self) -> &TagName {
        &self.plugin
    }

    /// Its own name, which is its folder's.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its `SKILL.md`.
    pub fn file(&self) -> &std::path::Path {
        &self.file
    }

    /// What it covers.
    pub fn coverage(&self) -> &Coverage {
        &self.coverage
    }
}

/// The covering skills of one session.
#[ext(SliceExt)]
pub(crate) impl [Covered] {
    /// Refuses `found`, the skills of a plugin from another marketplace, when one has the plugin
    /// and skill names of one here, as [`Skills::add`](super::Skills::add) does.
    fn check_names(&self, found: &[Covered]) -> Result<(), TwiceError> {
        let twice = found.iter().find(|new| {
            self.iter()
                .any(|had| (&had.plugin, &had.name) == (&new.plugin, &new.name))
        });
        twice.map_or(Ok(()), |skill| {
            Err(TwiceError {
                plugin: skill.plugin.clone(),
                name: skill.name.clone(),
            })
        })
    }
}

/// `<plugin>:<name>`, as both clients name the skill.
impl fmt::Display for Covered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.plugin, self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(text: &str) -> Command {
        // `?` stands for a word only the shell could tell.
        Command::new(
            text.split_whitespace()
                .map(|word| (word != "?").then(|| word.to_owned()))
                .collect(),
        )
    }

    #[test]
    fn a_command_is_covered_by_its_first_words_whatever_options_stand_between() {
        for (pattern, text, covered) in [
            ("git commit", "git commit -m y", true),
            ("git commit", "git -C x commit -m y", true),
            ("git commit", "git -C ? commit", true),
            ("git commit", "git --no-pager commit", true),
            ("git commit", "git --git-dir=x commit", true),
            ("git commit", "/usr/bin/git commit", true),
            ("git commit", "C:\\Git\\git.exe commit", true),
            ("git commit", "git log --grep commit", false),
            ("git commit", "git --git-dir=x log commit", false),
            ("git commit", "git", false),
            ("git commit", "git ? commit", false),
            ("git commit", "? commit", false),
            ("git commit", "echo git commit", false),
            ("gh pr create", "gh --repo a/b pr create --draft", true),
            ("gh pr create", "gh pr --repo a/b create", true),
            ("gh pr create", "gh pr view create", false),
            ("git checkout -b", "git checkout main -b new", true),
            ("git checkout -b", "git checkout -b new", true),
            ("git checkout -b", "git checkout new", false),
            ("git checkout -b", "git checkout -base", false),
            ("cargo --locked test", "cargo test --locked", true),
            ("gh api --method", "gh api x --method=POST", true),
            ("cargo", "cargo", true),
        ] {
            let coverage = Coverage::parse([], [pattern]).unwrap();
            let step = Step::new([], [command(text)]);
            let found = coverage.covered(&step);
            let expected: &[&str] = if covered { &[pattern] } else { &[] };
            assert_eq!(found, expected, "{pattern:?} on {text:?}");
        }
    }

    #[test]
    fn a_file_is_covered_by_a_glob_over_its_path_from_the_repository_s_root() {
        for (pattern, file, covered) in [
            ("docs/**/*.md", "docs/README.md", true),
            ("docs/**/*.md", "docs/a/b/README.md", true),
            ("docs/**/*.md", "src/docs/README.md", false),
            ("**/*.rs", "main.rs", true),
            ("src/*.rs", "src/cli/hook.rs", false),
            (".github/workflows/*.yml", ".github/workflows/ci.yml", true),
            ("*.MD", "README.md", false),
        ] {
            let coverage = Coverage::parse([pattern], []).unwrap();
            let step = Step::new([file.to_owned()], []);
            assert_eq!(
                coverage.covered(&step) == [file],
                covered,
                "{pattern:?} on {file:?}"
            );
        }
    }

    #[test]
    fn a_pattern_that_could_cover_nothing_is_refused() {
        for file in [
            "",
            "/src/*.rs",
            "src/",
            "a/../b",
            "src/**.rs",
            "[",
            "*.{md,rs}",
        ] {
            assert!(Coverage::parse([file], []).is_err(), "{file:?}");
        }
        for command in ["", "  ", "--force", "/usr/bin/git commit"] {
            assert!(
                matches!(Coverage::parse([], [command]), Err(ParseError::Command(_))),
                "{command:?}"
            );
        }
    }

    #[test]
    fn a_coverage_s_patterns_read_back_as_the_same_coverage() {
        let coverage = Coverage::parse(["docs/**", "AGENTS.md"], ["git commit"]).unwrap();

        let again = Coverage::parse(coverage.files(), coverage.commands()).unwrap();

        assert_eq!(again, coverage);
    }
}
