//! What a skill covers: the work an agent may do only once it has the skill's text, as the
//! skill's author writes it under `metadata` in its `SKILL.md`.

use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use strum::VariantNames as _;
use thiserror::Error;

use super::{
    SkillNameError, TagName,
    moment::Moment,
    step::{Step, Tool, Written},
};
use crate::domain::review::subject::{PathPatterns, PatternError};

/// What a skill says it covers, as its author wrote it. Any one of them that matches brings it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Keys {
    /// Globs over the files it covers, from the root of their repository.
    pub files: Vec<String>,
    /// Globs over the files it covers only when they are new.
    pub new_files: Vec<String>,
    /// For each glob, the texts that bring it when they are added to such a file.
    pub text: BTreeMap<String, Vec<String>>,
    /// The first words of the commands it covers.
    pub commands: Vec<String>,
    /// Globs over the tools it covers, as `server/tool`.
    pub tools: Vec<String>,
    /// The names of the moments it covers.
    pub moments: Vec<String>,
    /// The words of a user that bring it.
    pub phrases: Vec<String>,
}

/// What a skill covers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Coverage {
    keys: Keys,
    files: PathPatterns,
    new_files: PathPatterns,
    text: Vec<(PathPatterns, Vec<String>)>,
    tools: Vec<ToolPattern>,
    moments: Vec<Moment>,
}

/// A glob over tools.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ToolPattern {
    written: glob::Pattern,
    /// It as it matches a tool whose client writes each mark in a name as `_`, as
    /// [Codex does](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/codex-mcp/src/mcp/mod.rs#L651).
    plain: glob::Pattern,
}

/// Work, however its caller saw it.
#[derive(Debug, Clone, Copy)]
pub enum Work<'a> {
    /// What an agent is about to do.
    Step(&'a Step),
    /// What its user wrote.
    Message(&'a str),
    /// What is already written, such as a pull request's files. A command, a tool, a moment or a
    /// phrase leaves nothing there.
    Change(&'a [Written]),
}

/// Why some work needs a skill: what of its keys the work matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason<'a> {
    /// The file at `path` matches `pattern`.
    File {
        /// The file.
        path: &'a str,
        /// The skill's glob.
        pattern: &'a str,
    },
    /// The change to `path` adds `text`.
    Text {
        /// The file.
        path: &'a str,
        /// The skill's text.
        text: &'a str,
    },
    /// A command starts with these words.
    Command(&'a str),
    /// A tool matches this glob.
    Tool(&'a str),
    /// It shows this moment.
    Moment(Moment),
    /// A message holds these words.
    Phrase(&'a str),
}

/// A skill's keys can't be used.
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
    /// A text is blank or runs over a line, so no added line could hold it.
    #[error("{0:?} is no text a line could hold: write part of one line, as in \"#[test]\"")]
    Text(String),
    /// A glob comes with no text.
    #[error("{0:?} comes with no text: write one, or cover the files themselves")]
    NoText(String),
    /// A tool pattern doesn't name a server and a tool.
    #[error("{0:?} names no tool: write its server and its name, as in \"mail/send_*\"")]
    Tool(String),
    /// There is no such moment.
    #[error("no moment is called {0:?}: they are {names}", names = Moment::VARIANTS.join(", "))]
    Moment(String),
    /// A phrase holds no word.
    #[error("{0:?} is no phrase a message could hold: write its words, as in \"why did\"")]
    Phrase(String),
}

impl Coverage {
    /// What `keys` cover, refusing the first that could cover nothing.
    pub fn parse(keys: Keys) -> Result<Self, ParseError> {
        let text = keys
            .text
            .iter()
            .map(|(glob, texts)| {
                if texts.is_empty() {
                    return Err(ParseError::NoText(glob.clone()));
                }
                let bad = |text: &&String| text.trim().is_empty() || text.contains(['\n', '\r']);
                match texts.iter().find(bad) {
                    Some(text) => Err(ParseError::Text(text.clone())),
                    None => Ok((Self::paths([glob])?, texts.clone())),
                }
            })
            .collect::<Result<_, _>>()?;
        if let Some(words) = keys.commands.iter().find(|words| !words.names_program()) {
            return Err(ParseError::Command(words.clone()));
        }
        let tools = keys
            .tools
            .iter()
            .map(|tool| ToolPattern::parse(tool).ok_or_else(|| ParseError::Tool(tool.clone())))
            .collect::<Result<_, _>>()?;
        let moments = keys
            .moments
            .iter()
            .map(|name| name.parse().map_err(|_| ParseError::Moment(name.clone())))
            .collect::<Result<_, _>>()?;
        if let Some(phrase) = keys.phrases.iter().find(|phrase| phrase.said().is_empty()) {
            return Err(ParseError::Phrase(phrase.clone()));
        }
        Ok(Self {
            files: Self::paths(&keys.files)?,
            new_files: Self::paths(&keys.new_files)?,
            text,
            tools,
            moments,
            keys,
        })
    }

    fn paths<'a>(globs: impl IntoIterator<Item = &'a String>) -> Result<PathPatterns, ParseError> {
        let globs: Vec<&str> = globs.into_iter().map(String::as_str).collect();
        if let Some(glob) = globs.iter().find(|glob| glob.contains(['{', '}'])) {
            return Err(ParseError::Braces((*glob).to_owned()));
        }
        PathPatterns::parse(globs).map_err(ParseError::File)
    }

    /// What its author wrote, as [`Self::parse`] takes it.
    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    /// Whether it covers nothing, so that an agent has the skill only by opening it.
    pub fn is_empty(&self) -> bool {
        self.keys == Keys::default()
    }

    /// Whether an agent that lost the skill's text is sure to be given it by a later step, before
    /// it next needs it. A file is new, and a text added, only once, and no one need say a phrase
    /// again.
    pub fn returns(&self) -> bool {
        let Keys {
            files: _,
            new_files,
            text,
            commands: _,
            tools: _,
            moments: _,
            phrases,
        } = &self.keys;
        !self.is_empty()
            && new_files.is_empty()
            && text.is_empty()
            && phrases.is_empty()
            && self.moments.iter().all(|moment| moment.returns())
    }

    /// Whether a step can bring it, as anything it covers but a phrase can.
    pub fn is_for_steps(&self) -> bool {
        let steps = Keys {
            phrases: Vec::new(),
            ..self.keys.clone()
        };
        steps != Keys::default()
    }

    /// Whether a message can bring it. One may start the client's own review.
    pub fn hears(&self) -> bool {
        !self.keys.phrases.is_empty() || self.moments.contains(&Moment::Review)
    }

    /// Whether it covers the file at `path` only while that is new.
    pub fn asks_if_new(&self, path: &str) -> bool {
        self.new_files.matches(path)
    }

    /// The texts that bring it when they are added to the file at `path`.
    pub fn texts(&self, path: &str) -> impl Iterator<Item = &str> {
        let files = self
            .text
            .iter()
            .filter(move |(files, _)| files.matches(path));
        files.flat_map(|(_, texts)| texts).map(String::as_str)
    }

    /// What of `work` it covers. Empty when it covers none of it.
    pub fn covered<'a>(&'a self, work: &Work<'a>) -> Vec<Reason<'a>> {
        match *work {
            Work::Step(step) => self.taken(step),
            Work::Message(message) => self.heard(message),
            Work::Change(written) => self.changed(written),
        }
    }

    fn taken<'a>(&'a self, step: &'a Step) -> Vec<Reason<'a>> {
        let commands = self.keys.commands.iter().filter(|words| {
            let mut commands = step.commands().iter();
            commands.any(|command| command.starts_with(words))
        });
        let tools = self.tools.iter().filter(|pattern| {
            let mut tools = step.tools().iter();
            tools.any(|tool| pattern.matches(tool))
        });
        let moments = self.moments.iter().filter(|moment| moment.shown_by(step));
        let mut covered = self.changed(step.written());
        covered.extend(commands.map(|words| Reason::Command(words)));
        covered.extend(tools.map(|pattern| Reason::Tool(pattern.written.as_str())));
        covered.extend(moments.map(|moment| Reason::Moment(*moment)));
        covered
    }

    fn changed<'a>(&'a self, written: &'a [Written]) -> Vec<Reason<'a>> {
        let reason = |change: &'a Written| {
            let path = change.path();
            let new = || self.new_files.matching(path).filter(|_| change.is_new());
            if let Some(pattern) = self.files.matching(path).or_else(new) {
                return Some(Reason::File { path, pattern });
            }
            let text = self
                .texts(path)
                .find(|text| change.added().contains(text))?;
            Some(Reason::Text { path, text })
        };
        written.iter().filter_map(reason).collect()
    }

    /// The phrases `message` holds as whole words, in any case.
    fn heard(&self, message: &str) -> Vec<Reason<'_>> {
        let said = message.said();
        let phrases = self.keys.phrases.iter().filter(|phrase| {
            let phrase = phrase.said();
            said.windows(phrase.len()).any(|words| words == phrase)
        });
        phrases.map(|phrase| Reason::Phrase(phrase)).collect()
    }
}

impl ToolPattern {
    /// The pattern `text`, or `None` where it names no server and tool.
    fn parse(text: &str) -> Option<Self> {
        let (server, name) = text.split_once('/')?;
        if server.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self {
            written: glob::Pattern::new(text).ok()?,
            plain: glob::Pattern::new(&text.replace(['-', '.', ' '], "_")).ok()?,
        })
    }

    fn matches(&self, tool: &Tool) -> bool {
        let apart = glob::MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: false,
        };
        let mut patterns = [&self.written, &self.plain].into_iter();
        patterns.any(|pattern| pattern.matches_with(tool.as_str(), apart))
    }
}

impl Reason<'_> {
    /// What the skill's author wrote that brings it.
    pub fn key(&self) -> String {
        match self {
            Self::File { pattern, .. } => (*pattern).to_owned(),
            Self::Text { text, .. } => format!("{text:?}"),
            Self::Command(_) | Self::Tool(_) | Self::Moment(_) | Self::Phrase(_) => {
                self.to_string()
            }
        }
    }
}

/// The part of the work that needs the skill, as an agent is told it.
impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File { path, .. } => f.write_str(path),
            Self::Text { path, text } => write!(f, "{text:?} in {path}"),
            Self::Command(text) | Self::Tool(text) => f.write_str(text),
            Self::Moment(moment) => write!(f, "{moment}"),
            Self::Phrase(phrase) => write!(f, "{phrase:?}"),
        }
    }
}

/// What a skill's author or a user wrote.
#[ext(StrExt)]
impl str {
    /// Whether it starts with a program's name, without a folder.
    fn names_program(&self) -> bool {
        let program = self.split_whitespace().next();
        program.is_some_and(|name| !name.starts_with('-') && !name.contains(['/', '\\']))
    }

    /// Its words in lower case, without the marks around them. An apostrophe inside a word stays,
    /// curly or straight.
    fn said(&self) -> Vec<String> {
        self.replace('’', "'")
            .split(|char: char| !(char.is_alphanumeric() || char == '\''))
            .map(|word| word.trim_matches('\'').to_lowercase())
            .filter(|word| !word.is_empty())
            .collect()
    }
}

/// A skill that isn't always on, which an agent opens from its client's list, or needs before the
/// work it covers, if it covers any.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Listed {
    plugin: TagName,
    name: String,
    file: PathBuf,
    coverage: Coverage,
}

impl Listed {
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
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// What it covers.
    pub fn coverage(&self) -> &Coverage {
        &self.coverage
    }
}

/// `<plugin>:<name>`, as both clients name the skill.
impl fmt::Display for Listed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.plugin, self.name)
    }
}

#[cfg(test)]
mod tests;
