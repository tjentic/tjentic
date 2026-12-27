//! Route app-server replies by request ID and keep each conversation independent.
use super::Refusal;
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
            stream::{Delivery, Handler},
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
    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let Ok(mut msg) = message else {
            return refuse(&Value::Null, "unreadable Codex request");
        };
        match self.request(&mut msg) {
            Ok(true) => Ok(Delivery::Replace(msg)),
            Ok(false) => Ok(Delivery::Pass),
            Err(error) => refuse(&msg["id"], &error.to_string()),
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

pub(super) struct Threads<'a> {
    relay: &'a Relay,
    folder: PathBuf,
    empty: &'a Path,
    chats: HashMap<Uuid, Running<'a>>,
    pending: HashMap<String, Pending<'a>>,
}
fn thread(params: &Value) -> Result<Uuid> {
    Ok(params["threadId"]
        .as_str()
        .ok_or("missing threadId")?
        .parse()?)
}
impl<'a> Threads<'a> {
    pub(super) fn new(relay: &'a Relay, folder: PathBuf, empty: &'a Path) -> Self {
        Self {
            relay,
            folder,
            empty,
            chats: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    fn saved(&self, id: Uuid) -> Result<PathBuf> {
        if let Some(running) = self.chats.get(&id) {
            return Ok(running.chat.cwd.clone());
        }
        let mut command = Program::find()?.command();
        command.current_dir(self.empty);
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

    fn request(&mut self, msg: &mut Value) -> Result<bool> {
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) else {
            if msg.get("result").is_some() || msg.get("error").is_some() {
                return Ok(false);
            }
            return Err("missing Codex method".into());
        };
        let request = msg["id"].to_string();
        if self.pending.contains_key(&request) {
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
            return Ok(false);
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
        if (turn || matches!(method.as_str(), "thread/resume" | "thread/unsubscribe"))
            && let id = thread(params)?
            && self.pending.values().any(|pending| pending.changes(id))
        {
            return Err("wait for Codex to answer the pending request for this thread".into());
        }
        if opening || turn {
            for (key, value) in params.as_object().ok_or("invalid Codex parameters")? {
                if key != "cwd" {
                    check_paths(value, self.relay)?;
                }
            }
            if !params["cwds"].is_null() {
                check_paths(&json!({"cwds":params["cwds"]}), self.relay)?;
            }
        }
        if opening {
            let original = if method == "thread/start" {
                None
            } else {
                Some(thread(params)?)
            };
            let resume = original.filter(|_| method == "thread/resume");
            let folder = if params["cwd"].is_null() {
                match original {
                    Some(id) => self.saved(id)?,
                    None => self.folder.clone(),
                }
            } else {
                PathBuf::from(params["cwd"].as_str().ok_or("cwd must be a path")?)
            };
            params["cwd"] = json!(folder);
            let chat = Chat::prepare(self.relay, &folder, resume, original)?;
            // Preparation returns only the destination. Check the parents we
            // will remember before forwarding the app's original path.
            let admitted = ResolvedFolder::new(&folder)?;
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
            return Ok(true);
        }
        if turn {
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
            return Ok(standards);
        } else if method == "thread/unsubscribe" {
            self.pending
                .insert(request, Pending::Close(thread(params)?));
        } else {
            check_paths(params, self.relay)?;
        }
        Ok(false)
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

fn check_paths(value: &Value, relay: &Relay) -> Result<()> {
    match value {
        Value::Object(object) => {
            for (k, v) in object {
                if k == "cwd" && !v.is_null() {
                    relay
                        .trust
                        .require(Path::new(v.as_str().ok_or("invalid cwd")?))?;
                } else if k == "cwds" && !v.is_null() {
                    for path in v.as_array().ok_or("invalid cwds")? {
                        relay
                            .trust
                            .require(Path::new(path.as_str().ok_or("invalid cwd")?))?;
                    }
                } else {
                    check_paths(v, relay)?;
                }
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
