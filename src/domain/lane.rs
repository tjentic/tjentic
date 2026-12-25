//! Capability lanes: how much model and effort a delegated piece of work gets.

use enum_map::{Enum, EnumMap};
use strum::{Display, VariantArray};
use thiserror::Error;

use super::agent::{Agent, Effort, EffortError, Model, ModelError};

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

/// The model and effort delegated work gets.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Setting {
    model: Model,
    effort: Effort,
}

impl Setting {
    pub(crate) fn new(model: Model, effort: Effort) -> Self {
        Self { model, effort }
    }

    /// The model whose newest release runs the work.
    pub fn model(&self) -> Model {
        self.model
    }

    /// How much reasoning to ask of the model.
    pub fn effort(&self) -> &Effort {
        &self.effort
    }
}

/// A setting for every lane on every agent: each agent's defaults, except where overridden.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ladder {
    settings: EnumMap<Lane, EnumMap<Agent, Setting>>,
}

impl Default for Ladder {
    fn default() -> Self {
        Self {
            settings: EnumMap::from_fn(|lane| {
                EnumMap::from_fn(|agent: Agent| agent.default_setting(lane))
            }),
        }
    }
}

impl Ladder {
    /// The model and effort of `lane` on `agent`.
    pub fn setting(&self, lane: Lane, agent: Agent) -> &Setting {
        &self.settings[lane][agent]
    }

    /// Apply the overrides in order. Each replaces only the fields it gives, on its own lane and
    /// agent.
    pub(crate) fn with_overrides(mut self, overrides: impl IntoIterator<Item = Override>) -> Self {
        for change in overrides {
            let setting = &mut self.settings[change.lane][change.agent];
            if let Some(model) = change.model {
                setting.model = model;
            }
            if let Some(effort) = change.effort {
                setting.effort = effort;
            }
        }
        self
    }
}

/// A change to one lane on one agent: its model, its effort or both. The model is
/// always one of the agent's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Override {
    agent: Agent,
    lane: Lane,
    model: Option<Model>,
    effort: Option<Effort>,
}

/// Why an override's model or effort is refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OverrideError {
    /// The model names no model of the agent.
    #[error("cannot override the model of {agent} lane {lane}")]
    Model {
        /// The agent the override addresses.
        agent: Agent,
        /// The lane the override addresses.
        lane: Lane,
        /// Why the model is refused.
        #[source]
        source: ModelError,
    },
    /// The effort is empty or not a lowercase word.
    #[error("cannot override the effort of {agent} lane {lane}")]
    Effort {
        /// The agent the override addresses.
        agent: Agent,
        /// The lane the override addresses.
        lane: Lane,
        /// Why the effort is refused.
        #[source]
        source: EffortError,
    },
}

impl Override {
    /// Accept a change to `lane` on `agent` with its model and effort as written, either of which
    /// may be left out.
    pub(crate) fn parse(
        agent: Agent,
        lane: Lane,
        model: Option<&str>,
        effort: Option<String>,
    ) -> Result<Self, OverrideError> {
        let model = model
            .map(|model| Model::parse(model, agent))
            .transpose()
            .map_err(|source| OverrideError::Model {
                agent,
                lane,
                source,
            })?;
        let effort =
            effort
                .map(Effort::new)
                .transpose()
                .map_err(|source| OverrideError::Effort {
                    agent,
                    lane,
                    source,
                })?;
        Ok(Self {
            agent,
            lane,
            model,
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

    fn change(agent: Agent, lane: Lane, model: Option<&str>, effort: Option<&str>) -> Override {
        Override::parse(agent, lane, model, effort.map(str::to_owned)).unwrap()
    }

    fn setting(model: Model, effort: &str) -> Setting {
        Setting::new(model, Effort::new(effort.to_owned()).unwrap())
    }

    #[test]
    fn every_lane_parses_from_its_name() {
        for &lane in Lane::VARIANTS {
            assert_eq!(Lane::parse(&lane.to_string()), Ok(lane));
        }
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

        for &agent in Agent::VARIANTS {
            for &lane in Lane::VARIANTS {
                assert_eq!(ladder.setting(lane, agent), &agent.default_setting(lane));
            }
        }
    }

    #[test]
    fn an_override_changes_only_its_lane_on_its_client() {
        let ladder = Ladder::default().with_overrides([change(
            Agent::Codex,
            Lane::L3,
            Some("astra"),
            Some("max"),
        )]);

        for &agent in Agent::VARIANTS {
            for &lane in Lane::VARIANTS {
                let expected = if (agent, lane) == (Agent::Codex, Lane::L3) {
                    setting(Model::Astra, "max")
                } else {
                    agent.default_setting(lane)
                };
                assert_eq!(ladder.setting(lane, agent), &expected, "{agent:?} {lane:?}");
            }
        }
    }

    #[test]
    fn an_override_replaces_only_the_fields_it_gives() {
        let ladder =
            Ladder::default().with_overrides([change(Agent::Codex, Lane::L3, Some("terra"), None)]);
        assert_eq!(
            ladder.setting(Lane::L3, Agent::Codex),
            &setting(Model::Terra, "high")
        );

        let ladder = ladder.with_overrides([change(Agent::Codex, Lane::L3, None, Some("max"))]);
        assert_eq!(
            ladder.setting(Lane::L3, Agent::Codex),
            &setting(Model::Terra, "max")
        );
    }

    #[test]
    fn overrides_that_end_at_the_default_leave_the_default_ladder() {
        let repeated = change(Agent::Codex, Lane::L3, Some("sol"), Some("high"));
        assert_eq!(
            Ladder::default().with_overrides([repeated]),
            Ladder::default()
        );

        let changed =
            Ladder::default().with_overrides([change(Agent::Codex, Lane::L3, Some("terra"), None)]);
        assert_ne!(changed, Ladder::default());
        let reverted = changed.with_overrides([change(Agent::Codex, Lane::L3, Some("sol"), None)]);
        assert_eq!(reverted, Ladder::default());
    }

    #[test]
    fn a_refused_override_names_its_client_lane_and_field() {
        for (agent, name) in [
            (Agent::Codex, ""),
            (Agent::Codex, "gpt-6.1-sol"),
            (Agent::Codex, "opus"),
            (Agent::Claude, "sol"),
        ] {
            let error = Override::parse(agent, Lane::L3, Some(name), None).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("cannot override the model of {agent} lane L3")
            );
            assert_eq!(
                error,
                OverrideError::Model {
                    agent,
                    lane: Lane::L3,
                    source: Model::parse(name, agent).unwrap_err(),
                }
            );
        }

        let error =
            Override::parse(Agent::Claude, Lane::L4, None, Some(String::new())).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot override the effort of claude lane L4"
        );
        assert_eq!(
            error,
            OverrideError::Effort {
                agent: Agent::Claude,
                lane: Lane::L4,
                source: EffortError::Empty,
            }
        );
    }
}
