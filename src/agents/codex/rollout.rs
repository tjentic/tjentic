//! What a thread's rollout, the file Codex writes it to, says of its latest turn: whether it has
//! ended, and what the thread runs with now.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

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
};

/// Codex's collaboration mode when it isn't planning.
const DEFAULT_MODE: &str = "default";

/// A thread's rollout, read from where the last read of it stopped.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::agents) struct Rollout {
    path: PathBuf,
    /// Up to where it has been read, the end of a whole line.
    read: u64,
    latest: Latest,
}

/// What a rollout last said.
#[derive(Debug, Default, Clone, PartialEq)]
pub(in crate::agents) struct Latest {
    /// Whether a turn has begun and not ended.
    pub(super) in_turn: bool,
    /// The model and effort the thread runs with, a switch at rest included. `None` when it
    /// leaves the effort to the model, or the model is of no family TJ knows.
    pub(in crate::agents) setting: Option<Setting>,
    /// Whether it is in Codex's Plan mode, or another that isn't the default.
    pub(super) planning: bool,
    /// What it may do without asking.
    pub(in crate::agents) permissions: Option<Permissions>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    /// What a turn runs with.
    TurnContext { payload: Box<Settings> },
    /// Something that happened in the thread.
    EventMsg { payload: Event },
    #[serde(other)]
    Other,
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
    fn add(&mut self, line: Line) {
        match line {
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
                self.permissions = Some(settings.permissions.permissions());
            }
            Line::EventMsg {
                payload: Event::TaskStarted,
            } => self.in_turn = true,
            Line::EventMsg {
                payload: Event::TaskComplete | Event::TurnAborted,
            } => self.in_turn = false,
            Line::EventMsg {
                payload: Event::Other,
            }
            | Line::Other => {}
        }
    }
}

impl Rollout {
    /// The rollout `server` keeps `thread` in, none of it read yet, or `None` where it has no
    /// such thread.
    pub(in crate::agents) fn of(
        server: &mut Server,
        thread: Uuid,
    ) -> Result<Option<Self>, server::Error> {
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
            .map(Self::new))
    }

    fn new(path: PathBuf) -> Self {
        Self {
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
    pub(in crate::agents) fn latest(&mut self) -> io::Result<&Latest> {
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
            if let Ok(line) = serde_json::from_slice(&line) {
                self.latest.add(line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use serde_json::json;

    use super::*;

    #[test]
    fn a_rollout_says_whether_its_turn_ended_and_what_was_switched_since() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut rollout = Rollout::new(file.path().to_path_buf());
        let event = |kind: &str| json!({"type": "event_msg", "payload": {"type": kind}});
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
            let setting = latest.setting.map(|setting| setting.to_string());
            (latest.in_turn, setting, latest.planning)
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
    }

    #[test]
    fn a_line_codex_is_still_writing_is_read_once_it_is_whole() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut rollout = Rollout::new(file.path().to_path_buf());
        let line = json!({"type": "event_msg", "payload": {"type": "task_started"}}).to_string();
        let (start, end) = line.split_at(20);

        write!(file, "{start}").unwrap();
        assert!(!rollout.latest().unwrap().in_turn);
        writeln!(file, "{end}").unwrap();
        assert!(rollout.latest().unwrap().in_turn);
    }
}
