//! The app-server protocol. Messages are correlated by request ID, never by arrival order.
use super::{
    Program,
    driver::Driver,
    server::Server,
    settings::{self, Loading},
    wire::{Call, Resumed},
};
use crate::{
    agents::{
        relay::{self, Chat, Event, Pipes, Protocol, Relay, Result, Settings},
        trust::ResolvedFolder,
    },
    app,
    domain::{plugin::replica::Place, session::Start},
    folders::Folders,
    update::program,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::ExitCode,
};
use uuid::Uuid;

pub(in crate::agents) struct App;

#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error("TJ needs codex app-server on stdio:// for an app. Use tj codex for a terminal")]
    Arguments,
    #[error("missing or duplicate Codex request ID")]
    RequestId,
    #[error("missing Codex request parameters")]
    Parameters,
    #[error("open this thread through TJ before starting a turn")]
    Unbound,
    #[error("Codex resumed another conversation")]
    OtherThread,
    #[error("Codex opened another folder")]
    OtherFolder,
}

impl Protocol for App {
    fn place(&self, folders: &Folders) -> Result<Place> {
        Ok(Place::Codex(folders.codex()?.into()))
    }
    fn settings(&self, start: &Start, _: &Folders) -> Result<Settings> {
        let mut command = Program::find()?.command();
        let initial = Loading::new(start.folder.clone(), &start.plugins, &BTreeMap::new());
        command
            .current_dir(&start.scratch)
            .args(settings::arguments(&initial.settings()?));
        let mut server = Server::start(command, env!("CARGO_PKG_VERSION"))?;
        let (loading, instructions, skills) = Driver::project(start, &mut server)?;
        server.close();
        let tools = settings::tools(&program::installed()?, true)?;
        let mut config = json!({});
        for (key, value) in loading.settings()?.into_iter().chain(tools) {
            config[key] = serde_json::to_value(value)?;
        }
        Ok(Settings {
            instructions,
            standards: Some(skills.to_string()),
            config,
            ..Settings::default()
        })
    }
    fn run(&self, relay: &Relay, mut args: Vec<String>) -> Result<ExitCode> {
        let mut command = Program::find()?.command();
        let mut folder = relay.folder.clone();
        let mut sub = None;
        let mut listen = None;
        let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
        let mut i = 0;
        while i < end {
            let arg = &args[i];
            match arg.as_str() {
                "--cd" | "-C" | "--listen" | "-c" | "--config" | "--enable" | "--disable"
                | "-m" | "--model" | "-p" | "--profile" => {
                    let value = args.get(i + 1).ok_or("missing Codex option value")?;
                    match arg.as_str() {
                        "--cd" | "-C" => folder = PathBuf::from(value),
                        "--listen" => listen = Some(value.clone()),
                        _ => {}
                    }
                    i += 1;
                }
                _ if arg.starts_with("--cd=") => folder = PathBuf::from(&arg[5..]),
                _ if arg.starts_with("-C") => {
                    folder = PathBuf::from(arg[2..].trim_start_matches('='));
                }
                _ if arg.starts_with("--listen=") => listen = Some(arg[9..].to_owned()),
                _ if !arg.starts_with('-') && sub.is_none() => sub = Some(arg.clone()),
                _ => {}
            }
            i += 1;
        }
        let has = |s: &str| args[..end].iter().any(|a| a == s);
        let exec = matches!(sub.as_deref(), Some("exec" | "e"));
        if ["--help", "-h", "--version", "-V"].iter().any(|a| has(a))
            || matches!(
                sub.as_deref(),
                Some("login" | "logout" | "completion" | "features" | "mcp" | "plugin" | "debug")
            )
            || (exec && !has("resume"))
        {
            let empty = relay.one_off(&folder)?;
            if let Some(dir) = &empty {
                if exec && !has("--skip-git-repo-check") {
                    args.insert(end, "--skip-git-repo-check".into());
                }
                replace_cd(&mut args[..end], dir.path());
            }
            command.args(args);
            return Relay::pass(
                command,
                empty
                    .as_ref()
                    .map_or(folder.as_path(), tempfile::TempDir::path),
            );
        }
        if sub.as_deref() != Some("app-server")
            || listen.as_deref().is_some_and(|s| s != "stdio://")
        {
            return Err(Refusal::Arguments.into());
        }
        let empty = relay.empty()?;
        replace_cd(&mut args[..end], empty.path());
        command.args(args).current_dir(empty.path());
        std::thread::scope(|scope| {
            let (submit, jobs) = std::sync::mpsc::sync_channel::<Opening>(64);
            let (done, ready) = std::sync::mpsc::channel();
            let empty = empty.path();
            scope.spawn(move || {
                for mut job in jobs {
                    let chat = job.prepare(relay, empty);
                    if done.send((job, chat)).is_err() {
                        break;
                    }
                }
            });
            let mut threads = Threads {
                submit,
                ready,
                preparing: HashMap::new(),
                relay,
                folder,

                chats: HashMap::new(),
                pending: HashMap::new(),
            };
            let mut pipes = Pipes::start(command)?;
            loop {
                if let Some(message) = threads.prepared()? {
                    pipes.message(&message)?;
                }
                match pipes.receive(
                    Some(std::time::Duration::from_secs(10)),
                    !threads.preparing.is_empty(),
                )? {
                    Event::App(bytes) => {
                        let Ok(mut msg) = serde_json::from_slice::<Value>(&bytes) else {
                            refuse(&Value::Null, "unreadable Codex request")?;
                            continue;
                        };
                        match threads.request(&mut msg) {
                            Ok(Forward::Edited) => pipes.message(&msg)?,
                            Ok(Forward::Deferred) => {}
                            Ok(Forward::Original) => pipes.send(&bytes)?,
                            Err(error) => refuse(&msg["id"], &error.to_string())?,
                        }
                    }
                    Event::Agent(bytes) => {
                        if let Ok(msg) = serde_json::from_slice::<Value>(&bytes)
                            && msg.get("method").is_none()
                            && msg.get("id").is_some()
                            && let Err(error) = threads.answer(&msg)
                        {
                            refuse(&msg["id"], &error.to_string())?;
                            continue;
                        }
                        relay::output(&bytes)?;
                    }
                    Event::Tick => {}
                    Event::Closed | Event::Exited => return pipes.finish(),
                    Event::Failed(error) => return Err(error.into()),
                }
            }
        })
    }
}

fn replace_cd(args: &mut [String], folder: &Path) {
    let mut next = false;
    for arg in args {
        if next {
            *arg = folder.to_string_lossy().into_owned();
            next = false;
        } else if arg == "--cd" || arg == "-C" {
            next = true;
        } else if arg.starts_with("--cd=") || arg.starts_with("-C") {
            *arg = format!("--cd={}", folder.display());
        }
    }
}
fn refuse(id: &Value, why: &str) -> Result<()> {
    relay::reply(&json!({"id":id,"error":{"code":-32602,"message":why}}))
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

enum Forward {
    Original,
    Edited,
    Deferred,
}

struct Running<'a> {
    chat: Chat<'a>,
    admitted: ResolvedFolder,
    access: Option<app::Listener>,
    first: bool,
    new_chat: bool,
}

enum Pending<'a> {
    Open {
        chat: Box<Chat<'a>>,
        admitted: ResolvedFolder,
        resume: Option<Uuid>,
        new_chat: bool,
        access: Option<app::Access>,
        host: Option<String>,
    },
    Update {
        thread: Uuid,
        folder: Option<ResolvedFolder>,
        standards: bool,
        first: bool,
        reservation: Option<relay::Reservation>,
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
            } => *thread == id && (*first || folder.is_some()),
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
        relay.prepare(folder, self.resume, self.original)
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

struct Threads<'a> {
    submit: std::sync::mpsc::SyncSender<Opening>,
    ready: std::sync::mpsc::Receiver<(Opening, Result<Chat<'a>>)>,
    preparing: HashMap<String, Option<Uuid>>,
    relay: &'a Relay,
    folder: PathBuf,
    chats: HashMap<Uuid, Running<'a>>,
    pending: HashMap<String, Pending<'a>>,
}
fn thread(params: &Value) -> Result<Uuid> {
    Ok(params["threadId"]
        .as_str()
        .ok_or("missing threadId")?
        .parse()?)
}
impl Threads<'_> {
    fn request(&mut self, msg: &mut Value) -> Result<Forward> {
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) else {
            if msg.get("result").is_some() || msg.get("error").is_some() {
                return Ok(Forward::Original);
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
            return Ok(Forward::Original);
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
            for (key, value) in params.as_object().ok_or("invalid Codex parameters")? {
                if key != "cwd" {
                    check_field(key, value, self.relay)?;
                }
            }
        }
        if opening {
            check_overrides(&params["config"], self.relay)?;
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

            let job = Opening {
                message: msg.clone(),
                folder,
                resume,
                original,
            };
            self.submit
                .try_send(job)
                .map_err(|_| "Codex preparation queue unavailable")?;
            self.preparing.insert(request, original);
            return Ok(Forward::Deferred);
        }
        if turn {
            let id = thread(params)?;
            let running = self.chats.get(&id).ok_or(Refusal::Unbound)?;
            let moved = running.changed_folder(&params["cwd"], self.relay)?;
            if moved
                .as_ref()
                .is_some_and(|folder| folder.destination != running.chat.cwd)
                && running.first
                && method == "turn/start"
                && params["input"].as_array().is_some_and(|items| {
                    items.iter().any(|item| {
                        item["text"]
                            .as_str()
                            .is_some_and(|text| relay::handoff(text).is_some())
                    })
                })
            {
                return Err("open the handoff in its intended folder".into());
            }
            // Codex only rebuilds developerInstructions at compaction. Until then,
            // give it the changed text once, alongside the app's own context.
            let mut standards = false;
            if method == "turn/start"
                && let Some(text) = running.chat.changed_standards()
            {
                let context = &mut params["additionalContext"];
                if context.is_null() {
                    *context = json!({});
                }
                let context = context
                    .as_object_mut()
                    .ok_or("invalid Codex additionalContext")?;
                let mut key = String::from("tj-conventions");
                while context.contains_key(&key) {
                    key.push('-');
                }
                let update =
                    format!("These project standards replace the previous TJ standards.\n{text}");
                context.insert(key, json!({"kind":"application", "value":update}));
                standards = true;
            }
            let first = method == "turn/start" && running.first;
            let mut reservation = None;
            if first
                && let Some(text) = params["input"]
                    .as_array()
                    .and_then(|a| a.iter().find_map(|s| s["text"].as_str()))
            {
                reservation = running.chat.reserve(text, running.new_chat)?;
            }
            if first || moved.is_some() || standards {
                self.pending.insert(
                    request,
                    Pending::Update {
                        thread: id,
                        folder: moved,
                        standards,
                        first,
                        reservation,
                    },
                );
            }
            return Ok(if standards {
                Forward::Edited
            } else {
                Forward::Original
            });
        } else if method == "thread/unsubscribe" {
            self.pending
                .insert(request, Pending::Close(thread(params)?));
        } else {
            check_paths(params, self.relay)?;
        }
        Ok(Forward::Original)
    }

    fn prepared(&mut self) -> Result<Option<Value>> {
        use std::sync::mpsc::TryRecvError;
        let (mut job, result) = match self.ready.try_recv() {
            Ok(pair) => pair,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => {
                return Err("Codex preparation worker stopped".into());
            }
        };
        let request = job.message["id"].to_string();
        self.preparing.remove(&request);
        let finish = || -> Result<()> {
            let chat = result?;
            let Opening {
                ref mut message,
                folder,
                resume,
                original,
            } = job;
            let params = &mut message["params"];
            // Preparation returns only the destination. Check the parents we
            // will remember before forwarding the app's original path.
            let admitted = ResolvedFolder::new(folder.as_deref().ok_or(Refusal::OtherFolder)?)?;
            if admitted.destination != chat.cwd {
                return Err(Refusal::OtherFolder.into());
            }
            self.relay.trust.require_resolved(&admitted)?;
            let config = &mut params["config"];
            if config.is_null() {
                *config = json!({});
            }
            if !config.is_object() {
                return Err("Codex config must be an object".into());
            }
            app_plugins(config);
            let (access, host) = app::configure(config)?;
            for (k, v) in chat
                .settings
                .config
                .as_object()
                .ok_or("invalid TJ configuration")?
            {
                if k == "plugins" || k == "projects" || k == "hooks" {
                    json_patch::merge(&mut config[k], v);
                } else {
                    config[k] = v.clone();
                }
            }
            let own = match &params["developerInstructions"] {
                Value::Null => "",
                Value::String(text) => text.as_str(),
                _ => return Err("Codex developerInstructions must be text".into()),
            };
            params["developerInstructions"] = json!(
                [own, &chat.settings.instructions]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            );
            // An opening can wait behind another download. Recheck all
            // directories in the final, normalized request before forwarding.
            check_overrides(&params["config"], self.relay)?;
            check_paths(params, self.relay)?;
            self.pending.insert(
                request,
                Pending::Open {
                    chat: Box::new(chat),
                    admitted,
                    resume,
                    new_chat: original.is_none(),
                    access,
                    host,
                },
            );
            Ok(())
        };
        if let Err(error) = finish() {
            refuse(&job.message["id"], &error.to_string())?;
            return Ok(None);
        }
        Ok(Some(job.message))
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
                new_chat,
                access,
                host,
            } => {
                // Once Codex acknowledges a resume the previous binding is
                // stale. Restore it only after the new placement is recorded.
                let previous = resume.and_then(|id| self.chats.remove(&id));
                let chat = *chat;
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
                    running.chat.refresh(chat, host)?;
                    running.admitted = admitted;
                    if access.is_some() {
                        running.access.take();
                        running.access = app::listen(running.chat.id, access)?;
                    }
                    running
                } else {
                    if self.chats.contains_key(&id) {
                        return Err("Codex returned an existing conversation".into());
                    }
                    chat.bind(id, host)?;
                    let listener = app::listen(chat.id, access)?;
                    Running {
                        chat,
                        admitted,
                        access: listener,
                        first: true,
                        new_chat,
                    }
                };
                self.chats.insert(id, running);
            }
            Pending::Update {
                thread,
                folder,
                standards,
                first,
                reservation,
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
                    if first {
                        let turn = &msg["result"]["turn"];
                        if turn["id"].as_str().is_none_or(str::is_empty)
                            || turn["status"] != "inProgress"
                        {
                            return Err("Codex did not start the first turn".into());
                        }
                        if let Some(reservation) = reservation {
                            running.chat.accept(&reservation)?;
                        }
                        running.first = false;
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

fn app_plugins(config: &mut Value) {
    if let Some(table) = config.as_object_mut() {
        if let Some(plugins) = table.get_mut("plugins") {
            relay::app_plugins(plugins);
        }
        // Codex also accepts dotted overrides alongside whole tables.
        table.retain(|key, _| {
            let Some(name) = key.strip_prefix("plugins.") else {
                return true;
            };
            let identity = name.strip_suffix(".enabled").unwrap_or(name);
            !relay::managed(identity.trim_matches(['"', '\'']))
        });
    }
}

// Only a thread opening carries Codex overrides. In that table the
// server name and environment keys are arbitrary, including "cwd".
fn check_overrides(config: &Value, relay: &Relay) -> Result<()> {
    if let Some(fields) = config.as_object() {
        for (name, value) in fields {
            if let Some((_, field @ ("cwd" | "cwds"))) = name
                .strip_prefix("mcp_servers.")
                .and_then(|path| path.split_once('.'))
            {
                check_field(field, value, relay)?;
            }
        }
    }
    Ok(())
}

fn check_field(key: &str, value: &Value, relay: &Relay) -> Result<()> {
    if value.is_null() {
        return Ok(());
    }
    match key {
        "cwd" => {
            relay
                .trust
                .require(Path::new(value.as_str().ok_or("invalid cwd")?))?;
        }
        "cwds" => {
            for path in value.as_array().ok_or("invalid cwds")? {
                relay
                    .trust
                    .require(Path::new(path.as_str().ok_or("invalid cwd")?))?;
            }
        }
        _ => check_paths(value, relay)?,
    }
    Ok(())
}

fn check_paths(value: &Value, relay: &Relay) -> Result<()> {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                check_field(key, value, relay)?;
            }
        }
        Value::Array(values) => {
            for v in values {
                check_paths(v, relay)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unrelated_app_plugin_overrides_survive() {
        let mut config = json!({
            "plugins": {
                "other@tommystandards":{"enabled":true},
                "old@tjentic-rust":{"enabled":true},
                "other@tj-0123456789abcdef-0000000007":{"enabled":true},
                "extra@elsewhere":{"enabled":true}
            },
            "plugins.other@tommystandards.enabled":true,
            "plugins.\"old@tjentic\".enabled":true,
            "plugins.extra@elsewhere.enabled":true,
            "features.plugins":true
        });
        app_plugins(&mut config);
        assert_eq!(
            config,
            json!({
                "plugins":{"extra@elsewhere":{"enabled":true}},
                "plugins.extra@elsewhere.enabled":true,
                "features.plugins":true
            })
        );
    }
}
