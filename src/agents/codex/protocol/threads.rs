//! Matches Codex replies to pending requests so each thread can open, move and accept work
//! independently.

use super::{Refusal, parameters};
use crate::{
    agents::{
        codex::{
            Program,
            server::Server,
            wire::{Call, Resumed},
        },
        relay::{
            self, Relay, Result,
            chat::{self, Chat, FirstTurn},
            stream::{self, Delivery, Handler},
        },
        trust::ResolvedFolder,
    },
    app,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use uuid::Uuid;

impl Handler for Threads<'_> {
    fn preparing(&self) -> bool {
        !self.preparing.is_empty()
    }
    fn drain_limit(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(10))
    }
    fn ready(&mut self) -> Result<Option<Value>> {
        use std::sync::mpsc::TryRecvError;
        let (mut job, result) = match self.ready.try_recv() {
            Ok(pair) => pair,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => {
                return Err("Codex preparation worker stopped".into());
            }
        };
        self.preparing.remove(&job.message["id"].to_string());
        match result.and_then(|chat| self.open(&mut job, chat)) {
            Ok(()) => Ok(Some(job.message)),
            Err(error) => {
                refuse(&job.message["id"], &error.to_string())?;
                Ok(None)
            }
        }
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let Ok(msg) = message else {
            return refuse(&Value::Null, "unreadable Codex request");
        };
        let id = msg["id"].clone();
        match self.request(msg) {
            Ok(delivery) => Ok(delivery),
            Err(error) => refuse(&id, &error.to_string()),
        }
    }

    fn agent(&mut self, msg: &Value) -> Result<Delivery> {
        if msg.get("method").is_none()
            && msg.get("id").is_some()
            && let Err(error) = self.answer(msg)
        {
            return refuse(&msg["id"], &error.to_string());
        }
        Ok(Delivery::Pass)
    }
}

fn refuse(id: &Value, why: &str) -> Result<Delivery> {
    relay::reply(&json!({"id":id,"error":{"code":-32602,"message":why}}))?;
    Ok(Delivery::Consumed)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    thread_id: Uuid,
    include_turns: bool,
}
impl Call for Read {
    const METHOD: &'static str = "thread/read";
    type Answer = Resumed;
}

struct Running<'a> {
    chat: Chat<'a>,
    admitted: ResolvedFolder,
}

enum Pending<'a> {
    Open {
        chat: Box<Chat<'a>>,
        admitted: ResolvedFolder,
        resume: Option<Uuid>,
        access: Option<app::Access>,
        host: Option<String>,
    },
    Update {
        thread: Uuid,
        folder: Option<ResolvedFolder>,
        standards: bool,
        first: Option<FirstTurn>,
    },
    Close(Uuid),
}

impl Pending<'_> {
    // A handoff needs the same launch and folder from reservation until
    // acknowledgement. Check either order, without blocking other chats.
    fn changes(&self, id: Uuid) -> bool {
        match self {
            Self::Open { resume, .. } => *resume == Some(id),
            Self::Update {
                thread,
                folder,
                first,
                ..
            } => *thread == id && (first.is_some() || folder.is_some()),
            Self::Close(thread) => *thread == id,
        }
    }
}

/// A slow update or plugin download must not stop traffic for open chats.
struct Opening {
    message: Value,
    folder: Option<PathBuf>,
    resume: Option<Uuid>,
    original: Option<Uuid>,
}

impl Opening {
    fn prepare<'a>(&mut self, relay: &'a Relay, empty: &Path) -> Result<Chat<'a>> {
        // Reading an uncached thread starts another app-server and can take
        // just as long as installing the plugins for its folder.
        if self.folder.is_none() {
            self.folder = Some(Self::saved(
                empty,
                self.original.ok_or(Refusal::OtherThread)?,
            )?);
        }
        let folder = self.folder.as_ref().ok_or(Refusal::OtherFolder)?;
        self.message["params"]["cwd"] = json!(folder);
        Chat::prepare(relay, folder, self.resume, self.original)
    }
    fn saved(empty: &Path, id: Uuid) -> Result<PathBuf> {
        let mut command = Program::find()?.command();
        command.current_dir(empty);
        let mut server = Server::start(command, env!("CARGO_PKG_VERSION"))?;
        let read = server.call(&Read {
            thread_id: id,
            include_turns: false,
        })?;
        if read.thread.id != id.to_string() {
            return Err("Codex read another thread".into());
        }
        Ok(read.thread.cwd)
    }
}

pub(super) struct Threads<'a> {
    submit: std::sync::mpsc::SyncSender<Opening>,
    ready: std::sync::mpsc::Receiver<(Opening, Result<Chat<'a>>)>,
    preparing: HashMap<String, Option<Uuid>>,

    relay: &'a Relay,
    folder: PathBuf,
    chats: HashMap<Uuid, Running<'a>>,
    pending: HashMap<String, Pending<'a>>,
}

impl Drop for Threads<'_> {
    fn drop(&mut self) {
        // Release every conversation for resume before waiting for any
        // handoff. A slow reply in one chat must not keep another open.
        let listeners: Vec<_> = self
            .chats
            .values_mut()
            .filter_map(|running| running.chat.stop_listening())
            .collect();
        self.chats.clear();
        self.pending.clear();
        drop(listeners);
    }
}

fn thread(params: &Value) -> Result<Uuid> {
    Ok(params["threadId"]
        .as_str()
        .ok_or("missing threadId")?
        .parse()?)
}
impl<'a> Threads<'a> {
    pub(super) fn run(
        command: std::process::Command,
        relay: &'a Relay,
        folder: PathBuf,
        empty: &'a Path,
    ) -> Result<std::process::ExitCode> {
        std::thread::scope(|scope| {
            let (submit, jobs) = std::sync::mpsc::sync_channel::<Opening>(64);
            let (done, ready) = std::sync::mpsc::channel();
            scope.spawn(move || {
                for mut job in jobs {
                    let chat = job.prepare(relay, empty);
                    if done.send((job, chat)).is_err() {
                        break;
                    }
                }
            });
            let threads = Threads {
                submit,
                ready,
                preparing: HashMap::new(),
                relay,
                folder,
                chats: HashMap::new(),
                pending: HashMap::new(),
            };
            stream::run(command, threads)
        })
    }

    fn request(&mut self, mut msg: Value) -> Result<Delivery> {
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) else {
            if msg.get("result").is_some() || msg.get("error").is_some() {
                return Ok(Delivery::Pass);
            }
            return Err("missing Codex method".into());
        };
        let request = msg["id"].to_string();
        if self.pending.contains_key(&request) || self.preparing.contains_key(&request) {
            return Err(Refusal::RequestId.into());
        }
        let params = &mut msg["params"];
        if matches!(
            method.as_str(),
            "config/read"
                | "skills/list"
                | "thread/read"
                | "thread/list"
                | "model/list"
                | "account/read"
                | "thread/loaded/list"
        ) {
            return Ok(Delivery::Pass);
        }
        let opening = matches!(
            method.as_str(),
            "thread/start" | "thread/resume" | "thread/fork"
        );
        let turn = matches!(method.as_str(), "turn/start" | "thread/settings/update");
        if opening || turn || method == "thread/unsubscribe" {
            if request == "null" {
                return Err(Refusal::RequestId.into());
            }
            if !params.is_object() {
                return Err(Refusal::Parameters.into());
            }
        }
        if (turn
            || matches!(
                method.as_str(),
                "thread/fork" | "thread/resume" | "thread/unsubscribe"
            ))
            && let id = thread(params)?
            && (self.pending.values().any(|pending| pending.changes(id))
                || self.preparing.values().any(|v| *v == Some(id)))
        {
            return Err("wait for Codex to answer the pending request for this thread".into());
        }
        if opening || turn {
            // The chat checks its own cwd against the path it admitted.
            // Every other folder in the request needs a fresh check.
            for (key, value) in params.as_object().ok_or(Refusal::Parameters)? {
                if key != "cwd" {
                    parameters::check_field(key, value, &self.relay.trust)?;
                }
            }
        }
        if opening {
            parameters::check_overrides(&params["config"], &self.relay.trust)?;
            self.schedule(request, &method, msg)?;
            return Ok(Delivery::Consumed);
        }
        if turn {
            return Ok(if self.update(request, &method, params)? {
                Delivery::Replace(msg)
            } else {
                Delivery::Pass
            });
        }
        if method == "thread/unsubscribe" {
            self.pending
                .insert(request, Pending::Close(thread(params)?));
        } else {
            parameters::check_paths(params, &self.relay.trust)?;
        }
        Ok(Delivery::Pass)
    }

    fn schedule(&mut self, request: String, method: &str, message: Value) -> Result<()> {
        let params = &message["params"];
        let original = if method == "thread/start" {
            None
        } else {
            Some(thread(params)?)
        };
        let resume = original.filter(|_| method == "thread/resume");
        let folder = if params["cwd"].is_null() {
            match original {
                Some(id) => self.chats.get(&id).map(|running| running.chat.cwd.clone()),
                None => Some(self.folder.clone()),
            }
        } else {
            Some(PathBuf::from(
                params["cwd"].as_str().ok_or("cwd must be a path")?,
            ))
        };

        self.submit
            .try_send(Opening {
                message,
                folder,
                resume,
                original,
            })
            .map_err(|_| "Codex preparation queue unavailable")?;
        self.preparing.insert(request, original);
        Ok(())
    }

    fn open(&mut self, job: &mut Opening, chat: Chat<'a>) -> Result<()> {
        let request = job.message["id"].to_string();
        let params = &mut job.message["params"];
        let resume = job.resume;
        // Preparation returns only the destination. Check the parents we
        // will remember before forwarding the app's original path.
        let admitted = ResolvedFolder::new(job.folder.as_deref().ok_or(Refusal::OtherFolder)?)?;
        if admitted.destination != chat.cwd {
            return Err(Refusal::OtherFolder.into());
        }
        self.relay.trust.require_resolved(&admitted)?;
        let (access, host) = parameters::configure(params, &chat.settings)?;
        // The app can withdraw trust while this opening is queued.
        parameters::check_overrides(&params["config"], &self.relay.trust)?;
        parameters::check_paths(params, &self.relay.trust)?;
        self.pending.insert(
            request,
            Pending::Open {
                chat: Box::new(chat),
                admitted,
                resume,
                access,
                host,
            },
        );
        Ok(())
    }

    fn update(&mut self, request: String, method: &str, params: &mut Value) -> Result<bool> {
        let id = thread(params)?;
        let running = self.chats.get(&id).ok_or(Refusal::Unbound)?;
        let moved = running.changed_folder(&params["cwd"], self.relay)?;
        if moved
            .as_ref()
            .is_some_and(|folder| folder.destination != running.chat.cwd)
            && running.chat.is_first()
            && method == "turn/start"
            && params["input"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .any(|item| item["text"].as_str().and_then(chat::handoff).is_some())
            })
        {
            return Err("open the handoff in its intended folder".into());
        }
        let standards = if method == "turn/start"
            && let Some(text) = running.chat.changed_standards()
        {
            parameters::standards(params, text)?;
            true
        } else {
            false
        };
        let first = if method == "turn/start" {
            let text = params["input"]
                .as_array()
                .and_then(|a| a.iter().find_map(|s| s["text"].as_str()));
            running.chat.first_turn(text)?
        } else {
            None
        };
        if first.is_some() || moved.is_some() || standards {
            self.pending.insert(
                request,
                Pending::Update {
                    thread: id,
                    folder: moved,
                    standards,
                    first,
                },
            );
        }
        Ok(standards)
    }

    fn answer(&mut self, msg: &Value) -> Result<()> {
        let Some(pending) = self.pending.remove(&msg["id"].to_string()) else {
            return Ok(());
        };
        if msg.get("error").is_some() {
            return Ok(());
        }
        match pending {
            Pending::Open {
                chat,
                admitted,
                resume,
                access,
                host,
            } => {
                // Once Codex acknowledges a resume the previous binding is
                // stale. Restore it only after the new placement is recorded.
                let previous = resume.and_then(|id| self.chats.remove(&id));
                let mut chat = *chat;
                let thread = &msg["result"]["thread"];
                let id: Uuid = thread["id"]
                    .as_str()
                    .ok_or("Codex did not return a thread ID")?
                    .parse()?;
                if resume.is_some_and(|expected| expected != id) {
                    return Err(Refusal::OtherThread.into());
                }
                if let Some(folder) = thread["cwd"].as_str()
                    && dunce::canonicalize(folder)? != chat.cwd
                {
                    return Err(Refusal::OtherFolder.into());
                }
                if !admitted.still_current()? {
                    return Err(Refusal::OtherFolder.into());
                }
                let running = if let Some(mut running) = previous {
                    running.chat.refresh(chat, host, access)?;
                    running.admitted = admitted;
                    running
                } else {
                    if self.chats.contains_key(&id) {
                        return Err("Codex returned an existing conversation".into());
                    }
                    chat.bind(id, host, access)?;
                    Running { chat, admitted }
                };
                self.chats.insert(id, running);
            }
            Pending::Update {
                thread,
                folder,
                standards,
                first,
            } => {
                if let Some(folder) = folder {
                    // Codex has already moved. A failed write must close the
                    // old launch, never leave it available to a later turn.
                    let mut running = self.chats.remove(&thread).ok_or(Refusal::Unbound)?;
                    if !folder.still_current()? {
                        return Err(Refusal::OtherFolder.into());
                    }
                    if folder.destination != running.chat.cwd {
                        running.chat.moved(folder.destination.clone())?;
                    }
                    running.admitted = folder;
                    self.chats.insert(thread, running);
                }
                if let Some(running) = self.chats.get_mut(&thread) {
                    if let Some(first) = first {
                        let turn = &msg["result"]["turn"];
                        if turn["id"].as_str().is_none_or(str::is_empty)
                            || turn["status"] != "inProgress"
                        {
                            return Err("Codex did not start the first turn".into());
                        }
                        running.chat.started(first)?;
                    }
                    if standards {
                        running.chat.delivered()?;
                    }
                }
            }
            Pending::Close(id) => {
                self.chats.remove(&id);
            }
        }
        Ok(())
    }
}

impl Running<'_> {
    fn changed_folder(&self, cwd: &Value, relay: &Relay) -> Result<Option<ResolvedFolder>> {
        let given = match cwd {
            Value::Null => &self.admitted.given,
            Value::String(path) => Path::new(path),
            _ => return Err("invalid cwd".into()),
        };
        let folder = ResolvedFolder::new(given)?;
        if self.admitted.same_as(&folder) {
            return Ok(None);
        }
        if cwd.is_null() && folder.destination != self.chat.cwd {
            return Err(Refusal::OtherFolder.into());
        }
        relay.trust.require_resolved(&folder)?;
        Ok(Some(folder))
    }
}
