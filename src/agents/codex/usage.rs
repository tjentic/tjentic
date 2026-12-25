//! What Codex's account has left, from its app-server, which uses no model.

use chrono::{DateTime, Local};

use super::{
    FindError, Program,
    driver::{self, ModelError},
    server::{self, Server},
    wire::{Model, RateLimits, RateLimitsRead, Snapshot, Window},
};
use crate::domain::{
    client::Client,
    usage::{Limit, Limits},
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

/// The limits Codex's account is at now, and the model families it isn't offered.
///
/// # Errors
///
/// [`Error`] when Codex is missing, not signed in or doesn't answer.
pub fn limits() -> Result<Limits, Error> {
    let mut server = Server::start(Program::find()?.command(), env!("CARGO_PKG_VERSION"))?;
    let read = server.call(&RateLimitsRead {})?;
    let offered = driver::models(&mut server)?;
    server.close();
    let missing = Client::Codex
        .families()
        .filter(|family| !offered.iter().any(|model| model.release(*family).is_some()))
        .collect();
    Ok(Limits::from(read).without(missing))
}

impl From<RateLimits> for Limits {
    fn from(read: RateLimits) -> Self {
        let snapshots = match read.rate_limits_by_limit_id {
            Some(each) if !each.is_empty() => each.into_values().collect(),
            _ => vec![read.rate_limits],
        };
        // Credits and their spend limit are the account's, though one limit alone may carry them.
        let spent = |snapshot: &&Snapshot| snapshot.spend_control_reached == Some(true);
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

impl Snapshot {
    /// The limit this is once reached, or `None` while it has room or stops no model TJ uses.
    fn limit(self, account: &Account) -> Option<Limit> {
        let every = self.limit_id.as_deref().is_none_or(|id| id == EVERY_MODEL);
        let family = if every {
            None
        } else {
            let model = Model {
                model: self.normal_model_slug?,
            };
            Some(
                Client::Codex
                    .families()
                    .find(|family| model.release(*family).is_some())?,
            )
        };
        let windows = [self.primary, self.secondary];
        let full = || windows.iter().flatten().filter(|window| window.is_full());
        // Without a plan's windows, the spend limit is the only one.
        let planless = windows.iter().all(Option::is_none);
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
            until: resets
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
                .map(|at| at.with_timezone(&Local).fixed_offset()),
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

    fn read(allowed: &Value, snapshots: &[Value]) -> Limits {
        let each: serde_json::Map<_, _> = snapshots
            .iter()
            .map(|one| (one["limitId"].as_str().unwrap().to_owned(), one.clone()))
            .collect();
        let read: RateLimits = serde_json::from_value(json!({
            "ordinaryUsageAllowed": allowed,
            "rateLimits": snapshots[0],
            "rateLimitsByLimitId": each,
        }))
        .unwrap();
        read.into()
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
