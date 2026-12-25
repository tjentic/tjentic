//! The agents TJ drives: an agent's name, what TJ knows of it before it starts one, and the models
//! and efforts it is asked for. Only an agent's own files say what is true of it.

use std::{borrow::Cow, fmt, str::FromStr};

use strum::VariantArray as _;
use thiserror::Error;
use uuid::Uuid;

use super::lane::{Lane, Setting};

/// An agent's name, its key in settings, in the store and in TJ's output: lowercase letters,
/// digits and hyphens, starting with a letter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Agent(Cow<'static, str>);

/// The text can't be an agent's name.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} is not an agent's name: lowercase letters, digits and hyphens, a letter first")]
pub struct ParseError(String);

impl Agent {
    /// The agent whose name is written in TJ's code.
    ///
    /// # Panics
    ///
    /// For text that can't be a name, which a constant finds when it is compiled.
    pub const fn named(name: &'static str) -> Self {
        assert!(Self::is_name(name), "not an agent's name");
        Self(Cow::Borrowed(name))
    }

    /// Accept any text that can be a name. Whether TJ drives that agent is for the list of agents
    /// to say, since the store may name one that this build or this machine doesn't.
    pub fn parse(name: &str) -> Result<Self, ParseError> {
        if Self::is_name(name) {
            Ok(Self(Cow::Owned(name.to_owned())))
        } else {
            Err(ParseError(name.to_owned()))
        }
    }

    const fn is_name(name: &str) -> bool {
        let bytes = name.as_bytes();
        if bytes.is_empty() || !bytes[0].is_ascii_lowercase() {
            return false;
        }
        let mut at = 1;
        while at < bytes.len() {
            if !matches!(bytes[at], b'a'..=b'z' | b'0'..=b'9' | b'-') {
                return false;
            }
            at += 1;
        }
        true
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

/// What TJ knows of an agent before it starts one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Its name.
    pub agent: Agent,
    /// Its product's name, as people know it.
    pub product: Cow<'static, str>,
    /// Where it keeps its own settings and conversations, if TJ reads them.
    pub profile: Option<Profile>,
    /// Whether the user's `config.toml` holds a table of its own settings, named after it.
    pub has_settings: bool,
    /// The form of the IDs it gives its conversations.
    pub ids: Ids,
    /// What it loads by itself from the folder it starts in or one above it.
    pub files: &'static [&'static str],
    /// The variables it sets in every process it starts.
    pub markers: &'static [Marker],
    /// How the names of the variables that belong to one of its sessions start, its markers' among
    /// them.
    pub variables: &'static [&'static str],
    /// Its models, by the names `config.toml` gives them. Empty when TJ can't know them.
    pub models: &'static [&'static str],
    /// The model and effort each lane gets, from L1 to L6, when no setting overrides it. `None`
    /// when only the user's settings can say.
    pub lanes: Option<[(&'static str, &'static str); Lane::VARIANTS.len()]>,
}

/// The form of the IDs an agent gives its conversations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ids {
    /// UUIDs, which TJ keeps in one spelling.
    Uuid,
    /// Text of the agent's own.
    Text,
}

/// The ID an agent gave a conversation: 1 to 200 characters, none of them a control character.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeId(String);

/// The text can't be the ID of one of the agent's conversations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NativeIdError {
    /// The agent's IDs are UUIDs, and this is none.
    #[error("`{0}` is not a native session UUID")]
    Uuid(String),
    /// It is empty, too long or holds a control character.
    #[error(
        "{0:?} is not a conversation ID: 1 to 200 characters, none of them a control character"
    )]
    Text(String),
}

impl NativeId {
    const LONGEST: usize = 200;

    /// Accept any text that can be an agent's ID for a conversation. Whether it has the form one
    /// agent gives is for [`Known::id`] to say.
    pub fn parse(text: &str) -> Result<Self, NativeIdError> {
        let length = text.chars().count();
        if (1..=Self::LONGEST).contains(&length) && !text.chars().any(char::is_control) {
            Ok(Self(text.to_owned()))
        } else {
            Err(NativeIdError::Text(text.to_owned()))
        }
    }

    /// The ID's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The ID as a UUID, if it is one.
    pub fn uuid(&self) -> Option<Uuid> {
        Uuid::parse_str(&self.0).ok()
    }
}

impl From<Uuid> for NativeId {
    fn from(id: Uuid) -> Self {
        Self(id.to_string())
    }
}

impl FromStr for NativeId {
    type Err = NativeIdError;

    fn from_str(text: &str) -> Result<Self, NativeIdError> {
        Self::parse(text)
    }
}

impl fmt::Display for NativeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

/// An agent's own folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Profile {
    /// Its agent's product name.
    pub product: &'static str,
    /// The variable that names it.
    pub variable: &'static str,
    /// Its name in the home folder when the variable is unset.
    pub folder: &'static str,
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.product)
    }
}

/// A variable by which a process learns which agent started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Marker {
    /// It holds the conversation's ID.
    Conversation(&'static str),
    /// It holds `1`, whichever conversation it is.
    Session(&'static str),
}

impl Marker {
    /// The variable's name.
    pub fn variable(self) -> &'static str {
        match self {
            Self::Conversation(name) | Self::Session(name) => name,
        }
    }
}

/// The agent has no model of that name.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{name:?} is not a {agent} model: expected one of {}", .models.join(", "))]
pub struct ModelError {
    agent: Agent,
    name: String,
    models: &'static [&'static str],
}

impl Known {
    /// Accept `text` as the ID of one of the agent's conversations, in the spelling TJ keeps.
    pub fn id(&self, text: &str) -> Result<NativeId, NativeIdError> {
        match self.ids {
            Ids::Uuid => Uuid::parse_str(text)
                .map(NativeId::from)
                .map_err(|_| NativeIdError::Uuid(text.to_owned())),
            Ids::Text => NativeId::parse(text),
        }
    }

    /// Accept the exact name of one of the agent's models, or any name when TJ can't know them.
    pub(crate) fn model(&self, name: &str) -> Result<Model, ModelError> {
        let refused = || ModelError {
            agent: self.agent.clone(),
            name: name.to_owned(),
            models: self.models,
        };
        if !self.models.is_empty() && !self.models.contains(&name) {
            return Err(refused());
        }
        Model::parse(name).map_err(|_| refused())
    }

    /// What `lane` gets when no setting overrides it.
    pub(crate) fn setting(&self, lane: Lane) -> Option<Setting> {
        let at = Lane::VARIANTS.iter().position(|&each| each == lane)?;
        let (model, effort) = self.lanes?[at];
        Some(Setting::new(
            Model::named(model),
            Effort::new(effort.to_owned()).expect("a built-in effort is a lowercase word"),
        ))
    }
}

/// A model, by the name its agent's settings give it. Claude's and Codex's name no release: the
/// newest is meant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Model(Cow<'static, str>);

/// The text can't name a model.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} can't name a model")]
pub struct ModelNameError(String);

impl Model {
    /// The model whose name is written in TJ's code.
    pub const fn named(name: &'static str) -> Self {
        Self(Cow::Borrowed(name))
    }

    /// Accept any text on one line, without spaces around it. Which models an agent has is for
    /// that agent's part to say.
    pub(crate) fn parse(name: &str) -> Result<Self, ModelNameError> {
        if name.is_empty() || name.trim() != name || name.chars().any(char::is_control) {
            return Err(ModelNameError(name.to_owned()));
        }
        Ok(Self(Cow::Owned(name.to_owned())))
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

/// How much reasoning an agent asks of a model: a non-empty lowercase word, such as `high`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Effort(String);

/// Why text is not an effort.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EffortError {
    /// No text was given.
    #[error("the effort is empty")]
    Empty,
    /// The text holds something other than the letters `a` to `z`.
    #[error("effort {effort:?} is not a lowercase word")]
    Invalid {
        /// The refused text.
        effort: String,
    },
}

impl Effort {
    /// Accept any lowercase word, because each model advertises its own efforts.
    pub(crate) fn new(effort: String) -> Result<Self, EffortError> {
        if effort.is_empty() {
            Err(EffortError::Empty)
        } else if effort.bytes().all(|byte| byte.is_ascii_lowercase()) {
            Ok(Self(effort))
        } else {
            Err(EffortError::Invalid { effort })
        }
    }

    /// The effort's word.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRACE: Known = Known {
        agent: Agent::named("grace"),
        product: Cow::Borrowed("Grace"),
        profile: None,
        has_settings: false,
        ids: Ids::Text,
        files: &[],
        markers: &[],
        variables: &[],
        models: &["large", "small"],
        lanes: None,
    };

    #[test]
    fn a_name_is_a_letter_then_letters_digits_and_hyphens() {
        for name in ["claude", "codex", "a", "open-code2"] {
            assert_eq!(Agent::parse(name).unwrap().as_str(), name);
        }
        for text in ["", "Codex", "codex\0", "2go", "-a", "a:b", "a b", "é"] {
            let error = Agent::parse(text).unwrap_err();

            assert!(
                error.to_string().starts_with(&format!("{text:?}")),
                "{error}"
            );
        }
        assert_eq!(Agent::parse("codex").unwrap(), Agent::named("codex"));
    }

    #[test]
    fn a_model_the_agent_does_not_have_is_refused_with_those_it_has() {
        assert_eq!(GRACE.model("small"), Ok(Model::named("small")));
        for text in ["Small", " small", "", "a\0b"] {
            let error = GRACE.model(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("{text:?} is not a grace model: expected one of large, small")
            );
        }
    }

    #[test]
    fn an_agent_whose_models_are_unknown_takes_any_name_on_one_line() {
        let known = Known {
            models: &[],
            ..GRACE
        };

        assert_eq!(known.model("lab/large 3").unwrap().as_str(), "lab/large 3");
        assert!(known.model("a\nb").is_err());
    }

    #[test]
    fn a_lane_no_setting_can_fill_gets_none() {
        assert_eq!(GRACE.setting(Lane::L4), None);
    }

    #[test]
    fn an_effort_no_default_uses_is_accepted() {
        let effort = Effort::new("minimal".to_owned()).unwrap();

        assert_eq!(effort.as_str(), "minimal");
    }

    #[test]
    fn an_empty_effort_is_refused() {
        assert_eq!(Effort::new(String::new()), Err(EffortError::Empty));
    }

    #[test]
    fn an_effort_that_is_not_a_lowercase_word_is_refused_by_name() {
        for text in [
            " ",
            "High",
            "x-high",
            "high ",
            "very high",
            "max2",
            "élevé",
            "high\u{1b}[31m",
        ] {
            let error = Effort::new(text.to_owned()).unwrap_err();

            assert_eq!(
                error,
                EffortError::Invalid {
                    effort: text.to_owned()
                }
            );
            assert_eq!(
                error.to_string(),
                format!("effort {text:?} is not a lowercase word")
            );
        }
    }

    #[test]
    fn a_conversation_s_id_is_1_to_200_characters_without_control_characters() {
        for text in ["ses_4f", "a b:c", &"é".repeat(200)] {
            assert_eq!(GRACE.id(text).unwrap().as_str(), text);
        }
        for text in ["", "a\nb", &"a".repeat(201)] {
            assert_eq!(GRACE.id(text), Err(NativeIdError::Text(text.to_owned())));
        }
    }

    #[test]
    fn a_uuid_is_kept_in_one_spelling_and_nothing_else_names_a_conversation() {
        let strict = Known {
            ids: Ids::Uuid,
            ..GRACE
        };

        let id = strict.id("019A0000000070008000000000000001").unwrap();

        assert_eq!(id.as_str(), "019a0000-0000-7000-8000-000000000001");
        assert_eq!(
            strict.id("ses_4f"),
            Err(NativeIdError::Uuid("ses_4f".to_owned()))
        );
    }
}
