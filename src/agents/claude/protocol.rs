//! Claude Code's single-conversation stream-json transport.
mod conversation;

use self::conversation::Conversation;
use super::{DISALLOWED, Driver};
use crate::{
    agents::relay::{self, Protocol, Relay, Result, Settings, chat::Chat, stream},
    app,
    domain::{
        plugin::{Identity, replica::Place},
        session::Start,
        standards::Skills,
    },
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

pub(in crate::agents) struct StreamJson;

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

impl Protocol for StreamJson {
    fn program(&self) -> Result<Option<std::path::PathBuf>> {
        match which::which("claude") {
            Ok(path) => Ok(Some(path)),
            Err(which::Error::CannotFindBinaryPath) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn version<'a>(&self, line: &'a str) -> Option<&'a str> {
        line.strip_suffix(" (Claude Code)")
    }

    fn login(&self) -> &'static str {
        "claude auth login"
    }

    fn check_personal(
        &self,
        folders: &Folders,
        directory: &Path,
        personal: &[Identity],
        pinned: &Skills,
    ) -> Result<bool> {
        Driver::add_personal(folders.claude()?, directory, personal, &mut pinned.clone())?;
        Ok(true)
    }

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
        let mut chat = match Chat::prepare(relay, &relay.folder, resume.then_some(id), None) {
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
        stream::run(command, Conversation::new(id, chat, init))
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
    conversation::refusal(id, why)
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
}
