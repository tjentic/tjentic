//! What Claude's account has left, from the `get_usage` request of its stream-json mode, which
//! uses no model.

use std::{
    io::{self, Write as _},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use chrono::{DateTime, FixedOffset, Local, TimeDelta, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use strum::VariantArray as _;

use super::{MissingError, SettingsFile};
use crate::{
    command,
    development::CommandExt as _,
    domain::{
        client::{Client, Family},
        session::Caller,
        usage::{self, Limit, Limits, Period, Used},
    },
    worktree::CommandExt as _,
};

/// How long Claude has to start, answer and exit.
const PATIENCE: Duration = Duration::from_secs(30);
/// Claude reading requests, with none of the user's settings, servers or tools, and keeping no
/// conversation.
const ARGUMENTS: [&str; 9] = [
    "-p",
    "--input-format=stream-json",
    "--output-format=stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--setting-sources=",
    "--tools=",
    "--no-chrome",
];

/// Claude didn't say what its account has left.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Claude Code isn't installed.
    #[error(transparent)]
    Missing(#[from] MissingError),
    /// Its settings couldn't be read.
    #[error("cannot read Claude Code's settings in its profile")]
    Settings(#[source] io::Error),
    /// It couldn't be asked.
    #[error("cannot ask Claude Code for its limits")]
    Ask(#[source] io::Error),
    /// It didn't finish in time.
    #[error("Claude Code took more than {} seconds to say its limits", PATIENCE.as_secs())]
    Timeout,
    /// It ended without an answer.
    #[error("Claude Code gave no answer about its limits")]
    Unanswered,
    /// It refused the request.
    #[error("Claude Code refused to say its limits: {0}")]
    Refused(String),
    /// It isn't signed in with a plan that has limits to read.
    #[error("Claude Code isn't signed in with a plan whose limits it can read")]
    NoPlan,
    /// Its answer isn't what TJ knows.
    #[error("Claude Code gave its limits in a form TJ can't read")]
    Unreadable(#[source] serde_json::Error),
}

/// What the account of Claude's profile `profile` has left of its plan, and the limits it is at now.
///
/// Claude runs without the user's plugins and hooks, which take seconds to load, but in the
/// environment their settings give it, which may choose the account or the way to it.
///
/// # Errors
///
/// [`Error`] when Claude is missing, not signed in with a plan or doesn't answer.
pub fn read(profile: &Path) -> Result<usage::Usage, Error> {
    let program = which::which("claude").map_err(MissingError)?;
    let settings = SettingsFile(profile.join("settings.json"))
        .value()
        .map_err(Error::Settings)?;
    // An API key's use has no plan's limits.
    if settings.get("apiKeyHelper").is_some() {
        return Err(Error::NoPlan);
    }
    let mut claude = Command::new(program);
    claude.on_own_profiles();
    claude.without_repository();
    for marker in Caller::MARKERS {
        claude.env_remove(marker);
    }
    let own = settings.get("env").and_then(Value::as_object);
    claude.envs(
        own.into_iter()
            .flatten()
            .filter_map(|(name, value)| Some((name, value.as_str()?))),
    );
    claude
        .args(ARGUMENTS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut running = command::Group::shared(claude).spawn().map_err(Error::Ask)?;
    let request = json!({
        "type": "control_request",
        "request_id": "usage",
        "request": {"subtype": "get_usage"},
    });
    if let Some(mut input) = running.stdin() {
        // Closed once written, which ends Claude after it answers.
        writeln!(input, "{request}").map_err(Error::Ask)?;
    }
    let output = running
        .output_until(PATIENCE, &AtomicBool::new(false))
        .map_err(Error::Ask)?
        .ok_or(Error::Timeout)?;
    Answer::read(&String::from_utf8_lossy(&output.stdout))?.usage()
}

/// The answer to `get_usage`, as far as TJ reads it.
#[derive(Debug, Deserialize)]
struct Answer {
    rate_limits: Option<Usage>,
}

#[derive(Debug, Deserialize)]
struct Usage {
    limits: Vec<Window>,
    extra_usage: Option<Extra>,
}

/// One limit of the plan.
#[derive(Debug, Deserialize)]
struct Window {
    /// Which of the plan's windows it is, such as `session` or `weekly_scoped`.
    kind: Option<String>,
    percent: f64,
    resets_at: Option<DateTime<Utc>>,
    scope: Option<Scope>,
}

/// What a limit counts, when not everything.
#[derive(Debug, Deserialize)]
struct Scope {
    model: Option<Model>,
    /// The product it counts, by name, when not a model.
    #[serde(default)]
    surface: Value,
}

#[derive(Debug, Deserialize)]
struct Model {
    display_name: String,
}

/// Usage paid for beyond the plan.
#[derive(Debug, Deserialize)]
struct Extra {
    is_enabled: bool,
    #[serde(default)]
    spend_limit_reached: bool,
}

impl Answer {
    /// The answer among the lines Claude printed.
    fn read(printed: &str) -> Result<Self, Error> {
        let answer = printed
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|line| line["type"] == "control_response")
            .ok_or(Error::Unanswered)?;
        let answer = &answer["response"];
        if answer["subtype"] != "success" {
            let said = answer["error"].as_str().unwrap_or("no reason given");
            return Err(Error::Refused(said.to_owned()));
        }
        Self::deserialize(&answer["response"]).map_err(Error::Unreadable)
    }

    fn usage(self) -> Result<usage::Usage, Error> {
        let usage = self.rate_limits.ok_or(Error::NoPlan)?;
        Ok(usage::Usage {
            windows: usage.limits.iter().map(Window::window).collect(),
            limits: usage.limits(),
        })
    }
}

impl Usage {
    fn limits(self) -> Limits {
        // Past the plan's limits, work goes on while the account pays for more.
        if self
            .extra_usage
            .is_some_and(|extra| extra.is_enabled && !extra.spend_limit_reached)
        {
            return Limits::default();
        }
        let reached = self
            .limits
            .into_iter()
            .filter(|window| window.percent >= 100.0)
            .filter_map(Window::limit)
            .collect();
        Limits::new(reached)
    }
}

impl Window {
    /// How much of this window is used.
    fn window(&self) -> usage::Window {
        let kind = self.kind.as_deref().unwrap_or("unnamed");
        let period = match kind {
            "session" => Period::Lasting(TimeDelta::hours(5)),
            _ if kind.starts_with("weekly") => Period::Lasting(TimeDelta::weeks(1)),
            _ => Period::Named(kind.to_owned()),
        };
        usage::Window {
            period,
            counts: self.scope.as_ref().map(|scope| {
                let model = scope
                    .model
                    .as_ref()
                    .map(|model| model.display_name.as_str());
                let name = model.or_else(|| scope.surface.as_str());
                name.unwrap_or("part of the plan").to_owned()
            }),
            used: Used::from_percent(self.percent),
            resets: self.resets(),
        }
    }

    /// When it resets, in the user's time zone.
    fn resets(&self) -> Option<DateTime<FixedOffset>> {
        self.resets_at
            .map(|at| at.with_timezone(&Local).fixed_offset())
    }

    /// The limit this window is, or `None` for one that stops no model TJ uses.
    fn limit(self) -> Option<Limit> {
        let until = self.resets();
        let family = match self.scope {
            None => None,
            Some(scope) => {
                let name = scope.model?.display_name.to_lowercase();
                Some(
                    *Family::VARIANTS
                        .iter()
                        .filter(|family| family.client() == Client::Claude)
                        .find(|family| name.contains(&family.to_string()))?,
                )
            }
        };
        Some(Limit { family, until })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Claude Code 2.1.358 answers with these limits and extra usage.
    fn answer(limits: &Value, extra: &Value) -> String {
        json!({"type": "control_response", "response": {
            "subtype": "success",
            "request_id": "usage",
            "response": {"rate_limits": {"limits": limits, "extra_usage": extra}},
        }})
        .to_string()
    }

    fn window(percent: u32, scope: &Value) -> Value {
        json!({"kind": "weekly", "percent": percent, "resets_at": "2026-12-30T02:00:00+00:00", "scope": scope})
    }

    #[test]
    fn a_full_window_stops_its_model_or_every_model_unless_the_account_pays_for_more() {
        let fable = json!({"model": {"display_name": "Fable", "id": null}, "surface": null});
        let surface = json!({"model": null, "surface": "cowork"});
        let off = json!({"is_enabled": false, "spend_limit_reached": false});
        let paying = json!({"is_enabled": true, "spend_limit_reached": false});
        let spent = json!({"is_enabled": true, "spend_limit_reached": true});
        let cases: [(Value, &Value, &[Option<Family>]); 6] = [
            (
                json!([window(99, &Value::Null), window(99, &fable)]),
                &off,
                &[],
            ),
            (
                json!([window(78, &Value::Null), window(100, &fable)]),
                &off,
                &[Some(Family::Fable)],
            ),
            (json!([window(100, &Value::Null)]), &off, &[None]),
            (json!([window(100, &surface)]), &off, &[]),
            (json!([window(100, &Value::Null)]), &paying, &[]),
            (json!([window(100, &fable)]), &spent, &[Some(Family::Fable)]),
        ];
        for (windows, extra, expected) in cases {
            let until = DateTime::parse_from_rfc3339("2026-12-30T02:00:00+00:00").unwrap();
            let expected = expected
                .iter()
                .map(|&family| Limit {
                    family,
                    until: Some(until),
                })
                .collect();

            let limits = Answer::read(&answer(&windows, extra))
                .unwrap()
                .usage()
                .unwrap()
                .limits;

            assert_eq!(limits, Limits::new(expected), "{windows} {extra}");
        }
    }

    #[test]
    fn each_window_says_what_it_counts_and_how_much_is_used() {
        let week = || Period::Lasting(TimeDelta::weeks(1));
        let fable = json!({"model": {"display_name": "Fable"}, "surface": null});
        let surface = json!({"model": null, "surface": "cowork"});
        let limits = json!([
            {"kind": "session", "percent": 12.7, "resets_at": null, "scope": null},
            {"kind": "weekly_all", "percent": 41, "resets_at": "2026-12-30T02:00:00+00:00", "scope": null},
            {"kind": "weekly_scoped", "percent": 100, "resets_at": "2026-12-30T02:00:00+00:00", "scope": fable},
            {"kind": "weekly_scoped", "percent": 0, "resets_at": null, "scope": surface},
            {"kind": "monthly", "percent": 3, "resets_at": null, "scope": null},
        ]);
        let until = DateTime::parse_from_rfc3339("2026-12-30T02:00:00+00:00").ok();
        let expected = [
            (Period::Lasting(TimeDelta::hours(5)), None, 12, None),
            (week(), None, 41, until),
            (week(), Some("Fable"), 100, until),
            (week(), Some("cowork"), 0, None),
            (Period::Named("monthly".to_owned()), None, 3, None),
        ]
        .map(|(period, counts, used, resets)| usage::Window {
            period,
            counts: counts.map(str::to_owned),
            used: Used::from_percent(f64::from(used)),
            resets,
        });

        let usage = Answer::read(&answer(&limits, &Value::Null))
            .unwrap()
            .usage()
            .unwrap();

        assert_eq!(usage.windows, expected);
    }

    #[test]
    fn an_answer_without_limits_says_why() {
        let refused = json!({"type": "control_response", "response": {"subtype": "error", "error": "Unknown subtype"}});
        let signed_out = json!({"type": "control_response", "response": {"subtype": "success", "response": {"rate_limits": null}}});
        let changed = json!({"type": "control_response", "response": {"subtype": "success", "response": {"rate_limits": {"windows": []}}}});
        for (printed, expected) in [
            (String::new(), "gave no answer"),
            (refused.to_string(), "Unknown subtype"),
            (signed_out.to_string(), "isn't signed in with a plan"),
            (changed.to_string(), "a form TJ can't read"),
        ] {
            let error = Answer::read(&printed)
                .and_then(Answer::usage)
                .unwrap_err()
                .to_string();

            assert!(error.contains(expected), "{error}");
        }
    }
}
