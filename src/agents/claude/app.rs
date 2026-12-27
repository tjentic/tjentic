//! Claude Code's single-conversation stream-json transport.
use super::{DISALLOWED, Driver};
use crate::{
    agents::relay::{
        self, Chat, FirstTurn, Protocol, Relay, Result, Settings,
        stream::{self, Delivery, Handler},
    },
    app,
    domain::{plugin::replica::Place, session::Start},
    folders::Folders,
    update::program,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
    process::{Command, ExitCode},
};
use uuid::Uuid;

pub(in crate::agents) struct App;

#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error(
        "Claude needs stream-json input and either --session-id or --resume, without --continue or --fork-session"
    )]
    Arguments,
    #[error("Claude needs a conversation UUID")]
    Id(#[from] uuid::Error),
}

fn value<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(i, a)| {
        if a == key {
            args.get(i + 1).map(String::as_str)
        } else {
            a.strip_prefix(key)?.strip_prefix('=')
        }
    })
}

fn conversation(args: &[String]) -> std::result::Result<Option<(Uuid, bool)>, Refusal> {
    let has = |key: &str| {
        args.iter()
            .any(|a| a == key || a.strip_prefix(key).is_some_and(|s| s.starts_with('=')))
    };
    if [
        "--no-session-persistence",
        "--version",
        "-v",
        "--help",
        "-h",
    ]
    .iter()
    .any(|f| has(f))
        || args.first().is_some_and(|s| {
            matches!(
                s.as_str(),
                "auth"
                    | "doctor"
                    | "update"
                    | "install"
                    | "mcp"
                    | "plugin"
                    | "agents"
                    | "setup-token"
            )
        })
    {
        return Ok(None);
    }
    let stream = value(args, "--input-format") == Some("stream-json");
    let resume = value(args, "--resume").or_else(|| value(args, "-r"));
    let fresh = value(args, "--session-id");
    let other = has("--fork-session") || has("--continue") || has("-c");
    if (has("-p") || has("--print"))
        && !stream
        && !other
        && !has("--resume")
        && !has("-r")
        && !has("--session-id")
    {
        return Ok(None);
    }
    if !stream || other || (resume.is_some() == fresh.is_some()) {
        return Err(Refusal::Arguments);
    }
    let id = resume.or(fresh).ok_or(Refusal::Arguments)?.parse()?;
    Ok(Some((id, resume.is_some())))
}

impl Protocol for App {
    fn place(&self, _: &Folders) -> Result<Place> {
        Ok(Place::Own)
    }
    fn settings(&self, start: &Start, folders: &Folders) -> Result<Settings> {
        let driver = Driver::locate(&program::installed()?, folders.claude()?, folders.cache()?)?;
        let (body, listing) = driver.skills(start)?;
        let mut arguments = vec!["--system-prompt-snapshot".into(), "off".into()];
        arguments.extend(DISALLOWED.map(String::from));
        if !body.is_empty() {
            let file = start.scratch.join("subagents.md");
            fs::write(&file, &body)?;
            arguments.extend([
                "--append-subagent-system-prompt-file".into(),
                file.to_string_lossy().into_owned(),
            ]);
        }
        for copy in &start.plugins {
            arguments.extend([
                "--plugin-dir".into(),
                copy.folder().to_string_lossy().into_owned(),
            ]);
        }
        let mut tools = driver.tools();
        tools["mcpServers"]["tj"]["args"] = json!(["mcp", "--app"]);
        arguments.extend(["--mcp-config".into(), tools.to_string()]);
        Ok(Settings {
            standards: None,
            instructions: Driver::instructions(start, &body),
            arguments,
            config: driver.settings(start, listing)?,
        })
    }

    fn run(&self, relay: &Relay, mut args: Vec<String>) -> Result<ExitCode> {
        // The VS Code extension passes the agent executable as its first argument.
        if args
            .first()
            .is_some_and(|a| Path::new(a).file_stem().is_some_and(|s| s == "claude"))
        {
            args.remove(0);
        }
        let mut command = Command::new(which::which("claude")?);
        let Some((id, resume)) = conversation(&args)? else {
            let empty = relay.one_off(&relay.folder)?;
            command.args(args);
            return Relay::pass(
                command,
                empty
                    .as_ref()
                    .map_or(&relay.folder, tempfile::TempDir::path),
            );
        };
        let mut chat = match relay.prepare(&relay.folder, resume.then_some(id), None) {
            Ok(chat) => chat,
            Err(error) => return refused_start(id, &error.to_string()),
        };
        let mut init = vec![];
        let mut settings = json!({});
        let mut access = None;
        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            let (flag, inline) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(k, v)| (k, Some(v.to_owned())));
            let mut take = || {
                inline
                    .clone()
                    .or_else(|| iter.next())
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match flag {
                "--append-system-prompt" => init.push(take()?),
                "--append-system-prompt-file" => init.push(fs::read_to_string(take()?)?),
                "--system-prompt-snapshot" => {
                    take()?;
                }
                "--settings" => {
                    let raw = take()?;
                    let raw = if raw.trim_start().starts_with('{') {
                        raw
                    } else {
                        fs::read_to_string(raw)?
                    };
                    merge(&mut settings, &serde_json::from_str(&raw)?);
                }
                "--mcp-config" => {
                    let config = take()?;
                    if let Ok(value) = serde_json::from_str::<Value>(&config)
                        .or_else(|_| serde_json::from_slice(&fs::read(&config).unwrap_or_default()))
                    {
                        access = app::access(&value["mcpServers"]).or(access);
                    }
                    command.args(["--mcp-config", &config]);
                }
                _ => {
                    command.arg(arg);
                }
            }
        }
        overlay(&mut settings, &chat.settings.config);
        command
            .args(&chat.settings.arguments)
            .arg("--settings")
            .arg(settings.to_string());
        command.args(app::denied_tools());
        chat.bind(id, None, access)?;
        stream::run(
            command,
            Conversation {
                id,
                chat,
                init: Some(init),
                own: Uuid::new_v4().to_string(),
                pending: None,
            },
        )
    }
}

struct Conversation<'a> {
    id: Uuid,
    chat: Chat<'a>,
    init: Option<Vec<String>>,
    own: String,
    pending: Option<FirstTurn>,
}

impl Handler for Conversation<'_> {
    fn agent(&mut self, msg: &Value) -> Result<Delivery> {
        if msg["type"] == "control_response" && msg["response"]["request_id"] == self.own {
            if msg["response"]["subtype"] == "error" {
                return refusal(self.id, "Claude refused TJ's initialization").map(Delivery::Stop);
            }
            return Ok(Delivery::Consumed);
        }
        if self.pending.is_some()
            && let Some(accepted) = acknowledged(msg, self.id)
        {
            // A refusal releases the reservation and permits another first turn.
            let turn = self.pending.take();
            if accepted && let Some(turn) = turn {
                self.chat.started(turn)?;
            }
        }
        Ok(Delivery::Pass)
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let mut msg = message?;
        let mut delivery = Delivery::Pass;
        if let Some(mut init) = self.init.take() {
            let initialize =
                msg["type"] == "control_request" && msg["request"]["subtype"] == "initialize";
            if initialize && let Some(prompt) = msg["request"]["appendSystemPrompt"].as_str() {
                init.push(prompt.to_owned());
            }
            init.push(self.chat.settings.instructions.clone());
            let text = init.join("\n\n");
            if initialize {
                msg["request"]["appendSystemPrompt"] = json!(text);
                return Ok(Delivery::Replace(msg));
            }
            delivery = Delivery::Prepend(json!({
                "type":"control_request", "request_id":self.own,
                "request":{"subtype":"initialize","appendSystemPrompt":text}
            }));
        }
        if msg["type"] == "control_request" && msg["request"]["subtype"] == "mcp_set_servers" {
            // The SDK can send (and replace) servers after initialization.
            self.chat.listen(app::access(&msg["request"]["servers"]))?;
        }
        if msg["type"] == "user" {
            if self.pending.is_some() {
                return refusal(self.id, "wait for Claude to start the handoff")
                    .map(Delivery::Stop);
            }
            let body = &msg["message"]["content"];
            let text = body.as_str().or_else(|| body[0]["text"].as_str());
            match self.chat.first_turn(text) {
                Ok(Some(turn)) if turn.has_handoff() => self.pending = Some(turn),
                // Ordinary stream input has no request ID or start reply.
                Ok(Some(turn)) => self.chat.started(turn)?,
                Ok(None) => {}
                Err(error) => return refusal(self.id, &error.to_string()).map(Delivery::Stop),
            }
        }
        Ok(delivery)
    }
}

// Initialization and tool traffic can precede the user message. Only a
// response from this conversation acknowledges its turn.
fn acknowledged(msg: &Value, id: Uuid) -> Option<bool> {
    if msg["session_id"] != id.to_string() || !msg["parent_tool_use_id"].is_null() {
        return None;
    }
    match msg["type"].as_str()? {
        "assistant" if msg["message"]["role"] == "assistant" => Some(msg["error"].is_null()),
        "result" => Some(msg["subtype"] == "success" && msg["is_error"] == false),
        _ => None,
    }
}

fn overlay(settings: &mut Value, selected: &Value) {
    if let Some(plugins) = settings.get_mut("enabledPlugins") {
        relay::app_plugins(plugins);
    }
    merge(settings, selected);
}

fn merge(target: &mut Value, source: &Value) {
    match (target, source) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                merge(a.entry(k).or_insert(Value::Null), v);
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for v in b {
                if !a.contains(v) {
                    a.push(v.clone());
                }
            }
        }
        (target, source) => target.clone_from(source),
    }
}
/// The SDK retries a process that exits before the turn starts. Finish its
/// initialization locally, then answer the first user message with Claude's
/// error result. No client, plugin, hook or tool server has been started.
fn refused_start(id: Uuid, why: &str) -> Result<ExitCode> {
    for line in io::stdin().lock().lines() {
        let message: Value = serde_json::from_str(&line?)?;
        if message["type"] == "user" {
            break;
        }
        if message["type"] == "control_request" {
            let response = match message["request"]["subtype"].as_str() {
                Some("initialize") => json!({
                    "commands":[],"agents":[],"output_style":"default","available_output_styles":[],
                    "models":[],"account":{},"pid":std::process::id()
                }),
                Some("mcp_set_servers") => json!({"added":[],"removed":[],"errors":{}}),
                _ => json!({}),
            };
            relay::reply(&json!({"type":"control_response","response":{
                "subtype":"success","request_id":message["request_id"],"response":response
            }}))?;
        }
    }
    refusal(id, why)
}

fn refusal(id: Uuid, why: &str) -> Result<ExitCode> {
    relay::reply(&json!({
        "type":"result","subtype":"error_during_execution","is_error":true,
        "session_id":id,"uuid":Uuid::new_v4(),"duration_ms":0,"duration_api_ms":0,
        "num_turns":0,"total_cost_usd":0,"usage":{},"modelUsage":{},
        "permission_denials":[],"errors":[why],"result":why
    }))?;
    eprintln!("tj: {why}");
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_settings_cannot_add_an_unselected_standard() {
        let mut settings = json!({"enabledPlugins":{"extra@other":true, "old@tjentic":true, "other@tommystandards":true}, "theme":"dark"});
        overlay(
            &mut settings,
            &json!({"enabledPlugins":{"selected@tommystandards":false}}),
        );
        assert_eq!(
            settings,
            json!({"enabledPlugins":{"extra@other":true,"selected@tommystandards":false}, "theme":"dark"})
        );
    }

    #[test]
    fn only_a_reply_to_this_turn_can_accept_the_assignment() {
        let id = Uuid::new_v4();
        for msg in [
            json!({"type":"system","subtype":"init","session_id":id}),
            json!({"type":"assistant","message":{"role":"assistant"},"session_id":Uuid::new_v4()}),
            json!({"type":"assistant","message":{"role":"assistant"},"session_id":id,"parent_tool_use_id":"tool"}),
        ] {
            assert_eq!(acknowledged(&msg, id), None);
        }
        for (msg, accepted) in [
            (
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"session_id":id}),
                false,
            ),
            (
                json!({"type":"assistant","message":{"role":"assistant"},"error":"authentication_failed","session_id":id}),
                false,
            ),
            (
                json!({"type":"assistant","message":{"role":"assistant"},"session_id":id}),
                true,
            ),
            (
                json!({"type":"result","subtype":"success","is_error":false,"session_id":id}),
                true,
            ),
        ] {
            assert_eq!(acknowledged(&msg, id), Some(accepted));
        }
    }
}
