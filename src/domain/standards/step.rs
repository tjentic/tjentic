//! One step of an agent's work, before it runs: the files it writes, the commands it runs and the
//! tools it uses.

use std::collections::{BTreeMap, HashMap};

use easy_ext::ext;
use thiserror::Error;

use super::moment::Moment;

/// A word of a command, or what a file holds.
#[ext(StrExt)]
pub(crate) impl str {
    /// The lines of it that the text `before` doesn't have, or has fewer times.
    fn added_to(&self, before: &str) -> String {
        let mut held: HashMap<&str, usize> = HashMap::new();
        for line in before.lines() {
            *held.entry(line).or_default() += 1;
        }
        let mut added = Vec::new();
        for line in self.lines() {
            match held.get_mut(line) {
                Some(left) if *left > 0 => *left -= 1,
                _ => added.push(line),
            }
        }
        added.join("\n")
    }

    /// The name of the program it starts, whatever folder it names it in.
    fn program(&self) -> &str {
        let name = self.rsplit(['/', '\\']).next().unwrap_or(self);
        name.strip_suffix(".exe").unwrap_or(name)
    }
}

/// A command as words, the program first. A word is `None` where only the shell could tell it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Command(Vec<Option<String>>);

impl Command {
    /// The command `words` make.
    pub fn new(words: Vec<Option<String>>) -> Self {
        Self(words)
    }

    /// The words of it that its text tells.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flatten().map(String::as_str)
    }

    /// Whether it starts with the words of `first`, such as `git commit`. Options may stand
    /// between them, each with the value after it, and a word of `first` that starts with `-` may
    /// stand anywhere later.
    pub fn starts_with(&self, first: &str) -> bool {
        let mut first = first.split_whitespace();
        let Some((program, mut rest)) = self.split() else {
            return false;
        };
        if first.next() != Some(program) {
            return false;
        }
        first.all(|word| {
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

    /// The program's name, whatever folder it was named in, and the words after it.
    fn split(&self) -> Option<(&str, &[Option<String>])> {
        let (program, words) = self.0.split_first()?;
        Some((program.as_deref()?.program(), words))
    }
}

/// A tool of a tool server, as `server/tool`, whatever each client calls it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tool(String);

/// The text names no tool of a server.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} names no tool: write its server and its name, as in \"mail/send_message\"")]
pub struct ToolError(String);

impl Tool {
    /// The tool `text` names, as `server/tool`.
    pub fn parse(text: &str) -> Result<Self, ToolError> {
        match text.split_once('/') {
            Some((server, name)) if !server.is_empty() && !name.is_empty() => {
                Ok(Self(text.to_owned()))
            }
            _ => Err(ToolError(text.to_owned())),
        }
    }

    /// It as `server/tool`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A change to one file: the text it adds, never the whole file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Written {
    path: String,
    new: bool,
    added: String,
}

impl Written {
    /// The change to `path`, from the root of the Git repository that holds it with `/` between
    /// its folders, which adds `added`. The file is `new` until the main branch holds it where
    /// the change's own branch left that.
    pub fn new(path: String, new: bool, added: String) -> Self {
        Self { path, new, added }
    }

    /// The file's path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the file is new.
    pub fn is_new(&self) -> bool {
        self.new
    }

    /// The text it adds.
    pub fn added(&self) -> &str {
        &self.added
    }
}

/// What one tool call does, as far as TJ can tell before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Step {
    written: Vec<Written>,
    commands: Vec<Command>,
    tools: Vec<Tool>,
    shown: Vec<Moment>,
}

impl Step {
    /// A step that makes the changes `written`, taken together for each file, and runs
    /// `commands`.
    pub fn new(
        written: impl IntoIterator<Item = Written>,
        commands: impl IntoIterator<Item = Command>,
    ) -> Self {
        let mut files: BTreeMap<String, Written> = BTreeMap::new();
        for change in written {
            if let Some(known) = files.get_mut(&change.path) {
                known.new |= change.new;
                known.added.push('\n');
                known.added.push_str(&change.added);
            } else {
                files.insert(change.path.clone(), change);
            }
        }
        Self {
            written: files.into_values().collect(),
            commands: commands.into_iter().collect(),
            ..Self::default()
        }
    }

    /// It, also using `tool`.
    #[must_use]
    pub fn with_tool(mut self, tool: Tool) -> Self {
        self.tools.push(tool);
        self
    }

    /// It, also showing `moment`, which nothing it writes, runs or uses tells.
    #[must_use]
    pub fn with_moment(mut self, moment: Moment) -> Self {
        self.shown.push(moment);
        self
    }

    /// The changes it makes to files, by path.
    pub fn written(&self) -> &[Written] {
        &self.written
    }

    /// The files it writes, in order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.written.iter().map(Written::path)
    }

    /// The commands it runs.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// The tools it uses.
    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    /// The moments it shows that nothing it writes, runs or uses tells.
    pub(super) fn shown(&self) -> &[Moment] {
        &self.shown
    }
}

#[cfg(test)]
mod tests;
