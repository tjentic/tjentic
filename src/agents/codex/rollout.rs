//! What a thread's rollout, the file Codex writes it to, says of its latest turn: whether it has
//! ended, and what the thread runs with now.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_with::{DefaultOnError, serde_as};
use uuid::Uuid;

use super::{
    permissions::{Permissions, Recorded},
    server::{self, Server},
    wire::ThreadNamed,
};
use crate::domain::{
    client::{Client, Effort, Family},
    lane::Setting,
    session::spent::{Spent, Tokens},
};

/// Codex's collaboration mode when it isn't planning.
const DEFAULT_MODE: &str = "default";

/// A thread's rollout, read from where the last read of it stopped.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rollout {
    thread: Uuid,
    path: PathBuf,
    /// Up to where it has been read, the end of a whole line.
    read: u64,
    latest: Latest,
}

/// What a rollout last said.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Latest {
    /// When the turn began that hasn't ended.
    turn: Option<DateTime<Utc>>,
    /// The model and effort the thread runs with, a switch at rest included. `None` when it
    /// leaves the effort to the model, or the model is of no family TJ knows.
    pub(super) setting: Option<Setting>,
    /// Whether it is in Codex's Plan mode, or another that isn't the default.
    pub(super) planning: bool,
    /// What it may do without asking, as the latest line that says so records it.
    recorded: Option<Recorded>,
    /// What its own replies used.
    pub(super) spent: Spent,
}

/// One of its lines.
#[derive(Deserialize)]
struct Entry {
    /// When Codex wrote it.
    timestamp: Option<DateTime<Utc>>,
    #[serde(flatten)]
    line: Line,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    /// What a turn runs with.
    TurnContext { payload: Box<Settings> },
    /// Something that happened in the thread.
    EventMsg { payload: Event },
    /// What one reply used.
    TokenUsageRecord { payload: Used },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Used {
    /// The thread the reply is in, which a thread Codex started from another isn't for the lines
    /// it has of that one.
    thread_id: Uuid,
    usage: Usage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    /// All it read, from the cache or not.
    #[serde(rename = "input_tokens")]
    read: u64,
    #[serde(rename = "cached_input_tokens")]
    cached: u64,
    #[serde(rename = "output_tokens")]
    written: u64,
}

impl Usage {
    fn tokens(&self) -> Tokens {
        Tokens {
            new: self.read.saturating_sub(self.cached),
            cached: self.cached,
            written: self.written,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    TaskStarted,
    TaskComplete,
    TurnAborted,
    /// What the thread's next turn runs with, written as the user switches it.
    ThreadSettingsApplied {
        thread_settings: Box<Settings>,
    },
    #[serde(other)]
    Other,
}

#[serde_as]
#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    #[serde_as(as = "DefaultOnError")]
    model: Option<String>,
    /// A thread's settings name it `reasoning_effort`, and a turn's `effort`.
    #[serde(alias = "reasoning_effort")]
    #[serde_as(as = "DefaultOnError")]
    effort: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    collaboration_mode: Option<Mode>,
    #[serde(flatten)]
    permissions: Recorded,
}

#[derive(Deserialize)]
struct Mode {
    mode: String,
}

impl Settings {
    fn setting(&self) -> Option<Setting> {
        let family = Family::of_model(self.model.as_deref()?, Client::Codex)?;
        let effort = Effort::new(self.effort.clone()?).ok()?;
        Some(Setting::new(family, effort))
    }
}

impl Latest {
    /// What it may do without asking, the strictest where it doesn't say.
    pub(super) fn permissions(&self) -> Permissions {
        self.recorded.clone().unwrap_or_default().permissions()
    }

    /// Whether a turn goes on in the Codex that has run `since` then. One that began before was
    /// cut off with the Codex it ran in, which wrote no end of it.
    pub(super) fn in_turn(&self, since: DateTime<Utc>) -> bool {
        self.turn.is_some_and(|began| began >= since)
    }

    /// Take in `entry` of the rollout of `thread`.
    fn add(&mut self, entry: Entry, thread: Uuid) {
        match entry.line {
            Line::TurnContext { payload: settings }
            | Line::EventMsg {
                payload:
                    Event::ThreadSettingsApplied {
                        thread_settings: settings,
                    },
            } => {
                self.setting = settings.setting();
                self.planning = settings
                    .collaboration_mode
                    .is_some_and(|mode| mode.mode != DEFAULT_MODE);
                let before = self.recorded.take().unwrap_or_default();
                self.recorded = Some(settings.permissions.after(&before));
            }
            Line::EventMsg {
                payload: Event::TaskStarted,
            } => {
                // One whose time isn't known may go on now.
                self.turn = Some(entry.timestamp.unwrap_or(DateTime::<Utc>::MAX_UTC));
            }
            Line::EventMsg {
                payload: Event::TaskComplete | Event::TurnAborted,
            } => self.turn = None,
            Line::TokenUsageRecord { payload } if payload.thread_id == thread => {
                self.spent.add(self.setting.clone(), payload.usage.tokens());
            }
            Line::EventMsg {
                payload: Event::Other,
            }
            | Line::TokenUsageRecord { .. }
            | Line::Other => {}
        }
    }
}

impl Rollout {
    /// The rollout `server` keeps `thread` in, none of it read yet, or `None` where it has no
    /// such thread.
    pub(super) fn of(server: &mut Server, thread: Uuid) -> Result<Option<Self>, server::Error> {
        let found = server.call(&ThreadNamed {
            current_account_only: true,
            model_providers: Vec::new(),
            source_kinds: vec!["cli", "vscode", "exec", "appServer"],
            included_thread_ids: vec![thread.to_string()],
        })?;
        Ok(found
            .data
            .into_iter()
            .find(|found| Uuid::parse_str(&found.id).ok() == Some(thread))
            .and_then(|found| found.path)
            .map(|path| Self::new(thread, path)))
    }

    fn new(thread: Uuid, path: PathBuf) -> Self {
        Self {
            thread,
            path,
            read: 0,
            latest: Latest::default(),
        }
    }

    /// Its file.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// What it says now, read on from the last whole line.
    pub(super) fn latest(&mut self) -> io::Result<&Latest> {
        let mut file = BufReader::new(File::open(&self.path)?);
        file.seek(SeekFrom::Start(self.read))?;
        let mut line = Vec::new();
        loop {
            line.clear();
            let length = file.read_until(b'\n', &mut line)?;
            // Codex is still writing a line that has no end.
            if line.last() != Some(&b'\n') {
                return Ok(&self.latest);
            }
            self.read += length as u64;
            // A line of a kind TJ can't read says nothing it needs.
            if let Ok(entry) = serde_json::from_slice(&line) {
                self.latest.add(entry, self.thread);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use chrono::TimeDelta;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_rollout_says_whether_its_turn_ended_and_what_was_switched_since() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut rollout = Rollout::new(Uuid::new_v4(), file.path().to_path_buf());
        let since = Utc::now();
        let event = |kind: &str| json!({"timestamp": since, "type": "event_msg", "payload": {"type": kind}});
        let turn = |model: &str, effort: serde_json::Value| {
            json!({"type": "turn_context", "payload": {"model": model, "effort": effort,
                "collaboration_mode": {"mode": "default"}}})
        };
        let switched = |effort: &str, mode: &str| {
            json!({"type": "event_msg", "payload": {"type": "thread_settings_applied",
                "thread_settings": {"model": "gpt-6-luna", "reasoning_effort": effort,
                    "collaboration_mode": {"mode": mode}}}})
        };
        let mut says = |lines: &[serde_json::Value]| {
            for line in lines {
                writeln!(file, "{line}").unwrap();
            }
            let latest = rollout.latest().unwrap().clone();
            let setting = latest.setting.as_ref().map(ToString::to_string);
            (latest.in_turn(since), setting, latest.planning)
        };

        assert_eq!(says(&[]), (false, None, false));
        let begun = [event("task_started"), turn("gpt-6.2-sol", json!("high"))];
        assert_eq!(says(&begun), (true, Some("Sol, high".to_owned()), false));
        assert_eq!(
            says(&[
                json!({"type": "response_item", "payload": {}}),
                event("task_complete")
            ]),
            (false, Some("Sol, high".to_owned()), false)
        );
        assert_eq!(
            says(&[switched("low", "plan")]),
            (false, Some("Luna, low".to_owned()), true)
        );
        // The effort is the model's own.
        let begun = [event("task_started"), turn("gpt-6.2-sol", json!(null))];
        assert_eq!(says(&begun), (true, None, false));
        assert_eq!(says(&[event("turn_aborted")]), (false, None, false));
        // Cut off with the Codex before this one, which wrote no end of it.
        let mut cut = event("task_started");
        cut["timestamp"] = json!(since - TimeDelta::seconds(1));
        assert_eq!(says(&[cut]), (false, None, false));
    }

    /// Codex 0.172.0 records the older setting's sandbox with a turn and not with a switch at rest.
    #[test]
    fn a_switch_at_rest_keeps_the_older_sandbox_until_it_changes_the_permissions() {
        let profile = |writes: &str| json!({"type": "managed", "file_system": {"entries": [{"path": writes}]}});
        let turn = json!({"type": "turn_context", "payload": {"approval_policy": "on-request",
            "permission_profile": profile("/work"),
            "sandbox_policy": {"type": "workspace-write", "network_access": false}}});
        let switched = |policy: &str, profile: serde_json::Value| {
            json!({"type": "event_msg", "payload": {"type": "thread_settings_applied",
                "thread_settings": {"approval_policy": policy, "permission_profile": profile}}})
        };
        let mut latest = Latest::default();
        let mut says = |line: &serde_json::Value| {
            let line = serde_json::from_value(line.clone()).unwrap();
            latest.add(line, Uuid::new_v4());
            latest.permissions()
        };

        let began = says(&turn);
        assert_ne!(began, Permissions::default());
        assert_eq!(says(&switched("on-request", profile("/work"))), began);
        let asks_less = says(&switched("never", profile("/work")));
        assert_ne!(asks_less, began);
        assert_ne!(asks_less, Permissions::default());
        for other in [profile("/data"), json!(null)] {
            says(&turn);
            assert_eq!(says(&switched("on-request", other)), Permissions::default());
        }
    }

    #[test]
    fn a_line_codex_is_still_writing_is_read_once_it_is_whole() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut rollout = Rollout::new(Uuid::new_v4(), file.path().to_path_buf());
        let since = Utc::now();
        let line = json!({"timestamp": since, "type": "event_msg",
            "payload": {"type": "task_started"}})
        .to_string();
        let (start, end) = line.split_at(20);

        write!(file, "{start}").unwrap();
        assert!(!rollout.latest().unwrap().in_turn(since));
        writeln!(file, "{end}").unwrap();
        assert!(rollout.latest().unwrap().in_turn(since));
    }

    #[test]
    fn a_thread_spent_its_own_replies_on_what_each_ran_with() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let (thread, other) = (Uuid::new_v4(), Uuid::new_v4());
        let turn = |model: &str| json!({"type": "turn_context", "payload": {"model": model, "effort": "high"}});
        let used = |thread: Uuid, input: u64, cached: u64, output: u64| {
            json!({"type": "token_usage_record", "payload": {"thread_id": thread, "usage":
                {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": output}}})
        };
        for line in [
            turn("gpt-6.2-sol"),
            used(other, 9, 9, 9),
            used(thread, 100, 0, 1),
            used(thread, 130, 100, 2),
            turn("gpt-6-luna"),
            used(thread, 150, 130, 3),
        ] {
            writeln!(file, "{line}").unwrap();
        }
        let mut rollout = Rollout::new(thread, file.path().to_path_buf());

        let spent = &rollout.latest().unwrap().spent;

        let each = spent.each().iter().map(|(setting, tokens)| {
            let setting = setting.as_ref().map(ToString::to_string);
            (setting, tokens.new, tokens.cached, tokens.written)
        });
        assert_eq!(
            each.collect::<Vec<_>>(),
            [
                (Some("Sol, high".to_owned()), 130, 100, 3),
                (Some("Luna, high".to_owned()), 20, 130, 3)
            ]
        );
    }
}
