//! The clients TJ drives, and the model families and efforts each one is asked for.

use thiserror::Error;

use super::lane::{Lane, Setting};

/// A client TJ drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    Client::ALL.map(Client::name).join(", ")
)]
pub struct ParseError {
    name: String,
}

impl Client {
    /// Every client.
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    /// Accept a client's exact name. Any other text is an error, never a default client.
    pub(crate) fn parse(name: &str) -> Result<Self, ParseError> {
        Self::ALL
            .into_iter()
            .find(|client| client.name() == name)
            .ok_or_else(|| ParseError {
                name: name.to_owned(),
            })
    }

    /// The client's key in settings and in TJ's output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// What a lane gets on this client when no setting overrides it.
    pub(crate) fn default_setting(self, lane: Lane) -> Setting {
        let (family, effort) = match (self, lane) {
            (Self::Claude, Lane::L1 | Lane::L2) => (Family::Opus, "xhigh"),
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

    fn families(self) -> impl Iterator<Item = Family> {
        Family::ALL
            .into_iter()
            .filter(move |family| family.client() == self)
    }
}

/// A model family, offered by one client. It names no release: the family's newest is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    "{name:?} is not a {} model family: expected one of {}",
    .client.name(),
    .client.families().map(Family::name).collect::<Vec<_>>().join(", ")
)]
pub struct FamilyError {
    client: Client,
    name: String,
}

impl Family {
    const ALL: [Self; 8] = [
        Self::Opus,
        Self::Sonnet,
        Self::Haiku,
        Self::Fable,
        Self::Astra,
        Self::Sol,
        Self::Terra,
        Self::Luna,
    ];

    /// Accept the exact name of one of the client's families.
    pub(crate) fn parse(name: &str, client: Client) -> Result<Self, FamilyError> {
        client
            .families()
            .find(|family| family.name() == name)
            .ok_or_else(|| FamilyError {
                client,
                name: name.to_owned(),
            })
    }

    fn client(self) -> Client {
        match self {
            Self::Opus | Self::Sonnet | Self::Haiku | Self::Fable => Client::Claude,
            Self::Astra | Self::Sol | Self::Terra | Self::Luna => Client::Codex,
        }
    }

    /// The family's name in settings and in TJ's output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Sonnet => "sonnet",
            Self::Haiku => "haiku",
            Self::Fable => "fable",
            Self::Astra => "astra",
            Self::Sol => "sol",
            Self::Terra => "terra",
            Self::Luna => "luna",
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
        for client in Client::ALL {
            assert_eq!(Client::parse(client.name()), Ok(client));
        }
    }

    #[test]
    fn an_unknown_client_is_refused_by_name_with_the_known_ones() {
        for text in ["Codex", "codex\0"] {
            let error = Client::parse(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("unknown client {text:?}: expected one of claude, codex")
            );
        }
    }

    #[test]
    fn a_family_parses_from_its_name_on_its_own_client_only() {
        for family in Family::ALL {
            for client in Client::ALL {
                let parsed = Family::parse(family.name(), client);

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
        for client in Client::ALL {
            for lane in Lane::ALL {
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
