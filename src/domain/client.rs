//! The clients TJ drives, and the model families and efforts each one is asked for.

use enum_map::Enum;
use strum::{Display, VariantArray};
use thiserror::Error;

use super::lane::{Lane, Setting};

/// A client TJ drives. Its name is its key in settings and in TJ's output.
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
pub enum Client {
    /// Claude Code.
    Claude,
    /// The Codex CLI.
    Codex,
}

/// The text does not name a client.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "unknown client {name:?}: expected one of {}",
    <Client as strum::VariantNames>::VARIANTS.join(", ")
)]
pub struct ParseError {
    name: String,
}

impl Client {
    /// Accept a client's exact name. Any other text is an error, never a default client.
    /// Looked up in `strum`'s list, because its `EnumString` would add a public `FromStr` and
    /// `TryFrom<&str>` that no caller needs.
    pub fn parse(name: &str) -> Result<Self, ParseError> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|client| client.to_string() == name)
            .ok_or_else(|| ParseError {
                name: name.to_owned(),
            })
    }

    /// The client's name, as settings, the store and TJ's output spell it.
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

    /// What a lane gets on this client when no setting overrides it.
    pub(crate) fn default_setting(self, lane: Lane) -> Setting {
        let (family, effort) = match (self, lane) {
            (Self::Claude, Lane::L1) => (Family::Fable, "xhigh"),
            (Self::Claude, Lane::L2) => (Family::Opus, "xhigh"),
            (Self::Claude, Lane::L3) => (Family::Opus, "high"),
            (Self::Claude, Lane::L4) => (Family::Sonnet, "high"),
            (Self::Claude, Lane::L5) => (Family::Sonnet, "medium"),
            (Self::Claude, Lane::L6) => (Family::Sonnet, "low"),
            (Self::Codex, Lane::L1) => (Family::Astra, "xhigh"),
            (Self::Codex, Lane::L2) => (Family::Sol, "xhigh"),
            (Self::Codex, Lane::L3) => (Family::Sol, "high"),
            (Self::Codex, Lane::L4) => (Family::Terra, "high"),
            (Self::Codex, Lane::L5) => (Family::Luna, "high"),
            (Self::Codex, Lane::L6) => (Family::Luna, "medium"),
        };
        Setting::new(
            family,
            Effort::new(effort.to_owned()).expect("a built-in effort is a lowercase word"),
        )
    }

    /// The model families it offers.
    pub(crate) fn families(self) -> impl Iterator<Item = Family> {
        Family::VARIANTS
            .iter()
            .copied()
            .filter(move |family| family.client() == self)
    }
}

/// A model family, offered by one client. It names no release: the family's newest is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, VariantArray)]
#[strum(serialize_all = "lowercase")]
pub enum Family {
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

/// The text names no model family of the client.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{name:?} is not a {client} model family: expected one of {}",
    .client.families().map(|family| family.to_string()).collect::<Vec<_>>().join(", ")
)]
pub struct FamilyError {
    client: Client,
    name: String,
}

impl Family {
    /// Accept the exact name of one of the client's families.
    /// Looked up among them, because `strum`'s `EnumString` would add a public `FromStr` and
    /// `TryFrom<&str>` that no caller needs and that accept any client's family.
    pub(crate) fn parse(name: &str, client: Client) -> Result<Self, FamilyError> {
        client
            .families()
            .find(|family| family.to_string() == name)
            .ok_or_else(|| FamilyError {
                client,
                name: name.to_owned(),
            })
    }

    /// The family of the client's model with the ID `model`, such as `claude-opus-5-6`, where
    /// the ID names one.
    pub(crate) fn of_model(model: &str, client: Client) -> Option<Self> {
        model
            .split(|character: char| !character.is_ascii_alphanumeric())
            .find_map(|word| Self::parse(word, client).ok())
    }

    /// The families that do this one's work while it is at a usage or spend limit, in the order
    /// to try them. Only Opus and Sonnet stand in: Haiku would weaken the work most, and Fable is
    /// kept for the most critical work.
    pub(crate) fn stand_ins(self) -> &'static [Self] {
        match self {
            Self::Fable => &[Self::Opus, Self::Sonnet],
            Self::Opus => &[Self::Sonnet],
            Self::Sonnet => &[Self::Opus],
            Self::Haiku => &[Self::Sonnet, Self::Opus],
            // TJ runs no work headless with Codex that could fall back.
            Self::Astra | Self::Sol | Self::Terra | Self::Luna => &[],
        }
    }

    /// The client that offers it.
    pub fn client(self) -> Client {
        match self {
            Self::Opus | Self::Sonnet | Self::Haiku | Self::Fable => Client::Claude,
            Self::Astra | Self::Sol | Self::Terra | Self::Luna => Client::Codex,
        }
    }
}

/// How much reasoning a client asks of a model: a non-empty lowercase word, such as `high`.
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
        for &client in Client::VARIANTS {
            assert_eq!(Client::parse(&client.to_string()), Ok(client));
        }
    }

    #[test]
    fn an_unknown_client_is_refused_by_name_with_the_known_ones() {
        for text in ["Codex", "codex\0", ""] {
            let error = Client::parse(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("unknown client {text:?}: expected one of claude, codex")
            );
        }
    }

    #[test]
    fn a_family_parses_from_its_name_on_its_own_client_only() {
        for &family in Family::VARIANTS {
            for &client in Client::VARIANTS {
                let parsed = Family::parse(&family.to_string(), client);

                assert_eq!(parsed.ok(), (family.client() == client).then_some(family));
            }
        }
    }

    #[test]
    fn a_release_or_unknown_name_is_refused_with_the_clients_families() {
        for text in ["gpt-6.1-sol", "opus", "Sol", " sol", "", "a\0b"] {
            let error = Family::parse(text, Client::Codex).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!(
                    "{text:?} is not a codex model family: expected one of astra, sol, terra, luna"
                )
            );
        }
        let error = Family::parse("claude-opus-4-8", Client::Claude).unwrap_err();

        assert_eq!(
            error.to_string(),
            "\"claude-opus-4-8\" is not a claude model family: \
             expected one of opus, sonnet, haiku, fable"
        );
    }

    #[test]
    fn every_built_in_lane_uses_a_family_of_its_client() {
        for &client in Client::VARIANTS {
            for &lane in Lane::VARIANTS {
                assert_eq!(client.default_setting(lane).family().client(), client);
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
