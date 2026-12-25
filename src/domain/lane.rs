//! Capability lanes: how much model and effort a delegated piece of work gets.

use std::collections::BTreeMap;

use strum::{Display, VariantArray};
use thiserror::Error;

use super::agent::{Agent, Effort, EffortError, Known, Model, ModelError};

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
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// How much reasoning to ask of the model.
    pub fn effort(&self) -> &Effort {
        &self.effort
    }
}

/// The setting of each lane on each agent: the agent's defaults, except where overridden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ladder {
    settings: BTreeMap<(Agent, Lane), Setting>,
}

impl Ladder {
    /// The defaults of the agents `known`.
    pub(crate) fn new<'a>(known: impl IntoIterator<Item = &'a Known>) -> Self {
        let settings = known
            .into_iter()
            .flat_map(|known| {
                Lane::VARIANTS
                    .iter()
                    .filter_map(|&lane| Some(((known.agent.clone(), lane), known.setting(lane)?)))
            })
            .collect();
        Self { settings }
    }

    /// The model and effort of `lane` on `agent`, or `None` when neither the agent's defaults nor
    /// the user's settings give it both.
    pub fn setting(&self, lane: Lane, agent: &Agent) -> Option<&Setting> {
        self.settings.get(&(agent.clone(), lane))
    }

    /// Apply the overrides in order. Each replaces only the fields it gives, on its own lane and
    /// agent. A lane without a default needs both from one override.
    pub(crate) fn with_overrides(mut self, overrides: impl IntoIterator<Item = Override>) -> Self {
        for change in overrides {
            let key = (change.agent, change.lane);
            match (self.settings.get_mut(&key), change.model, change.effort) {
                (Some(setting), model, effort) => {
                    if let Some(model) = model {
                        setting.model = model;
                    }
                    if let Some(effort) = effort {
                        setting.effort = effort;
                    }
                }
                (None, Some(model), Some(effort)) => {
                    self.settings.insert(key, Setting::new(model, effort));
                }
                (None, _, _) => {}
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
        known: &Known,
        lane: Lane,
        model: Option<&str>,
        effort: Option<String>,
    ) -> Result<Self, OverrideError> {
        let agent = || known.agent.clone();
        let model = model
            .map(|model| known.model(model))
            .transpose()
            .map_err(|source| OverrideError::Model {
                agent: agent(),
                lane,
                source,
            })?;
        let effort =
            effort
                .map(Effort::new)
                .transpose()
                .map_err(|source| OverrideError::Effort {
                    agent: agent(),
                    lane,
                    source,
                })?;
        Ok(Self {
            agent: agent(),
            lane,
            model,
            effort,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::domain::agent::Ids;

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

    const GRACE: Known = known("grace", &["large", "small"]);
    const ADA: Known = known("ada", &["tall", "short"]);

    const fn known(name: &'static str, models: &'static [&'static str; 2]) -> Known {
        let [large, small] = *models;
        Known {
            agent: Agent::named(name),
            product: Cow::Borrowed(name),
            profile: None,
            has_settings: false,
            ids: Ids::Text,
            files: &[],
            markers: &[],
            variables: &[],
            models,
            lanes: Some([
                (large, "xhigh"),
                (large, "xhigh"),
                (large, "high"),
                (small, "high"),
                (small, "medium"),
                (small, "low"),
            ]),
        }
    }

    fn ladder() -> Ladder {
        Ladder::new([&GRACE, &ADA])
    }

    fn change(known: &Known, lane: Lane, model: Option<&str>, effort: Option<&str>) -> Override {
        Override::parse(known, lane, model, effort.map(str::to_owned)).unwrap()
    }

    fn setting(model: &'static str, effort: &str) -> Setting {
        Setting::new(Model::named(model), Effort::new(effort.to_owned()).unwrap())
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
    fn a_default_ladder_has_each_agent_s_model_and_effort_for_every_lane() {
        let ladder = ladder();

        for known in [&GRACE, &ADA] {
            for &lane in Lane::VARIANTS {
                assert_eq!(
                    ladder.setting(lane, &known.agent),
                    known.setting(lane).as_ref()
                );
            }
        }
        assert_eq!(
            ladder.setting(Lane::L5, &ADA.agent),
            Some(&setting("short", "medium"))
        );
        assert_eq!(ladder.setting(Lane::L5, &Agent::named("other")), None);
    }

    #[test]
    fn an_override_changes_only_its_lane_on_its_agent() {
        let ladder =
            ladder().with_overrides([change(&GRACE, Lane::L3, Some("small"), Some("max"))]);

        for known in [&GRACE, &ADA] {
            for &lane in Lane::VARIANTS {
                let expected = if (&known.agent, lane) == (&GRACE.agent, Lane::L3) {
                    Some(setting("small", "max"))
                } else {
                    known.setting(lane)
                };
                assert_eq!(
                    ladder.setting(lane, &known.agent),
                    expected.as_ref(),
                    "{} {lane}",
                    known.agent
                );
            }
        }
    }

    #[test]
    fn an_override_replaces_only_the_fields_it_gives() {
        let ladder = ladder().with_overrides([change(&GRACE, Lane::L3, Some("small"), None)]);
        assert_eq!(
            ladder.setting(Lane::L3, &GRACE.agent),
            Some(&setting("small", "high"))
        );

        let ladder = ladder.with_overrides([change(&GRACE, Lane::L3, None, Some("max"))]);
        assert_eq!(
            ladder.setting(Lane::L3, &GRACE.agent),
            Some(&setting("small", "max"))
        );
    }

    #[test]
    fn a_lane_without_a_default_needs_both_a_model_and_an_effort() {
        let bare = Known {
            lanes: None,
            ..GRACE
        };
        let only = |model, effort| {
            Ladder::new([&bare]).with_overrides([change(&bare, Lane::L4, model, effort)])
        };

        let both = only(Some("small"), Some("high"));

        assert_eq!(
            both.setting(Lane::L4, &bare.agent),
            Some(&setting("small", "high"))
        );
        assert_eq!(both.setting(Lane::L3, &bare.agent), None);
        for half in [only(Some("small"), None), only(None, Some("high"))] {
            assert_eq!(half.setting(Lane::L4, &bare.agent), None);
        }
    }

    #[test]
    fn a_refused_override_names_its_agent_lane_and_field() {
        let error = Override::parse(&GRACE, Lane::L3, Some("tall"), None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot override the model of grace lane L3"
        );
        assert_eq!(
            error,
            OverrideError::Model {
                agent: GRACE.agent,
                lane: Lane::L3,
                source: GRACE.model("tall").unwrap_err(),
            }
        );

        let error = Override::parse(&GRACE, Lane::L4, None, Some(String::new())).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot override the effort of grace lane L4"
        );
        assert_eq!(
            error,
            OverrideError::Effort {
                agent: GRACE.agent,
                lane: Lane::L4,
                source: EffortError::Empty,
            }
        );
    }
}
