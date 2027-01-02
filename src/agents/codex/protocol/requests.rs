//! Matches Codex replies to pending requests so each thread can open, move and accept work
//! independently.

mod reopening;

use self::reopening::{Loaded, Reopening};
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
            stream::{self, Delivery, Handler},
            threads::{self, Opening, Origin, Threads, Update},
        },
    },
    app,
};
use display_full_error::DisplayFullErrorExt as _;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use serde_with::DeserializeFromStr;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::{Path, PathBuf},
};
use strum::EnumString;
use uuid::Uuid;

impl Handler for Requests<'_> {
    fn preparing(&self) -> bool {
        let is_holding = |pending: &Pending<'_>| matches!(pending, Pending::Delivery { held, .. } if !held.is_empty());
        !self.preparing.is_empty()
            || !self.reopening.is_empty()
            || !self.released.is_empty()
            || self.pending.values().any(is_holding)
    }
    fn drain_limit(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(10))
    }
    fn ready(&mut self) -> Result<Option<Delivery>> {
        use std::sync::mpsc::TryRecvError;
        if let Some(message) = self.deliveries.pop_front() {
            return Ok(Some(Delivery::Replace(message)));
        }
        if let Some(message) = self.released.pop_front() {
            return Ok(Some(match self.app(Ok(message.clone()))? {
                Delivery::Pass => Delivery::Replace(message),
                delivery => delivery,
            }));
        }
        self.reopen_due();
        let (mut job, result) = match self.ready.try_recv() {
            Ok(pair) => pair,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => {
                return Err("Codex preparation worker stopped".into());
            }
        };
        self.preparing.remove(&job.request);
        if let Some(thread) = self.reopens_with(&job.request) {
            self.unload(thread, job, result);
            return Ok(Some(Delivery::Consumed));
        }
        match result.and_then(|opening| self.open(&mut job, opening)) {
            Ok(()) => Ok(Some(Delivery::Replace(job.message))),
            Err(error) => {
                refuse(&job.request, &error.display_full().to_string())?;
                Ok(None)
            }
        }
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let Ok(msg) = message else {
            return refuse(&Value::Null, "unreadable Codex request");
        };
        if self.holds(&msg) || self.awaits_delivery(&msg) {
            return Ok(Delivery::Consumed);
        }
        let id = msg["id"].clone();
        match self.request(msg) {
            Ok(delivery) => Ok(delivery),
            Err(error) => refuse(&id, &error.display_full().to_string()),
        }
    }

    fn agent(&mut self, msg: &Value) -> Result<Delivery> {
        // Server requests use an independent ID space, even with a matching ID.
        if let Some(method) = msg.get("method") {
            let thread = result_object::<parameters::Subscription>(&msg["params"]);
            // Codex also unloads a thread the app didn't unsubscribe from, as when it archives one.
            let unloaded = method == "thread/closed"
                || (method == "thread/status/changed"
                    && msg["params"]["status"]["type"] == "notLoaded");
            if let Ok(on) = &thread {
                if unloaded {
                    self.loaded.remove(&on.thread_id);
                }
                if self.hides(on.thread_id, method) {
                    return Ok(Delivery::Consumed);
                }
                if method == "turn/started" || method == "turn/completed" {
                    self.runs(on.thread_id, method == "turn/started");
                }
                if method == "turn/completed" {
                    // One that was interrupted says nothing of its last reply.
                    self.threads.answered(on.thread_id);
                }
            }
            if let Ok(on) = thread {
                if unloaded {
                    self.closed(on.thread_id);
                } else if method == "turn/started" {
                    self.deliver(on.thread_id);
                } else if method == "thread/tokenUsage/updated" {
                    // Codex sends it once every call of a reply is answered.
                    self.threads.answered(on.thread_id);
                } else if method == "item/completed"
                    && let Ok(Item::ContextCompaction) = result_object(&msg["params"]["item"])
                {
                    self.compacted(on.thread_id);
                }
            }
            return Ok(Delivery::Pass);
        }
        let Ok(id) = RequestId::deserialize(&msg["id"]) else {
            return Ok(Delivery::Pass);
        };
        if let Some((thread, message)) = self.heard.remove(&id)
            && msg.get("error").is_none()
        {
            self.threads.heard(thread, &message);
        }
        let Some(pending) = self.pending.remove(&id) else {
            return Ok(Delivery::Pass);
        };
        if let Pending::Delivery { update, held } = pending {
            let given = match msg.get("error") {
                Some(error) => Err(error.to_string().into()),
                None => update.map_or(Ok(()), |update| self.threads.confirm(update, Ok(()))),
            };
            // The thread's next turn brings changed standards otherwise, and a message's skills
            // still count as unread.
            if let Err(error) = given {
                eprintln!("tj: giving Codex this chat's standards: {error}");
            }
            self.released.extend(held);
            return Ok(Delivery::Consumed);
        }
        if let Pending::Unload(load) = pending {
            // Whatever became of that, Codex says next whether it has the thread loaded.
            self.deliveries.push_back(load);
            return Ok(Delivery::Consumed);
        }
        let failed = msg.get("error");
        if let Some(thread) = self.reopens_with(&id) {
            let reply = match failed {
                Some(error) => Err(error.to_string().into()),
                None => self.answer(pending, &msg["result"]),
            };
            self.reloaded(thread, reply)?;
            return Ok(Delivery::Consumed);
        }
        if failed.is_some() {
            return Ok(Delivery::Pass);
        }
        match self.answer(pending, &msg["result"]) {
            Ok(()) => Ok(Delivery::Pass),
            Err(error) => refuse(&id, &error.display_full().to_string()),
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
    status: Option<Status>,
    #[serde(rename = "turns")]
    _turns: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Status {
    Active,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Item {
    ContextCompaction,
    #[serde(other)]
    Other,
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

enum Pending<'a> {
    Open {
        /// What the app asked for.
        params: Value,
        opening: Box<Opening<'a>>,
        access: Option<app::Access>,
        host: Option<String>,
    },
    Update {
        update: Update,
        change: Change,
    },
    /// TJ's own request, which brings a thread its changed standards or a queued message's skills.
    Delivery {
        /// Nothing once that thread has closed, or for the skills of a queued message.
        update: Option<Update>,
        /// What the app sent for the thread meanwhile, from the first message that starts a turn.
        held: Vec<Value>,
    },
    Close(Uuid),
    RetiredTurn,
    /// A turn of this thread that brings nothing of TJ's.
    Turn(Uuid),
    /// TJ's own request, which unloads a thread for this one to load again.
    Unload(Value),
}

enum Change {
    Settings,
    Turn,
}

impl Change {
    fn confirm(&self, result: &Value) -> Result<()> {
        if !result.is_object() {
            return Err("missing Codex update result".into());
        }
        if let Self::Turn = self {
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

#[derive(Clone, Copy)]
enum Operation {
    Transition,
    SettingsOnly,
    Unsubscribe,
}

impl Pending<'_> {
    // A resume must wait even for a turn that only delivers standards.
    // Otherwise its reply could credit a different selection.
    fn blocks(&self, id: Uuid, operation: Operation) -> bool {
        match self {
            Self::Open { opening, .. } => opening.resumes(id),
            Self::Update { update, .. } => {
                update.thread() == id
                    && match operation {
                        Operation::Transition => true,
                        Operation::SettingsOnly | Operation::Unsubscribe => {
                            !update.only_standards()
                        }
                    }
            }
            Self::Close(thread) => *thread == id,
            // The app doesn't know of TJ's own request, so it can't wait for it.
            Self::RetiredTurn | Self::Delivery { .. } | Self::Turn(_) | Self::Unload(_) => false,
        }
    }
}

/// A slow update or plugin download must not stop traffic for open chats.
struct Job {
    request: RequestId,
    message: Value,
    folder: Option<PathBuf>,
    origin: Origin,
}

impl Job {
    fn prepare<'a>(&mut self, relay: &'a Relay, empty: &Path) -> Result<Opening<'a>> {
        // Reading an uncached thread starts another app-server and can take
        // just as long as installing the plugins for its folder.
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => Self::saved(empty, self.origin.original().ok_or(Refusal::OtherThread)?)?,
        };
        self.message["params"]["cwd"] = json!(folder);
        Opening::prepare(relay, &folder, self.origin)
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

pub(super) struct Requests<'a> {
    submit: std::sync::mpsc::SyncSender<Job>,
    ready: std::sync::mpsc::Receiver<(Job, Result<Opening<'a>>)>,
    preparing: HashMap<RequestId, Origin>,
    /// TJ's own requests that have yet to go to Codex.
    deliveries: VecDeque<Value>,

    relay: &'a Relay,
    folder: PathBuf,
    /// The plugins the app server's own arguments name.
    chosen: BTreeSet<String>,
    pending: HashMap<RequestId, Pending<'a>>,
    threads: Threads<'a>,
    /// The thread and the message whose skills each request brings it.
    heard: HashMap<RequestId, (Uuid, String)>,
    loaded: HashMap<Uuid, Loaded>,
    reopening: HashMap<Uuid, Reopening>,
    /// What TJ held for the app, which can go now.
    released: VecDeque<Value>,
}

impl Drop for Requests<'_> {
    fn drop(&mut self) {
        self.threads.shutdown(|| {
            self.pending.clear();
            self.ready.try_iter().for_each(drop);
        });
    }
}

impl<'a> Requests<'a> {
    pub(super) fn run(
        command: std::process::Command,
        relay: &'a Relay,
        folder: PathBuf,
        empty: &'a Path,
        chosen: BTreeSet<String>,
    ) -> Result<std::process::ExitCode> {
        std::thread::scope(|scope| {
            let (submit, jobs) = std::sync::mpsc::sync_channel::<Job>(64);
            let (done, ready) = std::sync::mpsc::channel();
            scope.spawn(move || {
                for mut job in jobs {
                    let opening = job.prepare(relay, empty);
                    if done.send((job, opening)).is_err() {
                        break;
                    }
                }
            });
            let requests = Requests {
                submit,
                ready,
                preparing: HashMap::new(),
                deliveries: VecDeque::new(),
                relay,
                folder,
                chosen,
                threads: Threads::default(),
                pending: HashMap::new(),
                heard: HashMap::new(),
                loaded: HashMap::new(),
                reopening: HashMap::new(),
                released: VecDeque::new(),
            };
            stream::run(relay, command, requests)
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
            Request::Queue { params: queued } => {
                if queued
                    .input
                    .iter()
                    .filter_map(Input::text)
                    .any(threads::offers_handoff)
                {
                    return Err("send the handoff as the first turn of its chat".into());
                }
                // Codex starts a queued message by itself, and has no field in one for these.
                if self.reopens(queued.thread_id) || self.threads.awaits_standards(queued.thread_id)
                {
                    // The turn on its way may be bringing them, and a resume may change them.
                    self.available(queued.thread_id, Operation::Transition)?;
                    return Err("Codex doesn't have this chat's current project standards yet. Send a message without queueing it first, so that Codex gets them".into());
                }
                parameters::check_paths(params, &self.relay.trust)?;
                Ok(self.bring_skills(&queued, msg))
            }
            Request::Steer { params: joining } => {
                parameters::check_paths(params, &self.relay.trust)?;
                Ok(self.bring_skills(&joining, msg))
            }
            Request::Unsubscribe {
                params: subscription,
            } => {
                let id = id?;
                self.available(subscription.thread_id, Operation::Unsubscribe)?;
                parameters::check_paths(params, &self.relay.trust)?;
                self.pending
                    .insert(id, Pending::Close(subscription.thread_id));
                Ok(Delivery::Pass)
            }
            Request::Start { params } => self.schedule(id?, msg, params.cwd, Origin::New),
            Request::Resume { params } => {
                self.schedule(id?, msg, params.cwd, Origin::Resume(params.thread_id))
            }
            Request::Fork { params } => {
                self.schedule(id?, msg, params.cwd, Origin::Fork(params.thread_id))
            }
            Request::Turn { params } => self.update(id?, msg, &params.target, Some(&params.input)),
            Request::Settings { params } => self.update(id?, msg, &params, None),
        }
    }

    /// Have Codex take the skills that `said` needs before `request`, which brings it `said` and
    /// has no field for them.
    fn bring_skills(&mut self, said: &parameters::Message, request: Value) -> Delivery {
        let (thread, message) = (said.thread_id, said.text());
        let Some(text) = self.threads.hear(thread, &message) else {
            return Delivery::Pass;
        };
        let id = Uuid::new_v4().to_string();
        let skills = parameters::inject(&id, thread, &text);
        self.deliveries.extend([skills, request]);
        let (update, held) = (None, Vec::new());
        let id = RequestId::Text(id);
        self.heard.insert(id.clone(), (thread, message));
        self.pending.insert(id, Pending::Delivery { update, held });
        Delivery::Consumed
    }

    fn available(&self, thread: Uuid, operation: Operation) -> Result<()> {
        if self
            .pending
            .values()
            .any(|pending| pending.blocks(thread, operation))
            || self
                .preparing
                .values()
                .any(|origin| origin.original() == Some(thread))
        {
            return Err("wait for Codex to answer the pending request for this thread".into());
        }
        Ok(())
    }

    /// Whether a resume of `thread` still waits for its answer.
    fn reopens(&self, thread: Uuid) -> bool {
        self.preparing
            .values()
            .any(|origin| origin.resume() == Some(thread))
            || self.pending.values().any(|pending| {
                matches!(pending, Pending::Open { opening, .. } if opening.resumes(thread))
            })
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
        origin: Origin,
    ) -> Result<Delivery> {
        let original = origin.original();
        if let Some(thread) = original {
            self.available(thread, Operation::Transition)?;
        }
        self.check_folders(&message["params"])?;
        let folder = cwd.or_else(|| match original {
            Some(id) => self.threads.folder(id).map(Path::to_path_buf),
            None => Some(self.folder.clone()),
        });

        self.submit
            .try_send(Job {
                request: request.clone(),
                message,
                folder,
                origin,
            })
            .map_err(|_| "Codex preparation queue unavailable")?;
        self.preparing.insert(request, origin);
        Ok(Delivery::Consumed)
    }

    fn open(&mut self, job: &mut Job, opening: Opening<'a>) -> Result<()> {
        let params = &mut job.message["params"];
        let asked = params.clone();
        let (access, host) = parameters::configure(params, opening.settings()?, &self.chosen)?;
        // The app can withdraw trust while this opening is queued.
        parameters::check_paths(params, &self.relay.trust)?;
        self.pending.insert(
            job.request.clone(),
            Pending::Open {
                params: asked,
                opening: Box::new(opening),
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
        self.check_folders(&message["params"])?;
        let cwd = target.cwd.as_deref();
        let mut is_changed = false;
        let (update, change) = if let Some(input) = input {
            self.available(id, Operation::Transition)?;
            is_changed = self.threads.correct(id, &mut message["params"]["input"]);
            let is_next = !self.is_running(id);
            let texts = || input.iter().filter_map(Input::text);
            let turn = self.threads.turn(id, cwd, texts(), is_next)?;
            let said = texts().collect::<Vec<_>>().join("\n");
            if let Some(text) = self.threads.hear(id, &said) {
                parameters::add_context(&mut message["params"], "tj-skills", &text)?;
                self.heard.insert(request.clone(), (id, said));
                is_changed = true;
            }
            (turn, Change::Turn)
        } else {
            let relocation = self.threads.relocate(id, cwd)?;
            let operation = if relocation.is_some() {
                Operation::Transition
            } else {
                Operation::SettingsOnly
            };
            self.available(id, operation)?;
            (relocation, Change::Settings)
        };
        if let Some(text) = update.as_ref().and_then(Update::standards) {
            parameters::standards(&mut message["params"], text)?;
            is_changed = true;
        }
        if let Some(update) = update {
            self.pending
                .insert(request, Pending::Update { update, change });
        } else if matches!(change, Change::Turn) {
            self.pending.insert(request, Pending::Turn(id));
        }
        Ok(if is_changed {
            Delivery::Replace(message)
        } else {
            Delivery::Pass
        })
    }

    /// Whether a request Codex has yet to answer, TJ's own or a turn, is bringing the thread `id`
    /// its changed standards.
    fn is_bringing_standards(&self, id: Uuid) -> bool {
        self.pending.values().any(|pending| match pending {
            Pending::Delivery { update, .. } => {
                update.as_ref().is_some_and(|update| update.thread() == id)
            }
            Pending::Update { update, .. } => update.thread() == id && update.standards().is_some(),
            _ => false,
        })
    }

    /// Hold `msg` until Codex answers the request that brings its thread the changed standards. Any
    /// turn it starts then runs on them, and brings them itself when Codex refused that request.
    fn awaits_delivery(&mut self, msg: &Value) -> bool {
        let Ok(on) = result_object::<parameters::Subscription>(&msg["params"]) else {
            return false;
        };
        let held = self.pending.values_mut().find_map(|pending| match pending {
            Pending::Delivery {
                update: Some(update),
                held,
            } if update.thread() == on.thread_id => Some(held),
            _ => None,
        });
        let Some(held) = held else {
            return false;
        };
        let starts_turn = matches!(
            Request::read(msg),
            Ok(Request::Turn { .. } | Request::Queue { .. })
        );
        // What follows a held message stays behind it.
        let is_held = starts_turn || !held.is_empty();
        if is_held {
            held.push(msg.clone());
        }
        is_held
    }

    /// Give the thread `id` its changed standards again. Codex compacted it, which drops them and
    /// puts back those it loaded the thread with.
    fn compacted(&mut self, id: Uuid) {
        // Until Codex answers, its history may hold either, so the record stays cleared.
        if self.is_bringing_standards(id) {
            return;
        }
        if let Some(loaded) = self.loaded.get(&id) {
            if let Err(error) = self.threads.compacted(id, loaded.standards()) {
                eprintln!(
                    "tj: recording this chat's standards: {}",
                    error.display_full()
                );
            }
            self.deliver(id);
        }
    }

    /// Give the running thread `id` its standards when they changed and no turn is bringing them.
    /// Codex starts a queued message by itself, so no request of the app carries them to it.
    // WORKAROUND(Codex 0.172.0, https://github.com/openai/codex/issues/19045): a loaded thread
    // keeps its old developer instructions, whatever a resume gives it, and a compaction puts them
    // back. Remove, with `is_bringing_standards`, `awaits_delivery`, `compacted`,
    // `Pending::Delivery`, `Loaded::standards`, the same in `Threads` and `Chat`,
    // `Threads::close_running`, `Chat::closing`, and the refusal to queue a message that awaits
    // standards, when a message queued before a resume runs with the developer instructions the
    // resume named, before and after a compaction.
    fn deliver(&mut self, id: Uuid) {
        if self.is_bringing_standards(id) {
            return;
        }
        // The thread's next turn brings them otherwise.
        let update = match self.threads.deliver(id) {
            Ok(Some(update)) => update,
            Ok(None) => return,
            Err(error) => return eprintln!("tj: giving Codex this chat's standards: {error}"),
        };
        let request = Uuid::new_v4().to_string();
        let text = parameters::replacing(update.standards().unwrap_or_default());
        self.deliveries
            .push_back(parameters::inject(&request, id, &text));
        self.pending.insert(
            RequestId::Text(request),
            Pending::Delivery {
                update: Some(update),
                held: Vec::new(),
            },
        );
    }

    fn answer(&mut self, pending: Pending<'a>, result: &Value) -> Result<()> {
        match pending {
            Pending::Open {
                params,
                opening,
                access,
                host,
            } => {
                let thread = result_object::<Thread>(&result["thread"]);
                let id = thread.as_ref().ok().map(|thread| thread.id);
                let is_running = thread
                    .as_ref()
                    .is_ok_and(|thread| matches!(thread.status, Some(Status::Active)));
                let is_begun = !params["threadId"].is_null();
                let reply = thread.map(|thread| (thread.id, thread.cwd));
                self.threads.opened(*opening, reply, host, access)?;
                if let Some(id) = id {
                    // A thread Codex had loaded already keeps the standards it has.
                    let standards = match self.loaded.get(&id) {
                        Some(loaded) => loaded.standards(),
                        None => self.threads.standards(id),
                    };
                    let standards = standards.map(str::to_owned);
                    self.loaded
                        .insert(id, Loaded::new(params, standards, is_begun, is_running));
                }
                // A queued message starts as soon as the turn that runs now ends.
                if let Some(id) = id
                    && is_running
                {
                    self.deliver(id);
                }
            }
            Pending::Update { update, change } => {
                self.threads.confirm(update, change.confirm(result))?;
            }
            Pending::Delivery { .. } | Pending::Turn(_) | Pending::Unload(_) => {}
            Pending::RetiredTurn => Change::Turn.confirm(result)?,
            Pending::Close(id) => match SubscriptionStatus::deserialize(&result["status"])? {
                SubscriptionStatus::Unsubscribed
                | SubscriptionStatus::NotSubscribed
                | SubscriptionStatus::NotLoaded => self.closed(id),
            },
        }
        Ok(())
    }

    /// End TJ's side of a thread Codex closed.
    fn closed(&mut self, id: Uuid) {
        // Keep the request ID reserved until its reply arrives, but never
        // credit a reopened chat with the closed chat's standards.
        for pending in self.pending.values_mut() {
            if let Pending::Delivery { update, held } = pending
                && update.as_ref().is_some_and(|update| update.thread() == id)
            {
                *update = None;
                self.released.extend(held.drain(..));
            }
            if let Pending::Update { update, .. } = pending
                && update.thread() == id
                && update.only_standards()
            {
                *pending = Pending::RetiredTurn;
            }
        }
        let goes_on = self.is_running(id) || self.is_starting(id);
        match self.loaded.get(&id) {
            Some(loaded) if goes_on => self.threads.close_running(id, loaded.standards()),
            _ => self.threads.close(id),
        }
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
        let turn = Change::Turn;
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
