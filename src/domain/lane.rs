//! Capability lanes: how much model and effort a delegated piece of work gets.

pub mod judgement;
pub mod ports;
pub mod service;

use std::fmt;

use enum_map::{Enum, EnumMap};
use strum::{Display, VariantArray};
use thiserror::Error;

use super::client::{Client, Effort, EffortError, Family, FamilyError};

/// A capability lane, from L1 (most capable) to L6 (cheapest), ordered so: the least lane is the
/// most capable.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Display,
    VariantArray,
    strum::VariantNames,
    Enum,
)]
pub enum Lane {
    /// Consequential design and evaluations with equally serious consequences.
    L1,
    /// High-stakes diagnosis or review within an established approach.
    L2,
    /// Investigating a bounded unknown, or an open local design choice.
    L3,
    /// Implementing an agreed design, or an ordinary review.
    L4,
    /// Prescribed edits with a mechanical check.
    L5,
    /// Routine clerical work.
    L6,
}

/// The text does not name a lane.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "unknown lane {name:?}: expected one of {}",
    <Lane as strum::VariantNames>::VARIANTS.join(", ")
)]
pub struct ParseError {
    name: String,
}

impl Lane {
    /// The work the lane is for, to choose a delegation's lane by.
    pub fn purpose(self) -> &'static str {
        match self {
            Self::L1 => "critical design or an equally consequential evaluation",
            Self::L2 => "high-stakes judgment or review",
            Self::L3 => "investigation or an open local design choice",
            Self::L4 => "specified implementation or an ordinary review",
            Self::L5 => "mechanical work",
            Self::L6 => "clerical work",
        }
    }

    /// Every lane with its purpose, in one sentence's clause: "L1 for critical design, …
    /// and L6 for clerical work".
    pub fn purposes() -> String {
        let each: Vec<String> = Self::VARIANTS
            .iter()
            .map(|lane| format!("{lane} for {}", lane.purpose()))
            .collect();
        match each.split_last() {
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        }
    }

    /// What a subagent on this lane is called, as an agent picks it and as it is shown:
    /// `agents:l6`.
    pub fn subagent(self) -> String {
        format!("agents:{}", self.to_string().to_lowercase())
    }

    /// The lane of the subagent called `name`, or `None` where that is no subagent's name.
    pub fn of_subagent(name: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|lane| lane.subagent() == name)
    }

    /// This lane, then each less capable one, then each more capable one, the nearest first: the
    /// order work tries them in when a model is at its limit.
    pub fn nearest(self) -> impl Iterator<Item = Self> {
        let lanes = Self::VARIANTS.iter().copied();
        let above = lanes.clone().rev().filter(move |lane| *lane < self);
        lanes.filter(move |lane| *lane >= self).chain(above)
    }

    /// Accept a lane's exact name. Any other text is an error, never a default lane.
    /// Looked up in `strum`'s list, because its `EnumString` would add a public `FromStr` and
    /// `TryFrom<&str>` that no caller needs.
    pub(crate) fn parse(name: &str) -> Result<Self, ParseError> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|lane| lane.to_string() == name)
            .ok_or_else(|| ParseError {
                name: name.to_owned(),
            })
    }
}

/// The model family and effort delegated work gets.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Setting {
    family: Family,
    effort: Effort,
}

impl Setting {
    pub(crate) fn new(family: Family, effort: Effort) -> Self {
        Self { family, effort }
    }

    /// The family whose newest release runs the work.
    pub fn family(&self) -> Family {
        self.family
    }

    /// How much reasoning to ask of the model.
    pub fn effort(&self) -> &Effort {
        &self.effort
    }
}

impl fmt::Display for Setting {
    /// As a person reads it: `Opus, xhigh`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let family = self.family.to_string();
        let (first, rest) = family.split_at(1);
        write!(
            f,
            "{}{rest}, {}",
            first.to_uppercase(),
            self.effort.as_str()
        )
    }
}

/// A setting for every lane on every client: each client's defaults, except where overridden.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ladder {
    settings: EnumMap<Lane, EnumMap<Client, Setting>>,
    /// Choosing the default model by name still takes precedence over a session model.
    provided: EnumMap<Lane, EnumMap<Client, bool>>,
}

impl Default for Ladder {
    fn default() -> Self {
        Self {
            provided: EnumMap::default(),
            settings: EnumMap::from_fn(|lane| {
                EnumMap::from_fn(|client: Client| client.default_setting(lane))
            }),
        }
    }
}

impl Ladder {
    /// The model family and effort of `lane` on `client`.
    pub fn setting(&self, lane: Lane, client: Client) -> &Setting {
        &self.settings[lane][client]
    }

    /// The model the user named for this lane and client, even when it equals the default.
    /// An effort alone leaves the model unspecified.
    pub fn explicit_model(&self, lane: Lane, client: Client) -> Option<Family> {
        self.provided[lane][client].then(|| self.setting(lane, client).family())
    }

    /// Apply the overrides in order. Each replaces only the fields it gives, on its own lane and
    /// client.
    pub(crate) fn with_overrides(mut self, overrides: impl IntoIterator<Item = Override>) -> Self {
        for change in overrides {
            let setting = &mut self.settings[change.lane][change.client];
            if let Some(family) = change.family {
                setting.family = family;
                self.provided[change.lane][change.client] = true;
            }
            if let Some(effort) = change.effort {
                setting.effort = effort;
            }
        }
        self
    }
}

/// A change to one lane on one client: its model family, its effort or both. The family is
/// always one of the client's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Override {
    client: Client,
    lane: Lane,
    family: Option<Family>,
    effort: Option<Effort>,
}

/// Why an override's model or effort is refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OverrideError {
    /// The model names no model family of the client.
    #[error("cannot override the model of {client} lane {lane}")]
    Model {
        /// The client the override addresses.
        client: Client,
        /// The lane the override addresses.
        lane: Lane,
        /// Why the model is refused.
        #[source]
        source: FamilyError,
    },
    /// The effort is empty or not a lowercase word.
    #[error("cannot override the effort of {client} lane {lane}")]
    Effort {
        /// The client the override addresses.
        client: Client,
        /// The lane the override addresses.
        lane: Lane,
        /// Why the effort is refused.
        #[source]
        source: EffortError,
    },
}

impl Override {
    /// Accept a change to `lane` on `client` with its model and effort as written, either of which
    /// may be left out.
    pub(crate) fn parse(
        client: Client,
        lane: Lane,
        model: Option<&str>,
        effort: Option<String>,
    ) -> Result<Self, OverrideError> {
        let family = model
            .map(|model| Family::parse(model, client))
            .transpose()
            .map_err(|source| OverrideError::Model {
                client,
                lane,
                source,
            })?;
        let effort =
            effort
                .map(Effort::new)
                .transpose()
                .map_err(|source| OverrideError::Effort {
                    client,
                    lane,
                    source,
                })?;
        Ok(Self {
            client,
            lane,
            family,
            effort,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_purposes_name_every_lane_in_order() {
        assert_eq!(
            Lane::purposes(),
            "L1 for critical design or an equally consequential evaluation, L2 for high-stakes \
             judgment or review, L3 for investigation or an open local design choice, L4 for \
             specified implementation or an ordinary review, L5 for mechanical work and L6 for \
             clerical work"
        );
    }

    fn change(client: Client, lane: Lane, model: Option<&str>, effort: Option<&str>) -> Override {
        Override::parse(client, lane, model, effort.map(str::to_owned)).unwrap()
    }

    fn setting(family: Family, effort: &str) -> Setting {
        Setting::new(family, Effort::new(effort.to_owned()).unwrap())
    }

    #[test]
    fn every_lane_parses_from_its_name() {
        for &lane in Lane::VARIANTS {
            assert_eq!(Lane::parse(&lane.to_string()), Ok(lane));
        }
    }

    #[test]
    fn a_subagent_is_named_for_its_lane() {
        assert_eq!(Lane::L6.subagent(), "agents:l6");
        for &lane in Lane::VARIANTS {
            assert_eq!(Lane::of_subagent(&lane.subagent()), Some(lane));
        }
        assert_eq!(Lane::of_subagent("agents:l7"), None);
    }

    #[test]
    fn an_unknown_lane_is_refused_by_name_and_shown_escaped() {
        for text in ["L7", "L1\u{1b}[31m"] {
            let error = Lane::parse(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("unknown lane {text:?}: expected one of L1, L2, L3, L4, L5, L6")
            );
        }
    }

    #[test]
    fn only_the_exact_name_is_a_lane() {
        for text in ["", "l3", " L3", "L03", "3"] {
            assert!(Lane::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_default_ladder_has_a_model_and_effort_for_every_lane_on_every_client() {
        let ladder = Ladder::default();

        for &client in Client::VARIANTS {
            for &lane in Lane::VARIANTS {
                assert_eq!(ladder.setting(lane, client), &client.default_setting(lane));
            }
        }
    }

    #[test]
    fn an_override_changes_only_its_lane_on_its_client() {
        let ladder = Ladder::default().with_overrides([change(
            Client::Codex,
            Lane::L3,
            Some("astra"),
            Some("max"),
        )]);

        for &client in Client::VARIANTS {
            for &lane in Lane::VARIANTS {
                let expected = if (client, lane) == (Client::Codex, Lane::L3) {
                    setting(Family::Astra, "max")
                } else {
                    client.default_setting(lane)
                };
                assert_eq!(
                    ladder.setting(lane, client),
                    &expected,
                    "{client:?} {lane:?}"
                );
            }
        }
    }

    #[test]
    fn an_override_replaces_only_the_fields_it_gives() {
        let ladder = Ladder::default().with_overrides([change(
            Client::Codex,
            Lane::L3,
            Some("terra"),
            None,
        )]);
        assert_eq!(
            ladder.setting(Lane::L3, Client::Codex),
            &setting(Family::Terra, "high")
        );

        let ladder = ladder.with_overrides([change(Client::Codex, Lane::L3, None, Some("max"))]);
        assert_eq!(
            ladder.setting(Lane::L3, Client::Codex),
            &setting(Family::Terra, "max")
        );
    }

    #[test]
    fn naming_the_default_picks_it_even_when_an_effort_alone_would_leave_the_model_open() {
        let client = Client::Codex;
        let lane = Lane::L3;
        let defaults = Ladder::default();
        let effort = change(client, lane, None, Some("high"));
        let ladder = defaults.clone().with_overrides([effort.clone()]);
        assert_eq!(ladder.explicit_model(lane, client), None);
        assert_eq!(ladder, defaults);

        let repeated = change(client, lane, Some("sol"), None);
        for changes in [
            vec![repeated.clone(), effort],
            vec![change(client, lane, Some("terra"), None), repeated],
        ] {
            let ladder = defaults.clone().with_overrides(changes);
            assert_eq!(ladder.setting(lane, client), defaults.setting(lane, client));
            assert_eq!(ladder.explicit_model(lane, client), Some(Family::Sol));
            assert_eq!(ladder.explicit_model(lane, Client::Claude), None);
            assert_eq!(ladder.explicit_model(Lane::L4, client), None);
        }
    }

    #[test]
    fn a_refused_override_names_its_client_lane_and_field() {
        for (client, name) in [
            (Client::Codex, ""),
            (Client::Codex, "gpt-6.1-sol"),
            (Client::Codex, "opus"),
            (Client::Claude, "sol"),
        ] {
            let error = Override::parse(client, Lane::L3, Some(name), None).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("cannot override the model of {client} lane L3")
            );
            assert_eq!(
                error,
                OverrideError::Model {
                    client,
                    lane: Lane::L3,
                    source: Family::parse(name, client).unwrap_err(),
                }
            );
        }

        let error =
            Override::parse(Client::Claude, Lane::L4, None, Some(String::new())).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot override the effort of claude lane L4"
        );
        assert_eq!(
            error,
            OverrideError::Effort {
                client: Client::Claude,
                lane: Lane::L4,
                source: EffortError::Empty,
            }
        );
    }
}
