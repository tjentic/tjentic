//! What Codex's account has left, from its app-server, which uses no model.

use chrono::{DateTime, FixedOffset, Local, TimeDelta};

use super::{
    FindError, Program,
    driver::{self, ModelError},
    server::{self, Server},
    wire::{Model, RateLimits, RateLimitsRead, Snapshot, Window},
};
use crate::domain::{
    client::Client,
    usage::{self, Limit, Limits, Period, Usage, Used},
};

/// The limit that counts every model's use, by Codex's name for it.
const EVERY_MODEL: &str = "codex";

/// Codex didn't say what its account has left.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Codex isn't installed.
    #[error(transparent)]
    Missing(#[from] FindError),
    /// Its app-server didn't answer, as when it isn't signed in.
    #[error(transparent)]
    Server(#[from] server::Error),
    /// Its models couldn't be listed.
    #[error(transparent)]
    Models(#[from] ModelError),
}

/// What Codex's account has left of its plan, the limits it is at now, and the model families it
/// isn't offered.
///
/// # Errors
///
/// [`Error`] when Codex is missing, not signed in or doesn't answer.
pub fn read() -> Result<Usage, Error> {
    let mut server = Server::start(Program::find()?.command(), env!("CARGO_PKG_VERSION"))?;
    let read = server.call(&RateLimitsRead {})?;
    let offered = driver::models(&mut server)?;
    server.close();
    let missing = Client::Codex
        .families()
        .filter(|family| !offered.iter().any(|model| model.release(*family).is_some()))
        .collect();
    Ok(Usage {
        windows: read.windows(),
        limits: Limits::from(read).without(missing),
    })
}

impl RateLimits {
    /// Each limit the account has.
    fn snapshots(&self) -> Vec<&Snapshot> {
        match &self.rate_limits_by_limit_id {
            Some(each) if !each.is_empty() => each.values().collect(),
            _ => vec![&self.rate_limits],
        }
    }

    /// Each window of the plan, those that count every model's use first.
    fn windows(&self) -> Vec<usage::Window> {
        let mut windows: Vec<_> = self
            .snapshots()
            .into_iter()
            .flat_map(Snapshot::windows)
            .collect();
        windows.sort_by_key(|window| window.counts.is_some());
        windows
    }
}

impl From<RateLimits> for Limits {
    fn from(read: RateLimits) -> Self {
        let snapshots = read.snapshots();
        // Credits and their spend limit are the account's, though one limit alone may carry them.
        let spent = |snapshot: &&&Snapshot| snapshot.spend_control_reached == Some(true);
        let account = Account {
            refused: read.ordinary_usage_allowed == Some(false),
            credits: snapshots
                .iter()
                .filter_map(|snapshot| snapshot.credits.as_ref())
                .any(|credits| credits.has_credits || credits.unlimited),
            spent: snapshots.iter().any(|snapshot| spent(&snapshot)),
            spend_resets: snapshots
                .iter()
                .filter(spent)
                .filter_map(|snapshot| Some(snapshot.individual_limit.as_ref()?.resets_at))
                .max(),
        };
        Self::new(
            snapshots
                .into_iter()
                .filter_map(|snapshot| snapshot.limit(&account))
                .collect(),
        )
    }
}

/// What holds for each of an account's limits.
#[derive(Debug, Clone, Copy)]
struct Account {
    /// Codex allows no more use within the plan.
    refused: bool,
    /// It can pay for use past the plan, until its spend limit.
    credits: bool,
    /// Its spend limit is reached.
    spent: bool,
    /// When that resets, in seconds since 1970.
    spend_resets: Option<i64>,
}

/// `seconds` since 1970 in the user's time zone.
fn local(seconds: i64) -> Option<DateTime<FixedOffset>> {
    Some(
        DateTime::from_timestamp(seconds, 0)?
            .with_timezone(&Local)
            .fixed_offset(),
    )
}

impl Snapshot {
    /// Whether it counts every model's use.
    fn counts_every_model(&self) -> bool {
        self.limit_id.as_deref().is_none_or(|id| id == EVERY_MODEL)
    }

    /// Its windows, the shorter first.
    fn windows(&self) -> impl Iterator<Item = usage::Window> {
        let name = [&self.limit_name, &self.normal_model_slug, &self.limit_id]
            .into_iter()
            .find_map(Clone::clone);
        let counts = name.filter(|_| !self.counts_every_model());
        [("shorter", &self.primary), ("longer", &self.secondary)]
            .into_iter()
            .filter_map(move |(place, window)| {
                let window = window.as_ref()?;
                let length = window.window_duration_mins.and_then(TimeDelta::try_minutes);
                Some(usage::Window {
                    period: length.map_or_else(|| Period::Named(place.to_owned()), Period::Lasting),
                    counts: counts.clone(),
                    used: Used::from_percent(f64::from(window.used_percent)),
                    resets: window.resets_at.and_then(local),
                })
            })
    }

    /// The limit this is once reached, or `None` while it has room or stops no model TJ uses.
    fn limit(&self, account: &Account) -> Option<Limit> {
        let every = self.counts_every_model();
        let family = if every {
            None
        } else {
            let model = Model {
                model: self.normal_model_slug.clone()?,
            };
            Some(
                Client::Codex
                    .families()
                    .find(|family| model.release(*family).is_some())?,
            )
        };
        let windows = [&self.primary, &self.secondary];
        let full = || {
            windows
                .into_iter()
                .flatten()
                .filter(|window| window.is_full())
        };
        // Without a plan's windows, the spend limit is the only one.
        let planless = windows.into_iter().all(Option::is_none);
        let spent = self.spend_control_reached == Some(true);
        let used = self.rate_limit_reached_type.is_some()
            || full().next().is_some()
            || (every && account.refused)
            || (planless && spent);
        if !used || (account.credits && !account.spent) {
            return None;
        }
        let window = full().filter_map(|window| window.resets_at).max();
        // Either one resetting gives room again.
        let resets = window.into_iter().chain(account.spend_resets).min();
        Some(Limit {
            family,
            until: resets.and_then(local),
        })
    }
}

impl Window {
    fn is_full(&self) -> bool {
        self.used_percent >= 100
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::client::Family;

    const RESETS: i64 = 1_798_774_364;

    /// A snapshot as Codex 0.172.0 writes one.
    fn snapshot(id: &str, model: Option<&str>, used: u32, credits: bool) -> Value {
        json!({
            "limitId": id,
            "normalModelSlug": model,
            "primary": {"usedPercent": 0, "windowDurationMins": 300, "resetsAt": RESETS + 60},
            "secondary": {"usedPercent": used, "windowDurationMins": 10080, "resetsAt": RESETS},
            "credits": {"hasCredits": credits, "unlimited": false, "balance": "0"},
            "individualLimit": null,
            "spendControlReached": false,
            "rateLimitReachedType": null,
        })
    }

    fn answer(allowed: &Value, snapshots: &[Value]) -> RateLimits {
        let each: serde_json::Map<_, _> = snapshots
            .iter()
            .map(|one| (one["limitId"].as_str().unwrap().to_owned(), one.clone()))
            .collect();
        serde_json::from_value(json!({
            "ordinaryUsageAllowed": allowed,
            "rateLimits": snapshots[0],
            "rateLimitsByLimitId": each,
        }))
        .unwrap()
    }

    fn read(allowed: &Value, snapshots: &[Value]) -> Limits {
        answer(allowed, snapshots).into()
    }

    fn stopped(family: Option<Family>) -> Limit {
        Limit {
            family,
            until: DateTime::from_timestamp(RESETS, 0).map(|at| at.fixed_offset()),
        }
    }

    #[test]
    fn a_full_window_stops_its_model_or_every_model_unless_the_account_has_credits() {
        let astra = Some("gpt-6.1-astra");
        let room = snapshot("codex", None, 40, false);
        let mut spent = snapshot("codex", None, 100, true);
        spent["spendControlReached"] = json!(true);
        spent["individualLimit"] =
            json!({"limit": "10", "used": "10", "remainingPercent": 0, "resetsAt": RESETS});
        let mut spent_with_room = spent.clone();
        spent_with_room["secondary"]["usedPercent"] = json!(5);
        let paying = snapshot("codex", None, 40, true);
        let cases: [(Vec<Value>, &[Option<Family>]); 9] = [
            (vec![room.clone()], &[]),
            (vec![snapshot("codex", None, 100, false)], &[None]),
            (vec![snapshot("codex", None, 100, true)], &[]),
            (vec![spent], &[None]),
            (vec![spent_with_room.clone()], &[]),
            (
                vec![spent_with_room, snapshot("astra", astra, 100, true)],
                &[Some(Family::Astra)],
            ),
            (vec![paying, snapshot("astra", astra, 100, false)], &[]),
            (
                vec![room.clone(), snapshot("astra", astra, 100, false)],
                &[Some(Family::Astra)],
            ),
            (vec![room, snapshot("other", None, 100, false)], &[]),
        ];
        for (snapshots, expected) in cases {
            let limits = read(&json!(true), &snapshots);

            let expected = expected.iter().copied().map(stopped).collect();
            assert_eq!(limits, Limits::new(expected), "{snapshots:?}");
        }
    }

    #[test]
    fn each_window_says_what_it_counts_and_how_much_is_used() {
        let mut named = snapshot("astra", Some("gpt-6.1-astra"), 70, false);
        named["limitName"] = json!("Astra");
        named["primary"] = Value::Null;
        let mut bare = snapshot("codex", None, 40, false);
        bare["primary"] = json!({"usedPercent": 3, "windowDurationMins": null, "resetsAt": null});
        let resets = DateTime::from_timestamp(RESETS, 0).map(|at| at.fixed_offset());
        let week = || Period::Lasting(TimeDelta::weeks(1));
        let expected = [
            (Period::Named("shorter".to_owned()), None, 3, None),
            (week(), None, 40, resets),
            (week(), Some("Astra"), 70, resets),
        ]
        .map(|(period, counts, used, resets)| usage::Window {
            period,
            counts: counts.map(str::to_owned),
            used: Used::from_percent(f64::from(used)),
            resets,
        });

        let windows = answer(&json!(true), &[named, bare]).windows();

        assert_eq!(windows, expected);
    }

    #[test]
    fn codex_saying_no_more_use_is_allowed_stops_every_model() {
        let limits = read(&json!(false), &[snapshot("codex", None, 40, false)]);

        assert_eq!(
            limits,
            Limits::new(vec![Limit {
                family: None,
                until: None
            }])
        );
    }
}
