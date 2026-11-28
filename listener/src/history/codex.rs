use std::{
    collections::HashSet,
    ffi::OsString,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use chrono::DateTime;
use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

use super::{Conversation, Query};
use crate::domain::{owner::Host, session::Handle};

const TIMEOUT: Duration = Duration::from_mins(1);
const PAGE: u64 = 50;

/// The Codex app server did not answer as its protocol requires.
#[derive(Debug, Error)]
pub enum ServerError {
    /// The command is empty.
    #[error("no Codex command")]
    Command,
    /// The process could not start.
    #[error("cannot start the Codex app server")]
    Start(#[source] io::Error),
    /// A request could not be written.
    #[error("cannot send {method} to Codex")]
    Send {
        /// The JSON-RPC method.
        method: String,
        /// The failure.
        #[source]
        source: io::Error,
    },
    /// No reply arrived in time.
    #[error("Codex timed out during {0}")]
    Timeout(String),
    /// The server exited first.
    #[error("Codex exited before answering {0}")]
    Exited(String),
    /// The server asked the client for a decision.
    #[error("Codex needs developer input for {0}")]
    Input(String),
    /// The server rejected the request.
    #[error("Codex {method}: {message}")]
    Rejected {
        /// The JSON-RPC method.
        method: String,
        /// Codex's message.
        message: String,
    },
    /// The reply is not what the protocol describes.
    #[error("Codex returned an invalid {0}")]
    Invalid(&'static str),
}

/// A running `codex app-server`, closed when dropped.
pub struct AppServer {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<io::Result<String>>,
    next: u64,
}

impl AppServer {
    /// Start the app server from the Codex command and complete the initialize handshake.
    pub fn start(command: &[OsString], version: &str) -> Result<Self, ServerError> {
        let (program, args) = command.split_first().ok_or(ServerError::Command)?;
        let mut child = Command::new(program)
            .args(args)
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(ServerError::Start)?;
        let stdout = child.stdout.take().ok_or(ServerError::Invalid("pipe"))?;
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next: 0,
        };
        server.request(
            "initialize",
            &json!({
                "clientInfo": {"name": "tjentic", "title": "TJentic", "version": version},
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        server.send("initialized", &json!({"method": "initialized"}))?;
        Ok(server)
    }

    fn send(&mut self, method: &str, message: &Value) -> Result<(), ServerError> {
        let stdin = self.stdin.as_mut().ok_or(ServerError::Invalid("pipe"))?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|source| ServerError::Send {
                method: method.to_owned(),
                source,
            })
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<Value, ServerError> {
        self.next += 1;
        let id = self.next;
        self.send(
            method,
            &json!({"id": id, "method": method, "params": params}),
        )?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(remaining) {
                Ok(Ok(line)) => line,
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(ServerError::Exited(method.to_owned()));
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(ServerError::Timeout(method.to_owned()));
                }
            };
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                return Err(ServerError::Invalid("protocol message"));
            };
            let request = reply.get("method").and_then(Value::as_str);
            if let (Some(request), Some(_)) = (request, reply.get("id")) {
                return Err(ServerError::Input(request.to_owned()));
            }
            if request.is_some() || reply.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                return Err(ServerError::Rejected {
                    method: method.to_owned(),
                    message: error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("failed")
                        .to_owned(),
                });
            }
            return match reply.get("result") {
                Some(result @ Value::Object(_)) => Ok(result.clone()),
                _ => Err(ServerError::Invalid("result")),
            };
        }
    }

    /// Saved threads for the current account, newest first, kept while `keep` accepts them.
    pub fn conversations(
        &mut self,
        query: Option<&Query>,
        limit: usize,
        mut keep: impl FnMut(&Conversation) -> bool,
    ) -> Result<Vec<Conversation>, ServerError> {
        let method = if query.is_some() {
            "thread/search"
        } else {
            "thread/list"
        };
        let mut params = json!({
            "currentAccountOnly": true,
            "limit": PAGE,
            "sortKey": "updated_at",
            "sortDirection": "desc",
        });
        match query {
            Some(query) => params["searchTerm"] = json!(query.as_str()),
            None => params["modelProviders"] = json!([]),
        }
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut cursors = HashSet::new();
        loop {
            let page = self.request(method, &params)?;
            let rows = page
                .get("data")
                .and_then(Value::as_array)
                .ok_or(ServerError::Invalid("history page"))?;
            for row in rows {
                let thread = if query.is_some() {
                    row.get("thread")
                        .ok_or(ServerError::Invalid("search hit"))?
                } else {
                    row
                };
                let conversation = conversation(thread)?;
                if seen.insert(conversation.handle().id()) && keep(&conversation) {
                    found.push(conversation);
                    if found.len() == limit {
                        return Ok(found);
                    }
                }
            }
            match page.get("nextCursor") {
                None | Some(Value::Null) => return Ok(found),
                Some(Value::String(cursor))
                    if !cursor.is_empty() && cursors.insert(cursor.clone()) =>
                {
                    params["cursor"] = json!(cursor);
                }
                Some(_) => return Err(ServerError::Invalid("repeated history cursor")),
            }
        }
    }

    /// The saved thread with this exact id, if Codex has it.
    pub fn find(&mut self, id: Uuid) -> Result<Option<Conversation>, ServerError> {
        let page = self.request(
            "thread/list",
            &json!({
                "currentAccountOnly": true,
                "modelProviders": [],
                "includedThreadIds": [id.to_string()],
                // Handoffs and workflows create threads through the app server or exec.
                "sourceKinds": ["cli", "vscode", "exec", "appServer"],
                "limit": 1,
            }),
        )?;
        let rows = page
            .get("data")
            .and_then(Value::as_array)
            .ok_or(ServerError::Invalid("history page"))?;
        match rows.as_slice() {
            [] => Ok(None),
            [thread] => {
                let found = conversation(thread)?;
                if found.handle().id() == id {
                    Ok(Some(found))
                } else {
                    Err(ServerError::Invalid("thread for the requested id"))
                }
            }
            _ => Err(ServerError::Invalid("unique thread")),
        }
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // Best effort: the server is only a reader of saved history.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn conversation(thread: &Value) -> Result<Conversation, ServerError> {
    let id = thread
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or(ServerError::Invalid("thread id"))?;
    let cwd = thread
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.contains('\0'))
        .map(PathBuf::from)
        .filter(|cwd| cwd.is_absolute())
        .ok_or(ServerError::Invalid("thread working directory"))?;
    let updated = thread
        .get("updatedAt")
        .and_then(Value::as_i64)
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .ok_or(ServerError::Invalid("thread timestamp"))?;
    let title = ["name", "preview"]
        .iter()
        .find_map(|key| {
            thread
                .get(*key)
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_default()
        .to_owned();
    Ok(Conversation::new(
        Handle::new(Host::Codex, id),
        cwd,
        title,
        updated,
    ))
}
