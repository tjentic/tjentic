/// What saved conversations spent.
pub mod spent;

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use easy_ext::ext;
use serde::{Deserialize, de::IgnoredAny};
use serde_with::{DefaultOnError, VecSkipError, serde_as};
use thiserror::Error;
use uuid::Uuid;

use super::{Conversation, Query};
use crate::{
    domain::{
        client::{Client, Effort, Family},
        lane::Setting,
        session::{
            Handle, Session,
            ports::{ProcessTableError, Processes},
        },
    },
    processes::Ancestor,
};

/// A Claude Code profile directory (`CLAUDE_CONFIG_DIR`, normally `~/.claude`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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
    Liveness(#[from] ProcessTableError),
    /// More than one transcript has this conversation id.
    #[error("more than one saved Claude conversation has id {0}")]
    Ambiguous(Uuid),
}

impl ReadError {
    fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// File times as conversation history reports them.
#[ext(PathExt)]
impl Path {
    /// When the file last changed.
    fn modified_at(&self) -> Result<DateTime<Utc>, ReadError> {
        fs::metadata(self)
            .and_then(|m| m.modified())
            .map(DateTime::<Utc>::from)
            .map_err(|e| ReadError::io(self, e))
    }
}

/// One line of a transcript. Claude writes many kinds; fields a kind lacks are absent, and a
/// field of an unexpected type is read as absent so the rest of the line still counts.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    #[serde_as(as = "DefaultOnError")]
    kind: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    custom_title: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    ai_title: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    session_id: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    cwd: Option<PathBuf>,
    #[serde_as(as = "DefaultOnError")]
    is_sidechain: bool,
    #[serde_as(as = "DefaultOnError")]
    is_meta: bool,
    #[serde_as(as = "DefaultOnError")]
    is_api_error_message: bool,
    #[serde_as(as = "DefaultOnError")]
    permission_mode: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    effort: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    message: Option<Message>,
}

#[serde_as]
#[derive(Deserialize)]
struct Message {
    content: Option<Content>,
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    model: Option<String>,
}

/// A message's content: plain text, or parts of which only text parts are read.
#[serde_as]
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Parts(#[serde_as(as = "VecSkipError<_>")] Vec<Part>),
    Other(IgnoredAny),
}

#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Part {
    #[serde(rename = "type")]
    #[serde_as(as = "DefaultOnError")]
    kind: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    text: Option<String>,
}

impl Content {
    /// The text a person or the model wrote.
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Parts(parts) => parts
                .iter()
                .filter(|part| part.kind.as_deref() == Some("text"))
                .filter_map(|part| part.text.as_deref())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Other(_) => String::new(),
        }
    }
}

/// Claude's announcement in `sessions/<pid>.json` that a process has a conversation open.
#[serde_as]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveProcess {
    pid: u32,
    session_id: String,
    started_at: i64,
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    status: Option<String>,
}

/// The status Claude records while a turn or a subagent runs. A session at rest reads `shell`
/// rather than `idle` while `tj watch` runs beside it, so only this one means work.
const BUSY: &str = "busy";

/// The model of a message Claude wrote itself, such as an error's.
const OWN_MESSAGE: &str = "<synthetic>";

/// The statuses of a session at rest, whose next turn hasn't begun. One that asks the user
/// something, such as for a permission, is in the middle of a turn.
const RESTING: [&str; 2] = ["idle", "shell"];

/// What a running Claude process does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Activity {
    /// The conversation it has open now, which `/clear` changes.
    pub conversation: Uuid,
    /// Whether it runs a turn or a subagent.
    pub working: bool,
    /// Whether it is between two turns.
    pub resting: bool,
}

/// What a conversation last ran with, as far as its transcript says.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Last {
    /// The model and effort of its latest reply. One picked since, with nothing sent, isn't
    /// recorded.
    pub setting: Option<Setting>,
    /// Its permission mode, as `--permission-mode` takes it. One the user switched to at rest is
    /// recorded with their next message, or as Claude closes.
    pub permission_mode: Option<String>,
}

impl LiveProcess {
    /// Whether the process still runs. One that started after the record was written reuses the
    /// PID of one that has exited.
    fn runs(&self, processes: &impl Processes) -> Result<bool, ProcessTableError> {
        let Some(recorded) = DateTime::from_timestamp_millis(self.started_at) else {
            return Ok(false);
        };
        Ok(processes
            .started_at(self.pid)?
            .is_some_and(|started| started <= recorded + TimeDelta::seconds(2)))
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
    /// Whether its latest message is the error that ended a turn.
    failed: bool,
    last: Last,
}

impl Transcript {
    fn read(path: &Path, id: Uuid, query: Option<&Query>) -> Result<Self, ReadError> {
        let file = File::open(path).map_err(|e| ReadError::io(path, e))?;
        let mut transcript = Self::default();
        let id = id.to_string();
        for line in BufReader::new(file).split(b'\n') {
            let line = line.map_err(|e| ReadError::io(path, e))?;
            // A transcript being written can end with a torn line; it is simply incomplete.
            let Ok(entry) = serde_json::from_slice::<Entry>(&line) else {
                continue;
            };
            transcript.observe(entry, &id, query);
        }
        Ok(transcript)
    }

    fn observe(&mut self, entry: Entry, id: &str, query: Option<&Query>) {
        match entry.kind.as_deref() {
            Some("custom-title") => {
                self.custom_title = entry.custom_title;
                return;
            }
            Some("ai-title") => {
                self.ai_title = entry.ai_title;
                return;
            }
            _ => {}
        }
        if entry.session_id.as_deref() != Some(id) {
            return;
        }
        if self.cwd.is_none()
            && let Some(cwd) = entry.cwd
            && cwd.is_absolute()
        {
            self.cwd = Some(cwd);
        }
        if !entry.is_sidechain && entry.permission_mode.is_some() {
            self.last.permission_mode = entry.permission_mode;
        }
        let role = entry.kind.as_deref();
        if entry.is_sidechain || entry.is_meta || !matches!(role, Some("user" | "assistant")) {
            return;
        }
        self.failed = entry.is_api_error_message;
        let Some(message) = entry.message else {
            return;
        };
        if let Some(model) = message.model.filter(|model| model != OWN_MESSAGE) {
            let effort = entry.effort.and_then(|effort| Effort::new(effort).ok());
            self.last.setting = Family::of_model(&model, Client::Claude)
                .zip(effort)
                .map(|(family, effort)| Setting::new(family, effort));
        }
        let Some(content) = message.content else {
            return;
        };
        let said = content.text();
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
            Err(error) => return Err(ReadError::io(&projects, error)),
        };
        let mut found = Vec::new();
        for folder in folders {
            let folder = folder.map_err(|e| ReadError::io(&projects, e))?.path();
            if !folder.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&folder).map_err(|e| ReadError::io(&folder, e))? {
                let path = entry.map_err(|e| ReadError::io(&folder, e))?.path();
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
        let name = transcript.custom_title.clone();
        let title = transcript.title();
        if query.is_some_and(|q| !matched && !q.matches(&title)) {
            return Ok(None);
        }
        Ok(Some(Conversation::new(
            Handle::new(Client::Claude, id),
            cwd,
            title,
            name,
            path.modified_at()?,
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

    /// Claude's record of each interactive process, in `sessions/<pid>.json`.
    fn recorded(&self) -> Result<Vec<LiveProcess>, ReadError> {
        let records = self.root.join("sessions");
        let entries = match fs::read_dir(&records) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(ReadError::io(&records, error)),
        };
        let mut recorded = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| ReadError::io(&records, e))?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            // Claude removes its record when it exits; a vanished record is not live.
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            recorded.extend(serde_json::from_slice::<LiveProcess>(&bytes));
        }
        Ok(recorded)
    }

    /// What the Claude process `pid`, started at or after `since`, does now. `None` when its
    /// record doesn't say: Claude hasn't written it yet, is writing it now, or it is an earlier
    /// process's of the same ID.
    pub fn activity(&self, pid: u32, since: DateTime<Utc>) -> Option<Activity> {
        let path = self.root.join("sessions").join(format!("{pid}.json"));
        let record: LiveProcess = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let current = record.started_at >= since.timestamp_millis();
        let status = record.status.filter(|_| current)?;
        Some(Activity {
            conversation: Uuid::parse_str(&record.session_id).ok()?,
            working: status == BUSY,
            resting: RESTING.contains(&&*status),
        })
    }

    /// The conversation that the first of the processes `pids` that runs Claude has open now.
    pub fn conversation_of(&self, pids: &[u32], processes: &impl Processes) -> Option<Uuid> {
        pids.iter().find_map(|pid| {
            let path = self.root.join("sessions").join(format!("{pid}.json"));
            let record: LiveProcess = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
            record.runs(processes).ok()?.then_some(())?;
            Uuid::parse_str(&record.session_id).ok()
        })
    }

    /// Whether an API error ended the last turn of the conversation `id`, and nothing was said
    /// since.
    pub fn turn_failed(&self, id: Uuid) -> Result<bool, ReadError> {
        for (found, path) in self.transcripts()? {
            if found == id {
                return Ok(Transcript::read(&path, id, None)?.failed);
            }
        }
        Ok(false)
    }

    /// Whether a message of the conversation `id` contains `query`, in any transcript it has.
    pub fn says(&self, id: Uuid, query: &Query) -> Result<bool, ReadError> {
        for (found, path) in self.transcripts()? {
            if found == id && Transcript::read(&path, id, Some(query))?.matched {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What the conversation `id` last ran with, or `None` while nothing of it is saved.
    pub fn last(&self, id: Uuid) -> Result<Option<Last>, ReadError> {
        for (found, path) in self.transcripts()? {
            if found == id {
                return Ok(Some(Transcript::read(&path, id, None)?.last));
            }
        }
        Ok(None)
    }

    /// The conversations running Claude processes have open, each with whether its process could
    /// be read: one that couldn't may have ended.
    pub fn open(&self, processes: &impl Processes) -> Result<HashMap<Uuid, bool>, ReadError> {
        let mut open = HashMap::new();
        for live in self.recorded()? {
            let Ok(id) = Uuid::parse_str(&live.session_id) else {
                continue;
            };
            match live.runs(processes) {
                Ok(true) => {
                    open.insert(id, true);
                }
                Ok(false) => {}
                Err(_) => {
                    open.entry(id).or_insert(false);
                }
            }
        }
        Ok(open)
    }

    /// Whether `/clear` closed `first` to open `now` in the Claude screen this process runs in,
    /// which the `tj` recorded for `first` opened. An agent that a conversation's own shell
    /// started is neither, though it runs in that screen too.
    pub fn cleared(&self, first: &Session, now: Handle, processes: &impl Processes) -> bool {
        let id = first.id();
        let screen = first
            .wrapper()
            .filter(|wrapper| matches!(wrapper.is_running(processes), Ok(true)));
        let (Client::Claude, Client::Claude, Some(screen)) = (id.client(), now.client(), screen)
        else {
            return false;
        };
        // TJ starts Claude directly. A nested Claude may be the only process recorded in
        // the caller's profile, so require the wrapper's own child to show the new conversation.
        let ancestors = Ancestor::all();
        let Some(pair) = ancestors
            .windows(2)
            .find(|pair| pair[1].pid == screen.pid())
        else {
            return false;
        };
        let Ok(records) = self.recorded() else {
            return false;
        };
        let mut continued = false;
        for live in records {
            let Ok(conversation) = Uuid::parse_str(&live.session_id) else {
                continue;
            };
            if conversation == id.native_id() && !matches!(live.runs(processes), Ok(false)) {
                return false;
            }
            if live.pid == pair[0].pid && conversation == now.native_id() {
                continued = matches!(live.runs(processes), Ok(true));
            }
        }
        continued
    }

    /// The PID of a running Claude process that has this conversation open, if any.
    pub fn running(&self, id: Uuid, processes: &impl Processes) -> Result<Option<u32>, ReadError> {
        let id = id.to_string();
        for live in self.recorded()? {
            if live.session_id == id && live.runs(processes)? {
                return Ok(Some(live.pid));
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
        fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(self.0.get(&pid).copied())
        }
    }

    /// A process table that can't read any process.
    struct Unreadable;

    impl Processes for Unreadable {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Err(ProcessTableError("access is denied".into()))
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
        let query = Query::parse("widget BUG").unwrap();
        assert_eq!(profile.conversations(Some(&query)).unwrap().len(), 1);
        let missing = Query::parse("unrelated").unwrap();
        assert_eq!(profile.conversations(Some(&missing)).unwrap(), []);
    }

    #[test]
    fn a_field_of_an_unexpected_type_hides_only_that_field() {
        let (root, profile) = profile();
        let cwd = root.path().join("work");
        let lines = [
            json!({"type": "custom-title", "customTitle": 7, "sessionId": ID}),
            json!({"type": "user", "sessionId": ID, "cwd": 5, "isMeta": "no",
                   "message": {"content": [3, {"type": "text", "text": 9},
                                           {"type": "text", "text": "Fix the parser"}]}}),
            json!({"type": "user", "sessionId": ID, "cwd": cwd, "isSidechain": null,
                   "message": "not an object"}),
        ];
        let body = lines.map(|line| line.to_string() + "\n").concat();
        write(&root.path().join(format!("projects/-w/{ID}.jsonl")), &body);
        let found = profile.find(Uuid::parse_str(ID).unwrap()).unwrap().unwrap();
        assert_eq!(found.directory(), cwd);
        assert_eq!(found.title(), "Fix the parser");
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
    fn a_message_counts_as_said_whichever_transcript_of_its_conversation_has_it() {
        let (root, profile) = profile();
        for (folder, text) in [("-a", "one"), ("-b", "two")] {
            let body = format!(
                r#"{{"type":"user","sessionId":"{ID}","cwd":"/w","message":{{"content":"{text}"}}}}"#
            );
            write(
                &root.path().join(format!("projects/{folder}/{ID}.jsonl")),
                &body,
            );
        }
        let id = Uuid::parse_str(ID).unwrap();
        for (text, is_said) in [("one", true), ("two", true), ("three", false)] {
            let said = profile.says(id, &Query::parse(text).unwrap()).unwrap();
            assert_eq!(said, is_said, "{text}");
        }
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

        assert_eq!(
            profile.open(&original).unwrap(),
            HashMap::from([(id, true)])
        );
        assert!(profile.open(&reused).unwrap().is_empty());
        // One whose process can't be read may have ended.
        assert_eq!(
            profile.open(&Unreadable).unwrap(),
            HashMap::from([(id, false)])
        );
    }

    #[test]
    fn a_turn_or_subagent_of_this_process_is_work_and_only_its_end_is_rest() {
        let (root, profile) = profile();
        let since = DateTime::from_timestamp_millis(1_000_000).unwrap();
        let record = |started: i64, status: serde_json::Value| {
            json!({"pid": 42, "sessionId": ID, "startedAt": started, "status": status}).to_string()
        };
        for (record, does) in [
            (record(1_000_000, json!("busy")), Some((true, false))),
            (record(1_000_000, json!("idle")), Some((false, true))),
            (record(1_000_000, json!("shell")), Some((false, true))),
            // It asks for a permission, so its turn hasn't ended.
            (record(1_000_000, json!("waiting")), Some((false, false))),
            (record(999_999, json!("busy")), None),
            (record(1_000_000, json!(null)), None),
            (record(1_000_000, json!("busy"))[..30].to_owned(), None),
        ] {
            write(&root.path().join("sessions/42.json"), &record);
            let activity = profile.activity(42, since);
            assert_eq!(activity.map(|a| (a.working, a.resting)), does, "{record}");
        }
        assert_eq!(profile.activity(43, since), None);
    }

    #[test]
    fn a_turn_failed_only_while_its_error_is_the_last_message() {
        let (root, profile) = profile();
        let id = Uuid::parse_str(ID).unwrap();
        let line = |kind: &str, failed: bool| {
            json!({"type": kind, "sessionId": ID, "isApiErrorMessage": failed,
                "message": {"content": [{"type": "text", "text": "text"}]}})
            .to_string()
        };
        let failed = format!("{}\n{}\n", line("user", false), line("assistant", true));
        let transcript = root.path().join(format!("projects/a/{ID}.jsonl"));
        assert!(!profile.turn_failed(id).unwrap());

        // Claude goes on writing lines that aren't messages.
        let system = json!({"type": "system", "sessionId": ID});
        write(&transcript, &format!("{failed}{system}\n"));
        assert!(profile.turn_failed(id).unwrap());

        write(&transcript, &format!("{failed}{}\n", line("user", false)));
        assert!(!profile.turn_failed(id).unwrap());
    }

    #[test]
    fn a_conversation_last_ran_with_its_latest_reply_s_model_and_its_latest_mode() {
        let (root, profile) = profile();
        let id = Uuid::parse_str(ID).unwrap();
        assert_eq!(profile.last(id).unwrap(), None);
        let reply = |model: &str, effort: &str, sidechain: bool| {
            json!({"type": "assistant", "sessionId": ID, "isSidechain": sidechain,
                "effort": effort, "message": {"model": model, "content": []}})
        };
        let said = |mode: &str| {
            json!({"type": "user", "sessionId": ID, "permissionMode": mode,
                "message": {"content": "go"}})
        };
        let lines = [
            said("acceptEdits"),
            reply("claude-sonnet-5-6", "low", false),
            said("plan"),
            reply("claude-opus-5-6", "xhigh", false),
            // A subagent's, and the message Claude writes when a request fails.
            reply("claude-haiku-5-5", "low", true),
            reply("<synthetic>", "low", false),
            // As Claude closes.
            json!({"type": "permission-mode", "sessionId": ID, "permissionMode": "default"}),
        ];
        let text = lines.map(|line| line.to_string() + "\n").concat();
        write(&root.path().join(format!("projects/a/{ID}.jsonl")), &text);

        let last = profile.last(id).unwrap().unwrap();

        assert_eq!(last.setting.unwrap().to_string(), "Opus, xhigh");
        assert_eq!(last.permission_mode.as_deref(), Some("default"));
        // What it switched to since isn't what it ran with before.
        for (model, effort) in [("claude-opus-5-6", json!(null)), ("another", json!("high"))] {
            let mut later = reply(model, "", false);
            later["effort"] = effort;
            let path = format!("projects/a/{ID}.jsonl");
            write(&root.path().join(path), &format!("{text}{later}\n"));

            assert_eq!(profile.last(id).unwrap().unwrap().setting, None, "{model}");
        }
    }
}
