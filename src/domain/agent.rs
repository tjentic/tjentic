//! The agents TJ drives, and the models and efforts each one is asked for.

use enum_map::Enum;
use strum::{Display, VariantArray};
use thiserror::Error;

use super::lane::{Lane, Setting};

/// An agent TJ drives. Its name is its key in settings and in TJ's output.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Display,
    VariantArray,
    strum::VariantNames,
    strum::IntoStaticStr,
    Enum,
)]
#[strum(serialize_all = "lowercase")]
pub enum Agent {
    /// Claude Code.
    Claude,
    /// The Codex CLI.
    Codex,
}

/// The text does not name an agent.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "unknown client {name:?}: expected one of {}",
    <Agent as strum::VariantNames>::VARIANTS.join(", ")
)]
pub struct ParseError {
    name: String,
}

impl Agent {
    /// Accept an agent's exact name. Any other text is an error, never a default agent.
    /// Looked up in `strum`'s list, because its `EnumString` would add a public `FromStr` and
    /// `TryFrom<&str>` that no caller needs.
    pub fn parse(name: &str) -> Result<Self, ParseError> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|agent| agent.to_string() == name)
            .ok_or_else(|| ParseError {
                name: name.to_owned(),
            })
    }

    /// The agent's name, as settings, the store and TJ's output spell it.
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// The product's name, as people know it.
    pub fn product(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// What a lane gets on this agent when no setting overrides it.
    pub(crate) fn default_setting(self, lane: Lane) -> Setting {
        let (model, effort) = match (self, lane) {
            (Self::Claude, Lane::L1) => (Model::Fable, "xhigh"),
            (Self::Claude, Lane::L2) => (Model::Opus, "xhigh"),
            (Self::Claude, Lane::L3) => (Model::Opus, "high"),
            (Self::Claude, Lane::L4) => (Model::Sonnet, "high"),
            (Self::Claude, Lane::L5) => (Model::Sonnet, "medium"),
            (Self::Claude, Lane::L6) => (Model::Sonnet, "low"),
            (Self::Codex, Lane::L1) => (Model::Astra, "xhigh"),
            (Self::Codex, Lane::L2) => (Model::Sol, "xhigh"),
            (Self::Codex, Lane::L3) => (Model::Sol, "high"),
            (Self::Codex, Lane::L4) => (Model::Terra, "high"),
            (Self::Codex, Lane::L5) => (Model::Luna, "high"),
            (Self::Codex, Lane::L6) => (Model::Luna, "medium"),
        };
        Setting::new(
            model,
            Effort::new(effort.to_owned()).expect("a built-in effort is a lowercase word"),
        )
    }

    fn models(self) -> impl Iterator<Item = Model> {
        Model::VARIANTS
            .iter()
            .copied()
            .filter(move |model| model.agent() == self)
    }
}

/// A model, offered by one agent. It names no release: its newest is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, VariantArray)]
#[strum(serialize_all = "lowercase")]
pub enum Model {
    /// Claude Opus.
    Opus,
    /// Claude Sonnet.
    Sonnet,
    /// Claude Haiku.
    Haiku,
    /// Claude Fable.
    Fable,
    /// Codex's Astra.
    Astra,
    /// Codex's Sol.
    Sol,
    /// Codex's Terra.
    Terra,
    /// Codex's Luna.
    Luna,
}

/// The text names no model of the agent.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{name:?} is not a {agent} model family: expected one of {}",
    .agent.models().map(|model| model.to_string()).collect::<Vec<_>>().join(", ")
)]
pub struct ModelError {
    agent: Agent,
    name: String,
}

impl Model {
    /// Accept the exact name of one of the agent's models.
    /// Looked up among them, because `strum`'s `EnumString` would add a public `FromStr` and
    /// `TryFrom<&str>` that no caller needs and that accept any agent's model.
    pub(crate) fn parse(name: &str, agent: Agent) -> Result<Self, ModelError> {
        agent
            .models()
            .find(|model| model.to_string() == name)
            .ok_or_else(|| ModelError {
                agent,
                name: name.to_owned(),
            })
    }

    /// The model that does this one's work while its usage or spend limit is reached, if any.
    pub(crate) fn stand_in(self) -> Option<Self> {
        match self {
            Self::Fable => Some(Self::Opus),
            Self::Opus
            | Self::Sonnet
            | Self::Haiku
            | Self::Astra
            | Self::Sol
            | Self::Terra
            | Self::Luna => None,
        }
    }

    fn agent(self) -> Agent {
        match self {
            Self::Opus | Self::Sonnet | Self::Haiku | Self::Fable => Agent::Claude,
            Self::Astra | Self::Sol | Self::Terra | Self::Luna => Agent::Codex,
        }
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

    #[test]
    fn every_client_parses_from_its_name() {
        for &agent in Agent::VARIANTS {
            assert_eq!(Agent::parse(&agent.to_string()), Ok(agent));
        }
    }

    #[test]
    fn an_unknown_client_is_refused_by_name_with_the_known_ones() {
        for text in ["Codex", "codex\0", ""] {
            let error = Agent::parse(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("unknown client {text:?}: expected one of claude, codex")
            );
        }
    }

    #[test]
    fn a_family_parses_from_its_name_on_its_own_client_only() {
        for &model in Model::VARIANTS {
            for &agent in Agent::VARIANTS {
                let parsed = Model::parse(&model.to_string(), agent);

                assert_eq!(parsed.ok(), (model.agent() == agent).then_some(model));
            }
        }
    }

    #[test]
    fn a_release_or_unknown_name_is_refused_with_the_clients_families() {
        for text in ["gpt-6.1-sol", "opus", "Sol", " sol", "", "a\0b"] {
            let error = Model::parse(text, Agent::Codex).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!(
                    "{text:?} is not a codex model family: expected one of astra, sol, terra, luna"
                )
            );
        }
        let error = Model::parse("claude-opus-4-8", Agent::Claude).unwrap_err();

        assert_eq!(
            error.to_string(),
            "\"claude-opus-4-8\" is not a claude model family: \
             expected one of opus, sonnet, haiku, fable"
        );
    }

    #[test]
    fn every_built_in_lane_uses_a_family_of_its_client() {
        for &agent in Agent::VARIANTS {
            for &lane in Lane::VARIANTS {
                assert_eq!(agent.default_setting(lane).model().agent(), agent);
            }
        }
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
}
