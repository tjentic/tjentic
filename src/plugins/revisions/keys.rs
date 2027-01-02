//! The keys under a skill's `metadata` that say what it covers, and the two examples that prove
//! them, as `docs/skill-format/README.md` gives them to a publisher.

use std::collections::BTreeMap;

use serde::{Deserialize, de::IgnoredAny};
use thiserror::Error;

use crate::{
    domain::standards::{
        coverage::{self, Coverage, Keys},
        proof::{Example, Proof},
        step::{Tool, ToolError},
    },
    plugins::format::running,
};

/// The keys TJ reads that start with `covers-`, and the proof's.
pub(super) const KEYS: [&str; 9] = [
    "covers-files",
    "covers-new-files",
    "covers-text",
    "covers-commands",
    "covers-tools",
    "covers-moments",
    "covers-phrases",
    LOADS_ON,
    NOT_ON,
];
const LOADS_ON: &str = "loads-on";
const NOT_ON: &str = "not-on";

/// What each key that lists patterns takes.
const PATTERNS: &str = "a pattern or a list of them";
/// What `covers-text` takes.
const TEXT: &str = "a pattern for each kind of file, each with a text or a list of them";
/// What an example takes.
const EXAMPLE: &str = "one of write, create, run, use or say, and text beside write or create";

/// A skill's keys, as its frontmatter gives them.
#[derive(Default, Deserialize)]
pub(super) struct Covers {
    #[serde(rename = "covers-files", default)]
    files: Patterns,
    #[serde(rename = "covers-new-files", default)]
    new_files: Patterns,
    #[serde(rename = "covers-text", default)]
    text: Texts,
    #[serde(rename = "covers-commands", default)]
    commands: Patterns,
    #[serde(rename = "covers-tools", default)]
    tools: Patterns,
    #[serde(rename = "covers-moments", default)]
    moments: Patterns,
    #[serde(rename = "covers-phrases", default)]
    phrases: Patterns,
    #[serde(rename = "loads-on", default)]
    loads_on: Given,
    #[serde(rename = "not-on", default)]
    not_on: Given,
    #[expect(
        clippy::zero_sized_map_values,
        reason = "serde flattens into nothing but a map"
    )]
    #[serde(flatten)]
    others: BTreeMap<String, IgnoredAny>,
}

/// One pattern or a list of them. Anything else, such as a key written without a value, is
/// `Other`, which is refused.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Patterns {
    /// The key isn't there.
    #[default]
    #[serde(skip)]
    Absent,
    One(String),
    Several(Vec<String>),
    Other(IgnoredAny),
}

/// The texts for each kind of file.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Texts {
    /// The key isn't there.
    #[default]
    #[serde(skip)]
    Absent,
    Each(BTreeMap<String, Patterns>),
    Other(IgnoredAny),
}

/// One example of the proof.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Given {
    /// The key isn't there.
    #[default]
    #[serde(skip)]
    Absent,
    Example(Box<Fields>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    write: Option<String>,
    create: Option<String>,
    text: Option<String>,
    run: Option<String>,
    #[serde(rename = "use")]
    tool: Option<String>,
    say: Option<String>,
}

/// A skill's keys, or its proof, can't be used.
#[derive(Debug, Error)]
pub enum KeyError {
    /// A key holds something it doesn't take, or is at the frontmatter's top level.
    #[error("{key} takes {takes}, under metadata")]
    Value {
        /// The key.
        key: &'static str,
        /// What it takes.
        takes: &'static str,
    },
    /// There is no such key.
    #[error("there is no key {0}: fix its name, or update tj if a newer one knows it")]
    Unknown(String),
    /// A key could cover nothing.
    #[error(transparent)]
    Coverage(coverage::ParseError),
    /// An example runs a command that isn't Bash.
    #[error("{key}: {command:?} isn't a command TJ can read: write it as Bash takes it")]
    Command {
        /// The key.
        key: &'static str,
        /// The command.
        command: String,
    },
    /// An example uses a tool whose server it doesn't name.
    #[error("{key}: {source}")]
    Tool {
        /// The key.
        key: &'static str,
        /// Why.
        #[source]
        source: ToolError,
    },
}

impl Patterns {
    /// Those of `key`, none where it isn't there.
    fn read(&self, key: &'static str) -> Result<Vec<String>, KeyError> {
        match self {
            Self::Absent => Ok(Vec::new()),
            Self::One(pattern) => Ok(vec![pattern.clone()]),
            Self::Several(patterns) if !patterns.is_empty() => Ok(patterns.clone()),
            Self::Several(_) | Self::Other(_) => Err(KeyError::Value {
                key,
                takes: PATTERNS,
            }),
        }
    }
}

impl Texts {
    fn read(&self) -> Result<BTreeMap<String, Vec<String>>, KeyError> {
        let key = "covers-text";
        let refused = || KeyError::Value { key, takes: TEXT };
        match self {
            Self::Absent => Ok(BTreeMap::new()),
            Self::Each(texts) if !texts.is_empty() => texts
                .iter()
                .map(|(glob, texts)| {
                    let texts = texts.read(key).map_err(|_| refused())?;
                    Ok((glob.clone(), texts))
                })
                .collect(),
            Self::Each(_) | Self::Other(_) => Err(refused()),
        }
    }
}

impl Given {
    /// The example of `key`, `None` where it isn't there.
    fn read(&self, key: &'static str) -> Result<Option<Example>, KeyError> {
        let refused = || KeyError::Value {
            key,
            takes: EXAMPLE,
        };
        let fields = match self {
            Self::Absent => return Ok(None),
            Self::Example(fields) => fields,
            Self::Other(_) => return Err(refused()),
        };
        let Fields {
            write,
            create,
            text,
            run,
            tool,
            say,
        } = &**fields;
        let example = match (write, create, text, run, tool, say) {
            (Some(path), None, text, None, None, None) => {
                Example::writing(path.clone(), text.as_deref())
            }
            (None, Some(path), text, None, None, None) => {
                Example::creating(path.clone(), text.as_deref())
            }
            (None, None, None, Some(command), None, None) => {
                running(command).ok_or_else(|| KeyError::Command {
                    key,
                    command: command.clone(),
                })?
            }
            (None, None, None, None, Some(tool), None) => {
                Example::using(Tool::parse(tool).map_err(|source| KeyError::Tool { key, source })?)
            }
            (None, None, None, None, None, Some(message)) => Example::Message(message.clone()),
            _ => return Err(refused()),
        };
        Ok(Some(example))
    }
}

impl Covers {
    /// What they cover, as one that `metadata` holds.
    pub(super) fn coverage(&self) -> Result<Coverage, KeyError> {
        if let Some(key) = self.others.keys().find(|key| key.starts_with("covers-")) {
            return Err(KeyError::Unknown(key.clone()));
        }
        let keys = Keys {
            files: self.files.read("covers-files")?,
            new_files: self.new_files.read("covers-new-files")?,
            text: self.text.read()?,
            commands: self.commands.read("covers-commands")?,
            tools: self.tools.read("covers-tools")?,
            moments: self.moments.read("covers-moments")?,
            phrases: self.phrases.read("covers-phrases")?,
        };
        Coverage::parse(keys).map_err(KeyError::Coverage)
    }

    /// The proof of them: its example that must load the skill and the one that must not, where
    /// each is there.
    pub(super) fn proof(&self) -> Result<Option<Proof>, KeyError> {
        let loads_on = self.loads_on.read(LOADS_ON)?;
        let not_on = self.not_on.read(NOT_ON)?;
        Ok(loads_on
            .zip(not_on)
            .map(|(loads_on, not_on)| Proof::new(loads_on, not_on)))
    }

    /// Refuses the first key of the frontmatter's top level, where its author meant one under
    /// `metadata`.
    pub(super) fn refuse_misplaced(&self) -> Result<(), KeyError> {
        let patterns = [
            ("covers-files", &self.files),
            ("covers-new-files", &self.new_files),
            ("covers-commands", &self.commands),
            ("covers-tools", &self.tools),
            ("covers-moments", &self.moments),
            ("covers-phrases", &self.phrases),
        ];
        for (key, given) in patterns {
            if !matches!(given, Patterns::Absent) {
                return Err(KeyError::Value {
                    key,
                    takes: PATTERNS,
                });
            }
        }
        if !matches!(self.text, Texts::Absent) {
            return Err(KeyError::Value {
                key: "covers-text",
                takes: TEXT,
            });
        }
        for (key, given) in [(LOADS_ON, &self.loads_on), (NOT_ON, &self.not_on)] {
            if !matches!(given, Given::Absent) {
                return Err(KeyError::Value {
                    key,
                    takes: EXAMPLE,
                });
            }
        }
        Ok(())
    }
}
