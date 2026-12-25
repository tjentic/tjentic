//! What Claude's account has left, from the `get_usage` request of its stream-json mode, which
//! uses no model.

use std::{
    io::{self, Write as _},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use chrono::{DateTime, Local, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use strum::VariantArray as _;

use super::{MissingError, SettingsFile};
use crate::{
    command,
    domain::{
        client::{Client, Family},
        session::Caller,
        usage::{Limit, Limits},
    },
    worktree::CommandExt as _,
};

/// How long Claude has to start, answer and exit.
const PATIENCE: Duration = Duration::from_secs(30);
/// Claude's record of the folders it opened, and which of them the user trusts.
const RECORD: &str = ".claude.json";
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

/// The limits the account of Claude's profile `profile` is at now.
///
/// Claude runs without the user's plugins and hooks, which take seconds to load, but in the
/// environment their settings give it, which may choose the account or the way to it.
///
/// # Errors
///
/// [`Error`] when Claude is missing, not signed in with a plan or doesn't answer.
pub fn limits(profile: &Path) -> Result<Limits, Error> {
    let program = which::which("claude").map_err(MissingError)?;
    let settings = SettingsFile(profile.join("settings.json"))
        .value()
        .map_err(Error::Settings)?;
    // An API key's use has no plan's limits.
    if settings.get("apiKeyHelper").is_some() {
        return Err(Error::NoPlan);
    }
    let mut claude = Command::new(program);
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
    Answer::read(&String::from_utf8_lossy(&output.stdout))?.limits()
}

/// Whether Claude, with its profile at `profile`, opens `folder` without asking whether the user
/// trusts it: they trusted it or a folder above it before.
///
/// # Errors
///
/// [`io::Error`] when Claude's record of that can't be read.
pub fn trusts(profile: &Path, folder: &Path) -> io::Result<bool> {
    // In the profile `CLAUDE_CONFIG_DIR` names, or beside the default one, `~/.claude`.
    let mut record = SettingsFile(profile.join(RECORD)).value()?;
    if record.is_null()
        && let Some(home) = profile.parent()
    {
        record = SettingsFile(home.join(RECORD)).value()?;
    }
    let Some(projects) = record.get("projects").and_then(Value::as_object) else {
        return Ok(false);
    };
    Ok(projects
        .iter()
        .filter(|(_, project)| project["hasTrustDialogAccepted"] == true)
        .any(|(trusted, _)| folder.starts_with(trusted)))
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
    percent: f64,
    resets_at: Option<DateTime<Utc>>,
    scope: Option<Scope>,
}

/// What a limit counts, when not everything.
#[derive(Debug, Deserialize)]
struct Scope {
    model: Option<Model>,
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

    fn limits(self) -> Result<Limits, Error> {
        let usage = self.rate_limits.ok_or(Error::NoPlan)?;
        // Past the plan's limits, work goes on while the account pays for more.
        if usage
            .extra_usage
            .is_some_and(|extra| extra.is_enabled && !extra.spend_limit_reached)
        {
            return Ok(Limits::default());
        }
        let reached = usage
            .limits
            .into_iter()
            .filter(|window| window.percent >= 100.0)
            .filter_map(Window::limit)
            .collect();
        Ok(Limits::new(reached))
    }
}

impl Window {
    /// The limit this window is, or `None` for one that stops no model TJ uses.
    fn limit(self) -> Option<Limit> {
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
        Some(Limit {
            family,
            until: self
                .resets_at
                .map(|at| at.with_timezone(&Local).fixed_offset()),
        })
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
                .limits()
                .unwrap();

            assert_eq!(limits, Limits::new(expected), "{windows} {extra}");
        }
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
                .and_then(Answer::limits)
                .unwrap_err()
                .to_string();

            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn a_folder_is_trusted_with_one_above_it_in_either_place_claude_keeps_its_record() {
        let home = tempfile::tempdir().unwrap();
        let profile = home.path().join(".claude");
        std::fs::create_dir(&profile).unwrap();
        let (trusted, asked) = (home.path().join("work"), home.path().join("other"));
        let record = json!({"projects": {
            trusted.to_str().unwrap(): {"hasTrustDialogAccepted": true},
            asked.to_str().unwrap(): {"hasTrustDialogAccepted": false},
        }});
        assert!(!trusts(&profile, &trusted).unwrap());

        for folder in [home.path(), &profile] {
            let file = folder.join(RECORD);
            std::fs::write(&file, record.to_string()).unwrap();

            assert!(trusts(&profile, &trusted.join("widget")).unwrap());
            assert!(!trusts(&profile, &asked).unwrap());
            std::fs::remove_file(file).unwrap();
        }
    }
}
