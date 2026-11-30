//! Capability lanes: how much model and effort a delegated piece of work gets.

use std::collections::HashMap;

use thiserror::Error;

use super::client::{Client, Effort, EffortError, Family, FamilyError};

/// A capability lane, from L1 (most capable) to L6 (cheapest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
#[error("unknown lane {name:?}: expected L1, L2, L3, L4, L5 or L6")]
pub struct ParseError {
    name: String,
}

impl Lane {
    /// Every lane, from L1 to L6.
    pub const ALL: [Self; 6] = [Self::L1, Self::L2, Self::L3, Self::L4, Self::L5, Self::L6];

    /// Accept a lane's exact name. Any other text is an error, never a default lane.
    pub(crate) fn parse(name: &str) -> Result<Self, ParseError> {
        Self::ALL
            .into_iter()
            .find(|lane| lane.name() == name)
            .ok_or_else(|| ParseError {
                name: name.to_owned(),
            })
    }

    /// The lane's name, such as `L3`.
    pub fn name(self) -> &'static str {
        match self {
            Self::L1 => "L1",
            Self::L2 => "L2",
            Self::L3 => "L3",
            Self::L4 => "L4",
            Self::L5 => "L5",
            Self::L6 => "L6",
        }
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

/// A setting for every lane on every client: each client's defaults, except where overridden.
/// Only settings that differ from the default are kept, so ladders with the same settings are
/// equal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ladder {
    overrides: HashMap<(Client, Lane), Setting>,
}

/// A requested change to one lane on one client, with its lane, model and effort as written and
/// not yet checked.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Override {
    pub(crate) client: Client,
    pub(crate) lane: String,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
}

/// Why an override cannot change a ladder.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OverrideError {
    /// The override names no lane.
    #[error("cannot override a {} lane", .client.name())]
    Lane {
        /// The client the override addresses.
        client: Client,
        /// Why the lane's name is refused.
        #[source]
        source: ParseError,
    },
    /// The override gives text that names no model family of the client.
    #[error("cannot override the model of {} lane {}", .client.name(), .lane.name())]
    Model {
        /// The client the override addresses.
        client: Client,
        /// The lane the override addresses.
        lane: Lane,
        /// Why the model is refused.
        #[source]
        source: FamilyError,
    },
    /// The override gives text that is not an effort.
    #[error("cannot override the effort of {} lane {}", .client.name(), .lane.name())]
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

impl Ladder {
    /// The model family and effort of `lane` on `client`.
    pub fn setting(&self, lane: Lane, client: Client) -> Setting {
        self.overrides
            .get(&(client, lane))
            .cloned()
            .unwrap_or_else(|| client.default_setting(lane))
    }

    /// Apply the overrides in order. Each replaces only the fields it gives, on its own lane and
    /// client.
    pub(crate) fn with_overrides(
        mut self,
        overrides: impl IntoIterator<Item = Override>,
    ) -> Result<Self, OverrideError> {
        for change in overrides {
            let client = change.client;
            let lane = Lane::parse(&change.lane)
                .map_err(|source| OverrideError::Lane { client, source })?;
            let mut setting = self.setting(lane, client);
            if let Some(model) = change.model {
                setting.family =
                    Family::parse(&model, client).map_err(|source| OverrideError::Model {
                        client,
                        lane,
                        source,
                    })?;
            }
            if let Some(effort) = change.effort {
                setting.effort = Effort::new(effort).map_err(|source| OverrideError::Effort {
                    client,
                    lane,
                    source,
                })?;
            }
            if setting == client.default_setting(lane) {
                self.overrides.remove(&(client, lane));
            } else {
                self.overrides.insert((client, lane), setting);
            }
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(client: Client, lane: &str, model: Option<&str>, effort: Option<&str>) -> Override {
        Override {
            client,
            lane: lane.to_owned(),
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
        }
    }

    fn setting(family: Family, effort: &str) -> Setting {
        Setting::new(family, Effort::new(effort.to_owned()).unwrap())
    }

    #[test]
    fn every_lane_parses_from_its_name() {
        for lane in Lane::ALL {
            assert_eq!(Lane::parse(lane.name()), Ok(lane));
        }
    }

    #[test]
    fn an_unknown_lane_is_refused_by_name_and_shown_escaped() {
        for text in ["L7", "L1\u{1b}[31m"] {
            let error = Lane::parse(text).unwrap_err();

            assert_eq!(
                error.to_string(),
                format!("unknown lane {text:?}: expected L1, L2, L3, L4, L5 or L6")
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

        for client in Client::ALL {
            for lane in Lane::ALL {
                assert_eq!(ladder.setting(lane, client), client.default_setting(lane));
            }
        }
    }

    #[test]
    fn an_override_changes_only_its_lane_on_its_client() {
        let ladder = Ladder::default()
            .with_overrides([change(Client::Codex, "L3", Some("astra"), Some("max"))])
            .unwrap();

        for client in Client::ALL {
            for lane in Lane::ALL {
                let expected = if (client, lane) == (Client::Codex, Lane::L3) {
                    setting(Family::Astra, "max")
                } else {
                    client.default_setting(lane)
                };
                assert_eq!(
                    ladder.setting(lane, client),
                    expected,
                    "{client:?} {lane:?}"
                );
            }
        }
    }

    #[test]
    fn an_override_replaces_only_the_fields_it_gives() {
        let ladder = Ladder::default()
            .with_overrides([change(Client::Codex, "L3", Some("terra"), None)])
            .unwrap();
        assert_eq!(
            ladder.setting(Lane::L3, Client::Codex),
            setting(Family::Terra, "high")
        );

        let ladder = ladder
            .with_overrides([change(Client::Codex, "L3", None, Some("max"))])
            .unwrap();
        assert_eq!(
            ladder.setting(Lane::L3, Client::Codex),
            setting(Family::Terra, "max")
        );
    }

    #[test]
    fn overrides_that_end_at_the_default_leave_the_default_ladder() {
        let repeated = change(Client::Codex, "L3", Some("sol"), Some("high"));
        assert_eq!(
            Ladder::default().with_overrides([repeated]),
            Ok(Ladder::default())
        );

        let changed = Ladder::default()
            .with_overrides([change(Client::Codex, "L3", Some("terra"), None)])
            .unwrap();
        assert_ne!(changed, Ladder::default());
        let reverted = changed.with_overrides([change(Client::Codex, "L3", Some("sol"), None)]);
        assert_eq!(reverted, Ok(Ladder::default()));
    }

    #[test]
    fn a_refused_override_names_its_client_lane_and_field() {
        let refusal = |change| Ladder::default().with_overrides([change]).unwrap_err();

        let error = refusal(change(Client::Codex, "L7", None, None));
        assert_eq!(error.to_string(), "cannot override a codex lane");
        assert_eq!(
            error,
            OverrideError::Lane {
                client: Client::Codex,
                source: Lane::parse("L7").unwrap_err(),
            }
        );

        for (client, name) in [
            (Client::Codex, ""),
            (Client::Codex, "gpt-6.1-sol"),
            (Client::Codex, "opus"),
            (Client::Claude, "sol"),
        ] {
            let error = refusal(change(client, "L3", Some(name), None));
            assert_eq!(
                error.to_string(),
                format!("cannot override the model of {} lane L3", client.name())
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

        let error = refusal(change(Client::Claude, "L4", None, Some("")));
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
