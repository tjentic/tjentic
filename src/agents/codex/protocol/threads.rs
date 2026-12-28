//! Matches Codex replies to pending requests so each thread can open, move and accept work
//! independently.

use super::{
    Refusal, parameters,
    parameters::{Input, Request, Target},
};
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
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use serde_with::DeserializeFromStr;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use strum::EnumString;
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
        self.preparing.remove(&job.request);
        match result.and_then(|chat| self.open(&mut job, chat)) {
            Ok(()) => Ok(Some(job.message)),
            Err(error) => {
                refuse(&job.request, &error.to_string())?;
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
        // Server requests use an independent ID space, even with a matching ID.
        if msg.get("method").is_some() {
            return Ok(Delivery::Pass);
        }
        let Ok(id) = RequestId::deserialize(&msg["id"]) else {
            return Ok(Delivery::Pass);
        };
        let Some(pending) = self.pending.remove(&id) else {
            return Ok(Delivery::Pass);
        };
        if msg.get("error").is_some() {
            return Ok(Delivery::Pass);
        }
        match self.answer(pending, &msg["result"]) {
            Ok(()) => Ok(Delivery::Pass),
            Err(error) => refuse(&id, &error.to_string()),
        }
    }
}

fn refuse(id: &impl Serialize, why: &str) -> Result<Delivery> {
    relay::reply(&json!({"id":id,"error":{"code":-32602,"message":why}}))?;
    Ok(Delivery::Consumed)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(untagged)]
enum RequestId {
    Number(i64),
    Text(String),
}

// Serde can also decode a struct from a positional array, which app-server never sends.
fn result_object<'de, T: Deserialize<'de>>(value: &'de Value) -> Result<T> {
    if !value.is_object() {
        return Err("expected an object in the Codex result".into());
    }
    Ok(T::deserialize(value)?)
}

#[derive(Deserialize)]
struct Thread {
    id: Uuid,
    cwd: PathBuf,
    #[serde(rename = "turns")]
    _turns: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    status: TurnStatus,
    error: Option<IgnoredAny>,
    #[serde(rename = "items")]
    _items: Vec<IgnoredAny>,
}

#[derive(EnumString, DeserializeFromStr)]
#[strum(serialize_all = "camelCase")]
enum TurnStatus {
    InProgress,
    Completed,
    Interrupted,
    Failed,
}

#[derive(EnumString, DeserializeFromStr)]
#[strum(serialize_all = "camelCase")]
enum SubscriptionStatus {
    Unsubscribed,
    NotSubscribed,
    NotLoaded,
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
        change: Change,
    },
    Close(Uuid),
}

enum Change {
    Settings,
    Turn {
        standards: bool,
        first: Option<FirstTurn>,
    },
}

impl Change {
    fn confirm(&self, result: &Value) -> Result<()> {
        if !result.is_object() {
            return Err("missing Codex update result".into());
        }
        if let Self::Turn { .. } = self {
            let turn: Turn = result_object(&result["turn"])?;
            if turn.id.is_empty()
                || !matches!(turn.status, TurnStatus::InProgress)
                || turn.error.is_some()
            {
                return Err("Codex did not start the turn".into());
            }
        }
        Ok(())
    }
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
                change,
            } => {
                *thread == id
                    && (folder.is_some() || matches!(change, Change::Turn { first: Some(_), .. }))
            }
            Self::Close(thread) => *thread == id,
        }
    }
}

/// A slow update or plugin download must not stop traffic for open chats.
struct Opening {
    request: RequestId,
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
    preparing: HashMap<RequestId, Option<Uuid>>,

    relay: &'a Relay,
    folder: PathBuf,
    chats: HashMap<Uuid, Running<'a>>,
    pending: HashMap<RequestId, Pending<'a>>,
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

    fn request(&mut self, msg: Value) -> Result<Delivery> {
        if msg.get("method").is_none()
            && (msg.get("result").is_some() || msg.get("error").is_some())
        {
            return Ok(Delivery::Pass);
        }
        let request = Request::read(&msg)?;
        let id = RequestId::deserialize(&msg["id"]).ok();
        if id
            .as_ref()
            .is_some_and(|id| self.pending.contains_key(id) || self.preparing.contains_key(id))
        {
            return Err(Refusal::RequestId.into());
        }
        let params = &msg["params"];
        let id = id.ok_or(Refusal::RequestId);
        match request {
            Request::Inspect => Ok(Delivery::Pass),
            Request::Other => {
                parameters::check_paths(params, &self.relay.trust)?;
                Ok(Delivery::Pass)
            }
            Request::Unsubscribe {
                params: subscription,
            } => {
                let id = id?;
                self.available(subscription.thread_id)?;
                parameters::check_paths(params, &self.relay.trust)?;
                self.pending
                    .insert(id, Pending::Close(subscription.thread_id));
                Ok(Delivery::Pass)
            }
            Request::Start { params } => self.schedule(id?, msg, params.cwd, None, None),
            Request::Resume { params } => {
                let thread = Some(params.thread_id);
                self.schedule(id?, msg, params.cwd, thread, thread)
            }
            Request::Fork { params } => {
                self.schedule(id?, msg, params.cwd, Some(params.thread_id), None)
            }
            Request::Turn { params } => self.update(id?, msg, &params.target, Some(&params.input)),
            Request::Settings { params } => self.update(id?, msg, &params, None),
        }
    }

    fn available(&self, thread: Uuid) -> Result<()> {
        if self.pending.values().any(|pending| pending.changes(thread))
            || self.preparing.values().any(|v| *v == Some(thread))
        {
            return Err("wait for Codex to answer the pending request for this thread".into());
        }
        Ok(())
    }

    fn check_folders(&self, params: &Value) -> Result<()> {
        // The chat checks its own cwd against the path it admitted.
        for (key, value) in params.as_object().ok_or(Refusal::Parameters)? {
            if key != "cwd" {
                parameters::check_field(key, value, &self.relay.trust)?;
            }
        }
        Ok(())
    }

    fn schedule(
        &mut self,
        request: RequestId,
        message: Value,
        cwd: Option<PathBuf>,
        original: Option<Uuid>,
        resume: Option<Uuid>,
    ) -> Result<Delivery> {
        if let Some(thread) = original {
            self.available(thread)?;
        }
        self.check_folders(&message["params"])?;
        parameters::check_overrides(&message["params"]["config"], &self.relay.trust)?;
        let folder = cwd.or_else(|| match original {
            Some(id) => self.chats.get(&id).map(|running| running.chat.cwd.clone()),
            None => Some(self.folder.clone()),
        });

        self.submit
            .try_send(Opening {
                request: request.clone(),
                message,
                folder,
                resume,
                original,
            })
            .map_err(|_| "Codex preparation queue unavailable")?;
        self.preparing.insert(request, original);
        Ok(Delivery::Consumed)
    }

    fn open(&mut self, job: &mut Opening, chat: Chat<'a>) -> Result<()> {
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
            job.request.clone(),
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

    fn update(
        &mut self,
        request: RequestId,
        mut message: Value,
        target: &Target,
        input: Option<&[Input]>,
    ) -> Result<Delivery> {
        let id = target.thread_id;
        self.available(id)?;
        self.check_folders(&message["params"])?;
        let running = self.chats.get(&id).ok_or(Refusal::Unbound)?;
        let folder = running.changed_folder(target.cwd.as_deref(), self.relay)?;
        let mut delivery = Delivery::Pass;
        let change = if let Some(input) = input {
            if folder
                .as_ref()
                .is_some_and(|f| f.destination != running.chat.cwd)
                && running.chat.is_first()
                && input
                    .iter()
                    .filter_map(Input::text)
                    .any(|text| chat::handoff(text).is_some())
            {
                return Err("open the handoff in its intended folder".into());
            }
            let standards = running.chat.changed_standards();
            if let Some(text) = standards {
                parameters::standards(&mut message["params"], text)?;
                delivery = Delivery::Replace(message);
            }
            let first = running
                .chat
                .first_turn(input.iter().find_map(Input::text))?;
            if first.is_none() && standards.is_none() && folder.is_none() {
                return Ok(Delivery::Pass);
            }
            Change::Turn {
                standards: standards.is_some(),
                first,
            }
        } else if folder.is_some() {
            Change::Settings
        } else {
            return Ok(Delivery::Pass);
        };
        self.pending.insert(
            request,
            Pending::Update {
                thread: id,
                folder,
                change,
            },
        );
        Ok(delivery)
    }

    fn answer(&mut self, pending: Pending<'a>, result: &Value) -> Result<()> {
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
                let Thread { id, cwd, .. } = result_object(&result["thread"])?;
                if resume.is_some_and(|expected| expected != id) {
                    return Err(Refusal::OtherThread.into());
                }
                if !cwd.is_absolute() || dunce::canonicalize(cwd)? != chat.cwd {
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
                change,
            } => {
                if let Err(error) = change.confirm(result) {
                    // A malformed answer leaves the actual working folder uncertain.
                    if folder.is_some() {
                        self.chats.remove(&thread);
                    }
                    return Err(error);
                }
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
                if let Change::Turn { standards, first } = change
                    && let Some(running) = self.chats.get_mut(&thread)
                {
                    if let Some(first) = first {
                        running.chat.started(first)?;
                    }
                    if standards {
                        running.chat.delivered()?;
                    }
                }
            }
            Pending::Close(id) => match SubscriptionStatus::deserialize(&result["status"])? {
                SubscriptionStatus::Unsubscribed
                | SubscriptionStatus::NotSubscribed
                | SubscriptionStatus::NotLoaded => {
                    self.chats.remove(&id);
                }
            },
        }
        Ok(())
    }
}

impl Running<'_> {
    fn changed_folder(&self, cwd: Option<&Path>, relay: &Relay) -> Result<Option<ResolvedFolder>> {
        let given = cwd.unwrap_or(&self.admitted.given);
        let folder = ResolvedFolder::new(given)?;
        if self.admitted.same_as(&folder) {
            return Ok(None);
        }
        if cwd.is_none() && folder.destination != self.chat.cwd {
            return Err(Refusal::OtherFolder.into());
        }
        relay.trust.require_resolved(&folder)?;
        Ok(Some(folder))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_reply_must_carry_an_array_of_turns() {
        let mut thread = json!({"id":Uuid::new_v4(),"cwd":"/project","turns":false});
        assert!(result_object::<Thread>(&thread).is_err());
        thread["turns"] = json!([{"extra":true}]);
        assert!(result_object::<Thread>(&thread).is_ok());
    }

    #[test]
    fn only_a_started_turn_can_deliver_standards_or_confirm_a_move() {
        let turn = Change::Turn {
            standards: true,
            first: None,
        };
        for result in [
            Value::Null,
            json!({}),
            json!({"turn":{"id":"real","status":"inProgress","items":false}}),
            json!({"turn":{"id":"id","status":"inProgress"}}),
            json!({"turn":{"id":"id","status":"inProgress","items":{}}}),
            json!({"turn":["id","inProgress",null,[]]}),
            json!({"turn":{"id":"","status":"inProgress","items":[]}}),
            json!({"turn":{"id":"id","status":{"inProgress":null},"items":[]}}),
            json!({"turn":{"id":"id","status":"failed","items":[]}}),
            json!({"turn":{"id":"id","status":"inProgress","items":[],"error":{"message":"failed"}}}),
        ] {
            assert!(turn.confirm(&result).is_err(), "{result}");
        }
        turn.confirm(
            &json!({"turn":{"id":"opaque","status":"inProgress","items":[{"type":"future"}],"error":null,"extra":42}}),
        )
        .unwrap();
        Change::Settings.confirm(&json!({})).unwrap();
        assert!(Change::Settings.confirm(&Value::Null).is_err());
    }
}
