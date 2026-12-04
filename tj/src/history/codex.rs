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
use serde::{Deserialize, de::DeserializeOwned, de::IgnoredAny};
use serde_json::{Value, json};
use serde_with::{DefaultOnError, serde_as};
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

impl ServerError {
    /// Whether the server could not be reached or did not answer in time, so that asking it
    /// again would only wait again, rather than answer to one request.
    pub fn is_unresponsive(&self) -> bool {
        matches!(
            self,
            Self::Start(_) | Self::Send { .. } | Self::Timeout(_) | Self::Exited(_)
        )
    }
}

/// A member of a reply object whose presence counts whatever its value.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Member<T> {
    /// Not in the object.
    #[default]
    #[serde(skip_deserializing)]
    Absent,
    /// The expected value.
    Value(T),
    /// Any other value, including `null`.
    Other(IgnoredAny),
}

impl<T> Member<T> {
    fn is_present(&self) -> bool {
        !matches!(self, Self::Absent)
    }
}

/// One JSON-RPC message from the app server: a reply, a notification or a request. Any `id`
/// marks a request or reply and any `error` a failure; replies to this client carry the number
/// it sent.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default)]
struct Message {
    id: Member<u64>,
    #[serde_as(as = "DefaultOnError")]
    method: Option<String>,
    error: Member<Failure>,
    /// Passed through unread to the caller's typed reply.
    result: Option<Value>,
}

/// A JSON-RPC error that describes itself.
#[derive(Deserialize)]
struct Failure {
    message: String,
}

/// One page of `thread/list` or `thread/search` results.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    data: Vec<Member<T>>,
    #[serde(default)]
    next_cursor: Cursor,
}

/// Where the next page of results starts.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Cursor {
    /// No further page: `null` or absent.
    #[default]
    End,
    Next(String),
    /// A value that cannot continue the listing.
    Other(IgnoredAny),
}

/// A `thread/search` result.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Hit {
    thread: Member<Thread>,
}

impl Member<Hit> {
    /// The thread this search result found.
    fn thread(self) -> Result<Member<Thread>, ServerError> {
        match self {
            Self::Value(Hit {
                thread: thread @ (Member::Value(_) | Member::Other(_)),
            }) => Ok(thread),
            _ => Err(ServerError::Invalid("search hit")),
        }
    }
}

/// A saved Codex thread as the app server lists it. A field of an unexpected type is read as
/// absent, so one odd field does not hide the thread.
#[serde_as]
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Thread {
    #[serde_as(as = "DefaultOnError")]
    id: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    cwd: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    updated_at: Option<i64>,
    #[serde_as(as = "DefaultOnError")]
    name: Option<String>,
    #[serde_as(as = "DefaultOnError")]
    preview: Option<String>,
    /// The thread's rollout file.
    #[serde_as(as = "DefaultOnError")]
    path: Option<PathBuf>,
}

impl TryFrom<Member<Thread>> for Conversation {
    type Error = ServerError;

    fn try_from(thread: Member<Thread>) -> Result<Self, Self::Error> {
        let Member::Value(thread) = thread else {
            return Err(ServerError::Invalid("thread id"));
        };
        let id = thread
            .id
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok())
            .ok_or(ServerError::Invalid("thread id"))?;
        let cwd = thread
            .cwd
            .filter(|cwd| !cwd.contains('\0'))
            .map(PathBuf::from)
            .filter(|cwd| cwd.is_absolute())
            .ok_or(ServerError::Invalid("thread working directory"))?;
        let updated = thread
            .updated_at
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .ok_or(ServerError::Invalid("thread timestamp"))?;
        let title = [thread.name, thread.preview]
            .into_iter()
            .flatten()
            .find(|title| !title.is_empty())
            .unwrap_or_default();
        Ok(Conversation::new(
            Handle::new(Host::Codex, id),
            cwd,
            title,
            updated,
        ))
    }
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
        let mut server = Command::new(program);
        server
            .args(args)
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // In a group of its own, so the terminal's Ctrl-C reaches TJ alone.
        let mut child = crate::child::apart(&mut server)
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
        server.request::<IgnoredAny>(
            "initialize",
            &json!({
                "clientInfo": {"name": "tjentic", "title": "TJentic", "version": version},
                "capabilities": {"experimentalApi": true},
            }),
            "initialize result",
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

    /// Send a request and read its result as `T`; `reply` names the result in errors.
    fn request<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: &Value,
        reply: &'static str,
    ) -> Result<T, ServerError> {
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
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                return Err(ServerError::Invalid("protocol message"));
            };
            // JSON that is not an object has no id, so it answers nothing.
            if !message.is_object() {
                continue;
            }
            let message = Message::deserialize(message)
                .map_err(|_| ServerError::Invalid("protocol message"))?;
            if let (Some(request), true) = (&message.method, message.id.is_present()) {
                return Err(ServerError::Input(request.clone()));
            }
            let ours = matches!(message.id, Member::Value(reply) if reply == id);
            if message.method.is_some() || !ours {
                continue;
            }
            let rejected = |message: String| ServerError::Rejected {
                method: method.to_owned(),
                message,
            };
            match message.error {
                Member::Absent => {}
                Member::Value(Failure { message }) => return Err(rejected(message)),
                Member::Other(_) => return Err(rejected("failed".to_owned())),
            }
            return match message.result {
                Some(result @ Value::Object(_)) => {
                    serde_json::from_value(result).map_err(|_| ServerError::Invalid(reply))
                }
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
            let (threads, next): (Vec<Result<Member<Thread>, ServerError>>, Cursor) =
                if query.is_some() {
                    let page: Page<Hit> = self.request(method, &params, "history page")?;
                    (
                        page.data.into_iter().map(Member::thread).collect(),
                        page.next_cursor,
                    )
                } else {
                    let page: Page<Thread> = self.request(method, &params, "history page")?;
                    (page.data.into_iter().map(Ok).collect(), page.next_cursor)
                };
            for thread in threads {
                let conversation = Conversation::try_from(thread?)?;
                if seen.insert(conversation.handle().native_id()) && keep(&conversation) {
                    found.push(conversation);
                    if found.len() == limit {
                        return Ok(found);
                    }
                }
            }
            match next {
                Cursor::End => return Ok(found),
                Cursor::Next(cursor) if !cursor.is_empty() && cursors.insert(cursor.clone()) => {
                    params["cursor"] = json!(cursor);
                }
                Cursor::Next(_) | Cursor::Other(_) => {
                    return Err(ServerError::Invalid("repeated history cursor"));
                }
            }
        }
    }

    /// The listing's thread with this exact id, if Codex has it.
    fn listed(&mut self, id: Uuid) -> Result<Option<Member<Thread>>, ServerError> {
        let page: Page<Thread> = self.request(
            "thread/list",
            &json!({
                "currentAccountOnly": true,
                "modelProviders": [],
                "includedThreadIds": [id.to_string()],
                // Handoffs and workflows create threads through the app server or exec.
                "sourceKinds": ["cli", "vscode", "exec", "appServer"],
                "limit": 1,
            }),
            "history page",
        )?;
        let mut threads = page.data.into_iter();
        match (threads.next(), threads.next()) {
            (None, _) => Ok(None),
            (Some(thread), None) => Ok(Some(thread)),
            (Some(_), Some(_)) => Err(ServerError::Invalid("unique thread")),
        }
    }

    /// The saved thread with this exact id, if Codex has it.
    pub fn find(&mut self, id: Uuid) -> Result<Option<Conversation>, ServerError> {
        let Some(thread) = self.listed(id)? else {
            return Ok(None);
        };
        let found = Conversation::try_from(thread)?;
        if found.handle().native_id() == id {
            Ok(Some(found))
        } else {
            Err(ServerError::Invalid("thread for the requested id"))
        }
    }

    /// Whether Codex lists the thread with this exact id and its rollout file is there.
    pub fn has_rollout(&mut self, id: Uuid) -> Result<bool, ServerError> {
        Ok(match self.listed(id)? {
            Some(Member::Value(Thread {
                id: Some(found),
                path: Some(path),
                ..
            })) => found == id.to_string() && path.is_absolute() && path.is_file(),
            _ => false,
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "019a0000-0000-7000-8000-0000000000c1";

    fn message(text: &str) -> Message {
        serde_json::from_str(text).unwrap()
    }

    fn page<T: DeserializeOwned>(value: &Value) -> Page<T> {
        serde_json::from_value(value.clone()).unwrap()
    }

    #[test]
    fn only_a_server_that_cannot_be_reached_or_is_too_slow_is_not_asked_again() {
        assert!(ServerError::Timeout("thread/list".to_owned()).is_unresponsive());
        assert!(ServerError::Exited("thread/list".to_owned()).is_unresponsive());
        let rejected = ServerError::Rejected {
            method: "thread/list".to_owned(),
            message: "no such thread".to_owned(),
        };
        assert!(!rejected.is_unresponsive());
        assert!(!ServerError::Invalid("unique thread").is_unresponsive());
        assert!(!ServerError::Input("thread/list".to_owned()).is_unresponsive());
    }

    #[test]
    fn any_id_or_error_counts_as_present_but_only_a_number_answers() {
        let request = message(r#"{"id": null, "method": "item/approve"}"#);
        assert!(request.id.is_present());
        assert_eq!(request.method.as_deref(), Some("item/approve"));
        let notification = message(r#"{"method": "thread/started"}"#);
        assert!(!notification.id.is_present());
        let reply = message(r#"{"id": 3, "method": 5, "error": null}"#);
        assert!(matches!(reply.id, Member::Value(3)));
        assert_eq!(reply.method, None);
        assert!(matches!(reply.error, Member::Other(_)));
        let described = message(r#"{"id": 3, "error": {"message": "denied"}}"#);
        assert!(
            matches!(described.error, Member::Value(Failure { message }) if message == "denied")
        );
    }

    #[test]
    fn a_mistyped_thread_field_falls_back_without_hiding_the_thread() {
        // Absolute on every platform; "/work" has no drive on Windows.
        let cwd = std::env::temp_dir();
        let listed: Page<Thread> = page(&json!({"data": [
            {"id": ID, "cwd": cwd, "updatedAt": 1_900_000_000, "name": 5, "preview": "Fallback"},
            "not a thread",
        ]}));
        let mut rows = listed.data.into_iter();
        let found = Conversation::try_from(rows.next().unwrap()).unwrap();
        assert_eq!(found.title(), "Fallback");
        assert!(matches!(
            Conversation::try_from(rows.next().unwrap()),
            Err(ServerError::Invalid("thread id"))
        ));
        assert!(matches!(listed.next_cursor, Cursor::End));
    }

    #[test]
    fn a_search_hit_needs_a_thread_member() {
        let hits: Page<Hit> = page(&json!({
            "data": [{"thread": null}, {}, 4],
            "nextCursor": null,
        }));
        let mut rows = hits.data.into_iter().map(Member::thread);
        assert!(matches!(
            rows.next().unwrap().and_then(Conversation::try_from),
            Err(ServerError::Invalid("thread id"))
        ));
        assert!(matches!(
            rows.next().unwrap(),
            Err(ServerError::Invalid("search hit"))
        ));
        assert!(matches!(
            rows.next().unwrap(),
            Err(ServerError::Invalid("search hit"))
        ));
        assert!(matches!(hits.next_cursor, Cursor::End));
    }

    #[test]
    fn only_a_string_cursor_continues_the_listing() {
        let next: Page<Thread> = page(&json!({"data": [], "nextCursor": "abc"}));
        assert!(matches!(next.next_cursor, Cursor::Next(cursor) if cursor == "abc"));
        let odd: Page<Thread> = page(&json!({"data": [], "nextCursor": 7}));
        assert!(matches!(odd.next_cursor, Cursor::Other(_)));
    }
}
