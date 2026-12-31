//! What a client's account has left, and where work opens when a model is at its limit.

use std::fmt;

use chrono::{DateTime, FixedOffset};
use strum::VariantArray as _;
use thiserror::Error;

use super::{
    client::{Client, Family},
    lane::{Ladder, Lane, Setting},
};
use ports::{Meter, Unusable};

pub mod ports;

/// A usage or spend limit an account has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// The model family it stops, or `None` for every model of the client.
    pub family: Option<Family>,
    /// When it resets, in the user's time zone, where the client says.
    pub until: Option<DateTime<FixedOffset>>,
}

/// The limits an account is at now, and the models it can't use at all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    reached: Vec<Limit>,
    missing: Vec<Family>,
}

impl Limits {
    /// The limits reached; none for an account with room everywhere.
    pub fn new(reached: Vec<Limit>) -> Self {
        Self {
            reached,
            missing: Vec::new(),
        }
    }

    /// These limits, for an account that isn't offered the families `missing`.
    #[must_use]
    pub fn without(self, missing: Vec<Family>) -> Self {
        Self { missing, ..self }
    }

    /// `family` as these limits stop it, by the one that lasts longest, or `None` when it has room.
    fn stopping(&self, family: Family) -> Option<Stopped> {
        if self.missing.contains(&family) {
            return Some(Stopped {
                family,
                why: Why::Missing,
            });
        }
        self.reached
            .iter()
            .filter(|limit| limit.family.is_none_or(|stopped| stopped == family))
            .max_by_key(|limit| (limit.until.is_none(), limit.until))
            .map(|limit| Stopped {
                family,
                why: Why::Limit(limit.until),
            })
    }
}

/// A model the work can't run on now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped {
    family: Family,
    why: Why,
}

/// Why a model can't be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// It is at a limit, which resets then where the client says.
    Limit(Option<DateTime<FixedOffset>>),
    /// The account isn't offered it.
    Missing,
}

impl fmt::Display for Stopped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (client, family) = (self.family.client(), self.family);
        match self.why {
            Why::Limit(Some(until)) => write!(
                formatter,
                "{client} {family} is at its limit until {}",
                until.format("%-d %b, %H:%M")
            ),
            Why::Limit(None) => write!(formatter, "{client} {family} is at its limit"),
            Why::Missing => write!(formatter, "{client} offers no {family}"),
        }
    }
}

/// Work to open: what it was asked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    /// The client it is asked from.
    pub client: Client,
    /// The lane it needs.
    pub lane: Lane,
    /// Whether it must run on that lane's own model, and waits when that is at its limit.
    pub own_model: bool,
    /// Whether it must run on that client, as a conversation the client holds does, or a subagent.
    pub own_client: bool,
}

/// Where work opens.
#[derive(Debug)]
pub struct Place {
    /// The lane whose model and effort it gets.
    pub lane: Lane,
    /// That model and effort, whose family says the client.
    pub setting: Setting,
    /// The models passed over, in the order they were tried.
    pub stopped: Vec<Stopped>,
    /// The client TJ couldn't choose, if any.
    pub unusable: Option<Unusable>,
}

impl Place {
    /// Where the work opens and why, for the sender and the recipient to read, when that isn't its
    /// lane's own model.
    pub fn notice(&self) -> Option<String> {
        if self.stopped.is_empty() {
            return None;
        }
        let mut causes: Vec<String> = self.stopped.iter().map(ToString::to_string).collect();
        if let Some(unusable) = &self.unusable {
            causes.push(format!("{} can't be used now", unusable.client()));
        }
        Some(format!(
            "{} {} ({}), because {}",
            self.setting.family().client(),
            self.setting.family(),
            self.lane,
            causes.join(" and ")
        ))
    }
}

/// No model the work may run on has room.
#[derive(Debug, Error)]
pub enum NoRoom {
    /// The work must keep its lane's own model.
    #[error("nothing was started: {0}, and --own-model keeps this work on that model")]
    OwnModel(Stopped),
    /// No model it may run on can be used.
    #[error("nothing was started: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))]
    Everywhere(Vec<Stopped>, #[source] Option<Unusable>),
}

impl Asked {
    /// Where the work opens: its lane on its own client, the same lane on the other client, the
    /// next lane down on its own, and so on, on the first model with room.
    ///
    /// A client that can't say what it has left is used as usual when the work is asked from it,
    /// since a failed check mustn't stop work, and passed over when it is the other one, since it
    /// may not run at all. So is another client that would ask the user something first.
    ///
    /// # Errors
    ///
    /// [`NoRoom`] when no model the work may run on can be used now.
    pub fn place(self, ladder: &Ladder, meter: &impl Meter) -> Result<Place, NoRoom> {
        let own = ladder.setting(self.lane, self.client);
        let limits = match meter.limits(self.client) {
            Ok(limits) => limits,
            Err(unread) => {
                return Ok(Place {
                    lane: self.lane,
                    setting: own.clone(),
                    stopped: Vec::new(),
                    unusable: Some(unread.into()),
                });
            }
        };
        let Some(first) = limits.stopping(own.family()) else {
            return Ok(Place {
                lane: self.lane,
                setting: own.clone(),
                stopped: Vec::new(),
                unusable: None,
            });
        };
        if self.own_model {
            return Err(NoRoom::OwnModel(first));
        }
        let mut open = vec![(self.client, limits)];
        let mut unusable = None;
        for &client in Client::VARIANTS {
            if client != self.client && !self.own_client {
                let limits = meter
                    .check_opens(client)
                    .map_err(Unusable::from)
                    .and_then(|()| Ok(meter.limits(client)?));
                match limits {
                    Ok(limits) => open.push((client, limits)),
                    Err(error) => unusable = Some(error),
                }
            }
        }
        let mut stopped: Vec<Stopped> = Vec::new();
        for lane in self.lane.nearest() {
            for (client, limits) in &open {
                let setting = ladder.setting(lane, *client);
                match limits.stopping(setting.family()) {
                    None => {
                        return Ok(Place {
                            lane,
                            setting: setting.clone(),
                            stopped,
                            unusable,
                        });
                    }
                    Some(at) if !stopped.contains(&at) => stopped.push(at),
                    Some(_) => {}
                }
            }
        }
        Err(NoRoom::Everywhere(stopped, unusable))
    }
}

#[cfg(test)]
mod tests {
    use enum_map::{EnumMap, enum_map};

    use super::{
        ports::{OpenError, UnreadError},
        *,
    };

    /// Each client's limits, or `None` for one that can't say.
    struct Accounts(EnumMap<Client, Option<Limits>>);

    impl Meter for Accounts {
        fn limits(&self, client: Client) -> Result<Limits, UnreadError> {
            self.0[client].clone().ok_or_else(|| UnreadError {
                client,
                source: "not signed in".into(),
            })
        }

        fn check_opens(&self, _: Client) -> Result<(), OpenError> {
            Ok(())
        }
    }

    fn at_limit(families: &[Family]) -> Limits {
        let limit = |family: &Family| Limit {
            family: Some(*family),
            until: Some(DateTime::parse_from_rfc3339("2026-12-30T02:00:00+00:00").unwrap()),
        };
        Limits::new(families.iter().map(limit).collect())
    }

    fn everything() -> Limits {
        Limits::new(vec![Limit {
            family: None,
            until: None,
        }])
    }

    fn asked(client: Client, lane: Lane) -> Asked {
        Asked {
            client,
            lane,
            own_model: false,
            own_client: false,
        }
    }

    #[test]
    fn work_takes_the_same_lane_on_the_other_client_then_the_next_lane_down_on_its_own() {
        use Family::{Astra, Fable, Haiku, Opus, Sol, Sonnet};
        let (claude, codex) = (Client::Claude, Client::Codex);
        let cases = [
            (
                claude,
                Lane::L1,
                Some(at_limit(&[])),
                None,
                (Lane::L1, Fable),
            ),
            (
                claude,
                Lane::L1,
                Some(at_limit(&[Fable])),
                Some(at_limit(&[])),
                (Lane::L1, Astra),
            ),
            (
                claude,
                Lane::L1,
                Some(at_limit(&[Fable])),
                Some(at_limit(&[Astra])),
                (Lane::L2, Opus),
            ),
            (
                claude,
                Lane::L1,
                Some(at_limit(&[Fable])),
                None,
                (Lane::L2, Opus),
            ),
            (
                claude,
                Lane::L1,
                Some(at_limit(&[Fable, Opus])),
                Some(at_limit(&[Astra])),
                (Lane::L3, Sol),
            ),
            (
                claude,
                Lane::L1,
                Some(everything()),
                Some(at_limit(&[])),
                (Lane::L1, Astra),
            ),
            (
                claude,
                Lane::L4,
                Some(at_limit(&[Sonnet, Haiku])),
                Some(everything()),
                (Lane::L3, Opus),
            ),
            (
                codex,
                Lane::L1,
                Some(at_limit(&[])),
                Some(at_limit(&[Astra])),
                (Lane::L1, Fable),
            ),
            (
                codex,
                Lane::L1,
                Some(at_limit(&[Fable])),
                Some(at_limit(&[Astra])),
                (Lane::L2, Opus),
            ),
            (
                codex,
                Lane::L1,
                Some(at_limit(&[Fable, Opus])),
                Some(at_limit(&[Astra])),
                (Lane::L3, Sol),
            ),
            (
                codex,
                Lane::L2,
                Some(at_limit(&[])),
                Some(at_limit(&[Astra])),
                (Lane::L2, Opus),
            ),
            (
                codex,
                Lane::L2,
                Some(at_limit(&[Opus])),
                Some(at_limit(&[Astra])),
                (Lane::L3, Sol),
            ),
            // A client that can't say is used as usual when it is the work's own.
            (
                claude,
                Lane::L1,
                None,
                Some(at_limit(&[])),
                (Lane::L1, Fable),
            ),
        ];
        for (client, lane, on_claude, on_codex, expected) in cases {
            let case = format!("{client} {lane}, {on_claude:?}, {on_codex:?}");
            let accounts = Accounts(enum_map! {
                Client::Claude => on_claude.clone(),
                Client::Codex => on_codex.clone(),
            });

            let place = asked(client, lane)
                .place(&Ladder::default(), &accounts)
                .unwrap();

            assert_eq!((place.lane, place.setting.family()), expected, "{case}");
        }
    }

    #[test]
    fn a_model_the_account_isn_t_offered_is_passed_over() {
        let accounts = Accounts(enum_map! {
            Client::Claude => Some(at_limit(&[Family::Fable])),
            Client::Codex => Some(at_limit(&[]).without(vec![Family::Astra])),
        });

        let place = asked(Client::Claude, Lane::L1)
            .place(&Ladder::default(), &accounts)
            .unwrap();

        assert_eq!(place.setting.family(), Family::Opus);
        let notice = place.notice().unwrap();
        assert!(notice.contains("codex offers no astra"), "{notice}");
    }

    #[test]
    fn work_that_resumes_a_conversation_stays_on_its_client() {
        let accounts = Accounts(enum_map! {
            Client::Claude => Some(at_limit(&[Family::Fable])),
            Client::Codex => Some(at_limit(&[])),
        });
        let asked = Asked {
            own_client: true,
            ..asked(Client::Claude, Lane::L1)
        };

        let place = asked.place(&Ladder::default(), &accounts).unwrap();

        assert_eq!(place.setting.family(), Family::Opus);
    }

    #[test]
    fn the_notice_names_the_model_and_every_one_passed_over() {
        let accounts = Accounts(enum_map! {
            Client::Claude => Some(at_limit(&[Family::Fable])),
            Client::Codex => None,
        });

        let place = asked(Client::Claude, Lane::L1)
            .place(&Ladder::default(), &accounts)
            .unwrap();

        assert_eq!(
            place.notice().unwrap(),
            "claude opus (L2), because claude fable is at its limit until 30 Dec, 02:00 \
             and codex can't be used now"
        );
    }

    #[test]
    fn work_waits_when_it_keeps_its_own_model_or_no_model_has_room() {
        let accounts = Accounts(enum_map! {
            Client::Claude => Some(at_limit(&[Family::Fable])),
            Client::Codex => Some(at_limit(&[])),
        });
        let keeps = Asked {
            own_model: true,
            ..asked(Client::Claude, Lane::L1)
        };
        assert_eq!(
            keeps
                .place(&Ladder::default(), &accounts)
                .unwrap_err()
                .to_string(),
            "nothing was started: claude fable is at its limit until 30 Dec, 02:00, and --own-model \
             keeps this work on that model"
        );

        let full = Accounts(enum_map! { _ => Some(everything()) });
        let error = asked(Client::Claude, Lane::L5)
            .place(&Ladder::default(), &full)
            .unwrap_err()
            .to_string();
        for model in [
            "claude sonnet",
            "claude opus",
            "claude fable",
            "codex luna",
            "codex astra",
        ] {
            assert!(
                error.contains(&format!("{model} is at its limit")),
                "{error}"
            );
        }
    }
}
