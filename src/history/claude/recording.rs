//! A conversation read as Claude records it: what its main conversation did, entry by entry.

use std::{
    fs::File,
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_with::{DefaultOnError, VecSkipError, serde_as};

use super::ReadError;
use crate::domain::drift::{Action, Step};

/// What one of the main conversation's replies did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// When Claude recorded it, as it wrote the time.
    pub at: String,
    /// What it holds and the tools it calls, in order.
    pub steps: Vec<Step>,
}

/// A transcript open for reading, which Claude may still be writing.
#[derive(Debug)]
pub struct Recording {
    path: PathBuf,
    file: BufReader<File>,
    /// The start of a line Claude has not finished writing.
    line: Vec<u8>,
}

impl Recording {
    /// The transcript at `path`, from its start.
    pub fn open(path: &Path) -> Result<Self, ReadError> {
        let file = File::open(path).map_err(|error| ReadError::io(path, error))?;
        Ok(Self {
            path: path.to_path_buf(),
            file: BufReader::new(file),
            line: Vec::new(),
        })
    }

    /// The main conversation's next reply, or `None` when no other is recorded yet: a later call
    /// finds those Claude adds. A line that isn't such a reply is passed over.
    pub fn next_reply(&mut self) -> Result<Option<Reply>, ReadError> {
        loop {
            self.file
                .read_until(b'\n', &mut self.line)
                .map_err(|error| ReadError::io(&self.path, error))?;
            if self.line.last() != Some(&b'\n') {
                return Ok(None);
            }
            let entry = serde_json::from_slice::<Entry>(&self.line);
            self.line.clear();
            if let Some(reply) = entry.ok().and_then(Entry::reply) {
                return Ok(Some(reply));
            }
        }
    }
}

/// A line of a transcript. A field of an unexpected type is read as absent.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    #[serde_as(as = "DefaultOnError")]
    kind: String,
    #[serde_as(as = "DefaultOnError")]
    is_sidechain: bool,
    #[serde_as(as = "DefaultOnError")]
    timestamp: String,
    #[serde_as(as = "DefaultOnError")]
    cwd: Option<PathBuf>,
    #[serde_as(as = "DefaultOnError")]
    git_branch: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    message: Message,
}

#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Message {
    #[serde_as(as = "DefaultOnError")]
    usage: Usage,
    #[serde_as(as = "DefaultOnError<VecSkipError<_>>")]
    content: Vec<Part>,
}

/// The tokens a reply's request sent to the model.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default)]
#[expect(
    clippy::struct_field_names,
    reason = "these are the names Claude records"
)]
struct Usage {
    #[serde_as(as = "DefaultOnError")]
    input_tokens: u64,
    #[serde_as(as = "DefaultOnError")]
    cache_read_input_tokens: u64,
    #[serde_as(as = "DefaultOnError")]
    cache_creation_input_tokens: u64,
}

/// A part of a reply, of which only tool calls are read.
#[serde_as]
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Part {
    ToolUse {
        name: String,
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        input: Input,
    },
    #[serde(other)]
    Other,
}

/// The tool arguments that say where a call works.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Input {
    #[serde_as(as = "DefaultOnError")]
    command: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    file_path: Option<PathBuf>,
    #[serde_as(as = "DefaultOnError")]
    notebook_path: Option<PathBuf>,
    #[serde_as(as = "DefaultOnError")]
    path: Option<PathBuf>,
}

impl Entry {
    /// What the main conversation did, or `None` when this isn't one of its replies.
    fn reply(self) -> Option<Reply> {
        if self.kind != "assistant" || self.is_sidechain {
            return None;
        }
        let folder = self.cwd?;
        // Claude writes `HEAD` for a detached one.
        let branch = self
            .git_branch
            .filter(|branch| !branch.is_empty() && branch != "HEAD");
        let usage = self.message.usage;
        let held = usage
            .input_tokens
            .saturating_add(usage.cache_read_input_tokens)
            .saturating_add(usage.cache_creation_input_tokens);
        let calls = self
            .message
            .content
            .into_iter()
            .filter_map(|part| match part {
                Part::ToolUse { name, input } => Some(input.action(&name)),
                Part::Other => None,
            });
        Some(Reply {
            at: self.timestamp,
            steps: std::iter::once(Action::Holds(held))
                .chain(calls)
                .map(|action| Step {
                    folder: folder.clone(),
                    branch: branch.clone(),
                    action,
                })
                .collect(),
        })
    }
}

impl Input {
    /// What Claude's tool `name` does with these arguments.
    fn action(self, name: &str) -> Action {
        let path = self.file_path.or(self.notebook_path).or(self.path);
        match (name, self.command, path) {
            ("Agent" | "Task", ..) => Action::Delegates,
            ("Bash", Some(command), _) => Action::Runs(command),
            ("Read" | "Grep" | "Glob", _, Some(path)) => Action::Reads(path),
            ("Edit" | "Write" | "NotebookEdit", _, Some(path)) => Action::Edits(path),
            _ => Action::Calls,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write as _};

    use serde_json::{Value, json};

    use super::*;

    /// A reply that runs `command`.
    fn runs(command: &str) -> Value {
        json!({"type": "assistant", "timestamp": "2026-12-24T09:00:00.000Z", "cwd": "/work/own",
               "gitBranch": "main", "message": {
                   "usage": {"input_tokens": 1, "cache_read_input_tokens": 20,
                             "cache_creation_input_tokens": 300},
                   "content": [{"type": "text", "text": "Now."},
                               {"type": "tool_use", "name": "Bash", "input": {"command": command}}]}})
    }

    /// The commands of the replies recorded since the last call.
    fn commands(recording: &mut Recording) -> Vec<String> {
        let mut commands = Vec::new();
        while let Some(reply) = recording.next_reply().unwrap() {
            for step in reply.steps {
                if let Action::Runs(command) = step.action {
                    commands.push(command);
                }
            }
        }
        commands
    }

    #[test]
    fn a_reply_holds_its_tokens_and_then_its_calls() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jsonl");
        let mut entry = runs("git status");
        entry["message"]["content"] = json!([
            {"type": "tool_use", "name": "Bash", "input": {"command": "git status"}},
            {"type": "tool_use", "name": "Read", "input": {"file_path": "/a"}},
            {"type": "tool_use", "name": "Grep", "input": {"path": "/b", "pattern": "x"}},
            {"type": "tool_use", "name": "NotebookEdit", "input": {"notebook_path": "/c"}},
            {"type": "tool_use", "name": "Glob", "input": {"pattern": "*.rs"}},
            {"type": "tool_use", "name": "Agent", "input": {}},
        ]);
        let mut detached = runs("true");
        detached["gitBranch"] = json!("HEAD");
        fs::write(&path, format!("{entry}\n{detached}\n")).unwrap();
        let mut recording = Recording::open(&path).unwrap();

        let reply = recording.next_reply().unwrap().unwrap();

        assert_eq!(reply.at, "2026-12-24T09:00:00.000Z");
        assert_eq!(reply.steps[0].folder, Path::new("/work/own"));
        assert_eq!(reply.steps[0].branch.as_deref(), Some("main"));
        let actions: Vec<Action> = reply.steps.into_iter().map(|step| step.action).collect();
        assert_eq!(
            actions,
            [
                Action::Holds(321),
                Action::Runs("git status".to_owned()),
                Action::Reads("/a".into()),
                Action::Reads("/b".into()),
                Action::Edits("/c".into()),
                Action::Calls,
                Action::Delegates,
            ]
        );
        let detached = recording.next_reply().unwrap().unwrap();
        assert_eq!(detached.steps[0].branch, None);
    }

    #[test]
    fn only_the_main_conversations_replies_are_read_past_any_other_line() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jsonl");
        let mut subagent = runs("a subagent's");
        subagent["isSidechain"] = json!(true);
        let mut typed = runs("the developer's");
        typed["type"] = json!("user");
        typed["message"] = json!({"content": "Go."});
        let mut odd = runs("an odd entry's");
        odd["message"]["usage"] = json!("many");
        odd["message"]["content"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!(7));
        let lines = [
            subagent.to_string(),
            typed.to_string(),
            "{\"type\": \"assistant\", ".to_owned(),
            "\u{0}".to_owned(),
            "[]".to_owned(),
            String::new(),
            odd.to_string(),
            runs("the last").to_string(),
        ];
        fs::write(&path, lines.join("\n") + "\n").unwrap();

        let mut recording = Recording::open(&path).unwrap();

        assert_eq!(commands(&mut recording), ["an odd entry's", "the last"]);
    }

    #[test]
    fn a_half_written_line_is_read_once_it_is_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jsonl");
        let second = runs("second").to_string();
        let (start, rest) = second.split_at(60);
        fs::write(&path, format!("{}\n{start}", runs("first"))).unwrap();
        let mut recording = Recording::open(&path).unwrap();
        assert_eq!(commands(&mut recording), ["first"]);
        assert_eq!(commands(&mut recording), [""; 0]);

        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{rest}\n{}", runs("third")).unwrap();

        assert_eq!(commands(&mut recording), ["second", "third"]);
    }
}
