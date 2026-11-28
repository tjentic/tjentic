use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

use super::{Conversation, Query};
use crate::domain::{
    owner::Host,
    session::{Handle, Processes},
};

/// A Claude Code profile directory (`CLAUDE_CONFIG_DIR`, normally `~/.claude`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    root: PathBuf,
}

/// Claude's saved conversations could not be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// A directory or transcript could not be read.
    #[error("cannot read Claude history at {path}")]
    Io {
        /// The unreadable path.
        path: PathBuf,
        /// The failure.
        #[source]
        source: io::Error,
    },
    /// Whether a recorded Claude process still runs is unknown.
    #[error(transparent)]
    Liveness(#[from] crate::domain::session::ProcessTableError),
    /// More than one transcript has this conversation id.
    #[error("more than one saved Claude conversation has id {0}")]
    Ambiguous(Uuid),
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> ReadError + '_ {
    move |source| ReadError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// What one transcript says about its conversation.
#[derive(Default)]
struct Transcript {
    cwd: Option<PathBuf>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    first_prompt: Option<String>,
    matched: bool,
}

fn text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

impl Transcript {
    fn read(path: &Path, id: Uuid, query: Option<&Query>) -> Result<Self, ReadError> {
        let file = File::open(path).map_err(io_error(path))?;
        let mut transcript = Self::default();
        let id = id.to_string();
        for line in BufReader::new(file).split(b'\n') {
            let line = line.map_err(io_error(path))?;
            // A transcript being written can end with a torn line; it is simply incomplete.
            let Ok(record) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            transcript.observe(&record, &id, query);
        }
        Ok(transcript)
    }

    fn observe(&mut self, record: &Value, id: &str, query: Option<&Query>) {
        let field = |name: &str| record.get(name).and_then(Value::as_str);
        match field("type") {
            Some("custom-title") => {
                self.custom_title = field("customTitle").map(str::to_owned);
                return;
            }
            Some("ai-title") => {
                self.ai_title = field("aiTitle").map(str::to_owned);
                return;
            }
            _ => {}
        }
        if field("sessionId") != Some(id) {
            return;
        }
        if self.cwd.is_none()
            && let Some(cwd) = field("cwd").map(PathBuf::from)
            && cwd.is_absolute()
        {
            self.cwd = Some(cwd);
        }
        let sidechain = record.get("isSidechain").and_then(Value::as_bool) == Some(true);
        let meta = record.get("isMeta").and_then(Value::as_bool) == Some(true);
        let role = field("type");
        if sidechain || meta || !matches!(role, Some("user" | "assistant")) {
            return;
        }
        let Some(content) = record.get("message").and_then(|m| m.get("content")) else {
            return;
        };
        let said = text(content);
        if role == Some("user") && self.first_prompt.is_none() {
            let prompt = said.trim();
            // Command wrappers and caveats are not what the developer typed.
            if !prompt.is_empty() && !prompt.starts_with('<') {
                self.first_prompt = Some(prompt.to_owned());
            }
        }
        if query.is_some_and(|q| q.matches(&said)) {
            self.matched = true;
        }
    }

    fn title(self) -> String {
        self.custom_title
            .or(self.ai_title)
            .or(self.first_prompt)
            .unwrap_or_default()
    }
}

fn modified(path: &Path) -> Result<DateTime<Utc>, ReadError> {
    let time = fs::metadata(path)
        .and_then(|m| m.modified())
        .map_err(io_error(path))?;
    Ok(DateTime::<Utc>::from(time))
}

impl Profile {
    /// Use a Claude profile directory.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Every top-level transcript; subagent transcripts live in per-session folders.
    fn transcripts(&self) -> Result<Vec<(Uuid, PathBuf)>, ReadError> {
        let projects = self.root.join("projects");
        let folders = match fs::read_dir(&projects) {
            Ok(folders) => folders,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(&projects)(error)),
        };
        let mut found = Vec::new();
        for folder in folders {
            let folder = folder.map_err(io_error(&projects))?.path();
            if !folder.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&folder).map_err(io_error(&folder))? {
                let path = entry.map_err(io_error(&folder))?.path();
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") || !path.is_file() {
                    continue;
                }
                if let Some(id) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                {
                    found.push((id, path));
                }
            }
        }
        Ok(found)
    }

    fn conversation(
        id: Uuid,
        path: &Path,
        query: Option<&Query>,
    ) -> Result<Option<Conversation>, ReadError> {
        let mut transcript = Transcript::read(path, id, query)?;
        // Without a recorded directory the conversation cannot be resumed in place.
        let Some(cwd) = transcript.cwd.take() else {
            return Ok(None);
        };
        let matched = transcript.matched;
        let title = transcript.title();
        if query.is_some_and(|q| !matched && !q.matches(&title)) {
            return Ok(None);
        }
        Ok(Some(Conversation::new(
            Handle::new(Host::Claude, id),
            cwd,
            title,
            modified(path)?,
        )))
    }

    /// Saved conversations, optionally only those whose title or messages contain `query`.
    pub fn conversations(&self, query: Option<&Query>) -> Result<Vec<Conversation>, ReadError> {
        let mut found = Vec::new();
        for (id, path) in self.transcripts()? {
            match Self::conversation(id, &path, query) {
                Ok(Some(conversation)) => found.push(conversation),
                Ok(None) => {}
                // Claude can remove a transcript between listing and reading it.
                Err(ReadError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(found)
    }

    /// The saved conversation with this exact id.
    pub fn find(&self, id: Uuid) -> Result<Option<Conversation>, ReadError> {
        let mut matching = self
            .transcripts()?
            .into_iter()
            .filter(|(found, _)| *found == id);
        let Some((_, path)) = matching.next() else {
            return Ok(None);
        };
        if matching.next().is_some() {
            return Err(ReadError::Ambiguous(id));
        }
        Self::conversation(id, &path, None)
    }

    /// The PID of a running Claude process that has this conversation open, if any.
    ///
    /// Claude records each interactive process in `sessions/<pid>.json`. A process that started
    /// after the record was written reuses the PID of one that has exited.
    pub fn running(&self, id: Uuid, processes: &impl Processes) -> Result<Option<u32>, ReadError> {
        let records = self.root.join("sessions");
        let entries = match fs::read_dir(&records) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(&records)(error)),
        };
        let id = id.to_string();
        for entry in entries {
            let path = entry.map_err(io_error(&records))?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                // Claude removes its record when it exits; a vanished record is not live.
                continue;
            };
            let Ok(record) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if record.get("sessionId").and_then(Value::as_str) != Some(id.as_str()) {
                continue;
            }
            let pid = record
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|pid| u32::try_from(pid).ok());
            let recorded = record
                .get("startedAt")
                .and_then(Value::as_i64)
                .and_then(DateTime::from_timestamp_millis);
            let (Some(pid), Some(recorded)) = (pid, recorded) else {
                continue;
            };
            if processes
                .started_at(pid)?
                .is_some_and(|started| started <= recorded + TimeDelta::seconds(2))
            {
                return Ok(Some(pid));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    const ID: &str = "019a0000-0000-7000-8000-000000000001";

    struct Table(HashMap<u32, DateTime<Utc>>);

    impl Processes for Table {
        fn started_at(
            &self,
            pid: u32,
        ) -> Result<Option<DateTime<Utc>>, crate::domain::session::ProcessTableError> {
            Ok(self.0.get(&pid).copied())
        }
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn profile() -> (tempfile::TempDir, Profile) {
        let root = tempfile::tempdir().unwrap();
        let profile = Profile::new(root.path().to_path_buf());
        (root, profile)
    }

    #[test]
    fn reads_directory_title_and_search_text_and_tolerates_a_torn_line() {
        let (root, profile) = profile();
        // A recorded directory is absolute on the platform that wrote it.
        let cwd = root.path().join("work");
        let lines = [
            json!({"type": "permission-mode", "sessionId": ID}),
            json!({"type": "user", "isMeta": true, "sessionId": ID, "cwd": cwd,
                   "message": {"content": "<local-command-caveat>"}}),
            json!({"type": "user", "sessionId": ID, "cwd": cwd,
                   "message": {"content": [{"type": "text", "text": "Fix the parser"}]}}),
            json!({"type": "assistant", "sessionId": ID, "cwd": cwd,
                   "message": {"content": [{"type": "text", "text": "Found the Widget bug"}]}}),
        ];
        let mut body = lines.map(|line| line.to_string() + "\n").concat();
        let torn =
            json!({"type": "user", "sessionId": ID, "cwd": cwd, "message": {"content": "torn"}});
        body.push_str(&torn.to_string()[..40]);
        write(
            &root.path().join(format!("projects/-work/{ID}.jsonl")),
            &body,
        );
        let id = Uuid::parse_str(ID).unwrap();
        let found = profile.find(id).unwrap().unwrap();
        assert_eq!(found.directory(), cwd);
        assert_eq!(found.title(), "Fix the parser");
        let query = Query::new("widget BUG").unwrap();
        assert_eq!(profile.conversations(Some(&query)).unwrap().len(), 1);
        let missing = Query::new("unrelated").unwrap();
        assert_eq!(profile.conversations(Some(&missing)).unwrap(), []);
    }

    #[test]
    fn a_named_conversation_prefers_its_custom_title_and_subagents_are_ignored() {
        let (root, profile) = profile();
        let lines = [
            json!({"type": "user", "sessionId": ID, "cwd": root.path(), "message": {"content": "first"}}),
            json!({"type": "ai-title", "aiTitle": "Generated", "sessionId": ID}),
            json!({"type": "custom-title", "customTitle": "Chosen", "sessionId": ID}),
        ];
        let body = lines.map(|line| line.to_string() + "\n").concat();
        write(&root.path().join(format!("projects/-w/{ID}.jsonl")), &body);
        write(
            &root
                .path()
                .join(format!("projects/-w/{ID}/subagents/agent-x.jsonl")),
            &body,
        );
        let all = profile.conversations(None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title(), "Chosen");
    }

    #[test]
    fn duplicate_transcripts_for_one_id_are_ambiguous() {
        let (root, profile) = profile();
        let body = format!(
            r#"{{"type":"user","sessionId":"{ID}","cwd":"/w","message":{{"content":"x"}}}}"#
        );
        write(&root.path().join(format!("projects/-a/{ID}.jsonl")), &body);
        write(&root.path().join(format!("projects/-b/{ID}.jsonl")), &body);
        assert!(matches!(
            profile.find(Uuid::parse_str(ID).unwrap()),
            Err(ReadError::Ambiguous(_))
        ));
    }

    #[test]
    fn a_live_record_counts_only_for_its_original_process() {
        let (root, profile) = profile();
        let recorded = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        write(
            &root.path().join("sessions/42.json"),
            &format!(
                r#"{{"pid":42,"sessionId":"{ID}","startedAt":{}}}"#,
                recorded.timestamp_millis()
            ),
        );
        let id = Uuid::parse_str(ID).unwrap();
        let original = Table(HashMap::from([(42, recorded - TimeDelta::seconds(30))]));
        assert_eq!(profile.running(id, &original).unwrap(), Some(42));
        let reused = Table(HashMap::from([(42, recorded + TimeDelta::minutes(5))]));
        assert_eq!(profile.running(id, &reused).unwrap(), None);
        assert_eq!(profile.running(id, &Table(HashMap::new())).unwrap(), None);
    }
}
