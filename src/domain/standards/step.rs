//! One step of an agent's work, before it runs: the files it writes and the commands it runs.

use std::collections::BTreeSet;

/// A command as words, the program first. A word is `None` where only the shell could tell it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Command(Vec<Option<String>>);

impl Command {
    /// The command `words` make.
    pub fn new(words: Vec<Option<String>>) -> Self {
        Self(words)
    }

    /// The program's name, whatever folder it was named in, and the words after it.
    pub(super) fn split(&self) -> Option<(&str, &[Option<String>])> {
        let (program, words) = self.0.split_first()?;
        let name = program.as_deref()?.rsplit(['/', '\\']).next()?;
        Some((name.strip_suffix(".exe").unwrap_or(name), words))
    }
}

/// What one tool call does, as far as TJ can tell before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Step {
    files: BTreeSet<String>,
    commands: Vec<Command>,
}

impl Step {
    /// A step that writes `files`, each from the root of the Git repository that holds it with
    /// `/` between its folders, and runs `commands`.
    pub fn new(
        files: impl IntoIterator<Item = String>,
        commands: impl IntoIterator<Item = Command>,
    ) -> Self {
        Self {
            files: files.into_iter().collect(),
            commands: commands.into_iter().collect(),
        }
    }

    /// The files it writes, in order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// The commands it runs.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }
}
