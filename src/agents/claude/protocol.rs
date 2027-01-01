//! Checks the launch folder and settings before connecting a Claude Code stream to an app.

mod conversation;

use self::conversation::Conversation;
use super::{DISALLOWED, Driver, SettingsFile, ours};
use crate::{
    agents::{
        mcp::Host,
        relay::{
            self, Protocol, Relay, Result, Settings, stream,
            threads::{Opening, Origin, Threads},
        },
        trust::Trust,
    },
    app,
    domain::{
        plugin::{Identity, Managed, replica::Place},
        session::Start,
        standards::{Skills, coverage::Covered},
    },
    folders::Folders,
    history::{Profiles, Query},
    update::program,
};
use display_full_error::DisplayFullErrorExt as _;
use serde::Deserialize;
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
    #[error("can't read the settings the app gave Claude in --settings")]
    Settings(#[source] serde_json::Error),
}

/// What each use of the option `key` gives it.
fn values<'a>(args: &'a [String], key: &str) -> impl Iterator<Item = &'a str> {
    args.iter().enumerate().filter_map(move |(i, a)| {
        if a == key {
            args.get(i + 1).map(String::as_str)
        } else {
            a.strip_prefix(key)?.strip_prefix('=')
        }
    })
}

fn value<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    values(args, key).next()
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

    fn keeps_unanswered(&self) -> bool {
        true
    }

    fn has_handoff(&self, folders: &Folders, thread: Uuid, transfer: Uuid) -> Result<bool> {
        let named = Query::parse(&transfer.to_string()).expect("an ID has text");
        Ok(Profiles::new(folders).claude()?.says(thread, &named)?)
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
        covered: &[Covered],
    ) -> Result<bool> {
        Driver::add_personal(
            folders.claude()?,
            directory,
            personal,
            &mut pinned.clone(),
            &mut covered.to_vec(),
        )?;
        Ok(true)
    }

    fn place(&self, _: &Folders) -> Result<Place> {
        Ok(Place::Own)
    }
    fn settings(&self, start: &Start, folders: &Folders) -> Result<Settings> {
        let driver = Driver::locate(&program::installed()?, folders.claude()?, folders.cache()?)?;
        let (body, covered, listing) = driver.skills(start)?;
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
        let tools = driver.tools(Host::App);
        arguments.extend(["--mcp-config".into(), tools.to_string()]);
        let mut config = driver.settings(start, listing)?;
        driver.add_hook(start, covered, &mut config)?;
        Ok(Settings {
            instructions: Driver::instructions(&Driver::hints(), start, &body),
            arguments,
            config,
            managed: (&start.managed).into(),
            ..Settings::default()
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
        let Some((id, resume)) = conversation(&args)? else {
            for flag in LOADS {
                for path in values(&args, flag) {
                    require(&relay.trust, flag, path)?;
                }
            }
            let empty = relay.one_off(&relay.folder)?;
            let mut command = Command::new(which::which("claude")?);
            command.args(args);
            return Relay::pass(
                command,
                empty
                    .as_ref()
                    .map_or(&relay.folder, tempfile::TempDir::path),
            );
        };
        let trust = &relay.trust;
        let open = move |point: Point| -> Result<_> {
            let origin = if resume || point == Point::LastTurn {
                Origin::Resume(id)
            } else {
                Origin::New
            };
            let opening = Opening::prepare(relay, &relay.folder, origin)?;
            let client = Client::new(trust, &args, point, &opening)?;
            Ok((opening, client))
        };
        let (opening, client) = match open(Point::Asked) {
            Ok(opened) => opened,
            Err(error) => return refused_start(id, &error.display_full().to_string()),
        };
        let mut threads = Threads::default();
        threads.opened(opening, Ok((id, relay.folder.clone())), None, client.access)?;
        let conversation = Conversation::new(
            id,
            trust,
            Box::new(open),
            threads,
            client.managed,
            client.instructions,
        );
        stream::run(relay, client.command, conversation)
    }
}

/// Where a Claude takes up a chat's conversation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Point {
    /// Where the app's arguments say, which may be its start.
    Asked,
    /// After the last turn that ran, whatever they say.
    LastTurn,
}

/// The options that name a turn of the conversation to go on from, each with a value.
const PLACES: [&str; 2] = ["--resume-session-at", "--resume-drops-turn"];

/// Has a Claude that resumes run the last turn again where that failed or was cut off.
const RUNS_AGAIN: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";

/// A Claude for an app's chat, ready to start.
struct Client {
    command: Command,
    /// What the app's arguments add to the system prompt, and what TJ does.
    instructions: (Vec<String>, String),
    managed: Managed,
    access: Option<app::Access>,
}

impl Client {
    /// The one that the app's `args` ask for, with the settings of `opening`, which takes up the
    /// conversation they name at `point`.
    fn new(trust: &Trust, args: &[String], point: Point, opening: &Opening<'_>) -> Result<Self> {
        let mut command = Command::new(which::which("claude")?);
        let goes_on = point == Point::LastTurn;
        if goes_on {
            command.env_remove(RUNS_AGAIN);
        }
        let mut init = vec![];
        let mut settings = json!({});
        let mut access = None;
        let mut roots = vec![];
        let mut iter = args.iter().cloned();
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
                "--session-id" if goes_on => {
                    command.args(["--resume", &take()?]);
                }
                _ if goes_on && PLACES.contains(&flag) => {
                    take()?;
                }
                _ if LOADS.contains(&flag) => {
                    let path = take()?;
                    require(trust, flag, &path)?;
                    command.args([flag, &path]);
                    if flag == CONFIG_ROOT {
                        let root = std::path::absolute(path)?;
                        // Its settings are those above the path and above where its links lead.
                        roots.extend(dunce::canonicalize(&root));
                        roots.push(root);
                    }
                }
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
                    let given = serde_json::from_str(&raw).map_err(Refusal::Settings)?;
                    merge(&mut settings, &given);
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
        let selected = opening.settings()?;
        let managed = Managed::from(&selected.managed);
        overlay(&mut settings, &selected.config, &managed);
        for root in roots {
            for file in SettingsFile::of_project(&root) {
                for identity in ours(&file.read()?, &managed) {
                    settings["enabledPlugins"][identity] = json!(false);
                }
            }
        }
        // Other programs can read a process's arguments, and settings can hold credentials.
        command
            .args(&selected.arguments)
            .arg("--settings")
            .arg(opening.keep("settings.json", &settings.to_string())?);
        command.args(denied_tools());
        Ok(Self {
            command,
            instructions: (init, selected.instructions.clone()),
            managed,
            access,
        })
    }
}

/// The folder whose settings, hooks and servers Claude reads in place of the chat's.
const CONFIG_ROOT: &str = "--project-config-root";

/// The options that name a folder Claude loads files from, besides the one it starts in.
const LOADS: [&str; 3] = [CONFIG_ROOT, "--plugin-dir", "--plugin-dir-no-mcp"];

/// Check that an app may have Claude load `path`, which it gave the option `flag` of [`LOADS`].
fn require(trust: &Trust, flag: &str, path: &str) -> Result<()> {
    if flag == CONFIG_ROOT {
        trust.require(&std::path::absolute(path)?)?;
        return Ok(());
    }
    require_plugin(trust, Path::new(path))
}

/// Check that an app may load the plugin at `plugin`, a folder or an archive.
fn require_plugin(trust: &Trust, plugin: &Path) -> Result<()> {
    let plugin = &std::path::absolute(plugin)?;
    // Claude passes over one that isn't there.
    if !plugin.exists() {
        return Ok(());
    }
    let folder = match plugin.parent() {
        Some(parent) if plugin.is_file() => parent,
        _ => plugin,
    };
    trust.require(folder)?;
    Ok(())
}

fn denied_tools() -> impl Iterator<Item = String> {
    app::SERVERS.into_iter().flat_map(|server| {
        app::restricted_tools().map(move |tool| format!("--disallowedTools=mcp__{server}__{tool}"))
    })
}

fn overlay(settings: &mut Value, selected: &Value, managed: &Managed) {
    if let Some(plugins) = settings.get_mut("enabledPlugins") {
        relay::app_plugins(plugins, managed);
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

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Input {
    ControlRequest {
        request_id: String,
        request: Control,
    },
    ControlCancelRequest {
        request_id: String,
    },
    User,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "subtype", rename_all = "snake_case")]
enum Control {
    Initialize {
        #[serde(rename = "appendSystemPrompt")]
        prompt: Option<String>,
    },
    McpSetServers {
        servers: Value,
    },
    ApplyFlagSettings {},
    SetModel {},
    SetPermissionMode {},
    SetMaxThinkingTokens {},
    McpToggle {},
    // These give a running process another folder, whose files TJ hasn't checked and whose
    // project can select other standards.
    SetCwd {},
    ClaimSession {},
    RegisterRepoRoot {},
    ReloadPlugins {
        #[serde(default)]
        add_plugins: Value,
    },
    CancelAsyncMessage {
        message_uuid: String,
    },
    Interrupt {
        #[serde(default)]
        cancel_queued: Value,
    },
    #[serde(other)]
    Other,
}

impl Control {
    /// Whether it changes the running process, which another one knows nothing of.
    fn changes_process(&self) -> bool {
        // Another process reads what is on disk anew by itself.
        if let Self::ReloadPlugins { add_plugins } = self {
            return !add_plugins.is_null();
        }
        matches!(
            self,
            Self::Initialize { .. }
                | Self::McpSetServers { .. }
                | Self::ApplyFlagSettings {}
                | Self::SetModel {}
                | Self::SetPermissionMode {}
                | Self::SetMaxThinkingTokens {}
                | Self::McpToggle {}
        )
    }
}

impl Input {
    fn read(msg: &Value) -> serde_json::Result<Self> {
        if !msg["type"].is_string() {
            return Ok(Self::Other);
        }
        let input = Self::deserialize(msg)?;
        if let Self::ControlRequest { request, .. } = &input
            && (!msg["request"]["subtype"].is_string()
                || matches!(request, Control::McpSetServers { servers } if !servers.is_object()))
        {
            return Ok(Self::Other);
        }
        Ok(input)
    }
}

/// The answer to the app's control request `id` that grants it.
fn granted_control(id: &str, response: &Value) -> Value {
    json!({"type":"control_response","response":{
        "subtype":"success","request_id":id,"response":response
    }})
}

/// Why TJ refuses a request that isn't in the form Claude gives it.
const UNREADABLE: &str = "TJ can't read this request";

/// The answer to the app's control request `id` that refuses it.
fn refused_control(id: &Value, why: &str) -> Value {
    json!({"type":"control_response","response":{"subtype":"error","request_id":id,"error":why}})
}

/// The SDK retries a process that exits before the turn starts. Finish its
/// initialization locally, then answer the first user message with Claude's
/// error result. No client, plugin, hook or tool server has been started.
fn refused_start(id: Uuid, why: &str) -> Result<ExitCode> {
    for line in io::stdin().lock().lines() {
        let line = serde_json::from_str(&line?)?;
        let Ok(message) = Input::read(&line) else {
            relay::reply(&refused_control(&line["request_id"], UNREADABLE))?;
            continue;
        };
        let (request_id, request) = match message {
            Input::User => break,
            Input::ControlCancelRequest { .. } | Input::Other => continue,
            Input::ControlRequest {
                request_id,
                request,
            } => (request_id, request),
        };
        let response = match request {
            Control::Initialize { .. } => json!({
                "commands":[],"agents":[],"output_style":"default","available_output_styles":[],
                "models":[],"account":{},"pid":std::process::id()
            }),
            Control::McpSetServers { .. } => json!({"added":[],"removed":[],"errors":{}}),
            Control::ApplyFlagSettings {}
            | Control::SetModel {}
            | Control::SetPermissionMode {}
            | Control::SetMaxThinkingTokens {}
            | Control::McpToggle {}
            | Control::SetCwd {}
            | Control::ClaimSession {}
            | Control::RegisterRepoRoot {}
            | Control::ReloadPlugins { .. }
            | Control::CancelAsyncMessage { .. }
            | Control::Interrupt { .. }
            | Control::Other => json!({}),
        };
        relay::reply(&granted_control(&request_id, &response))?;
    }
    conversation::refusal(id, why)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_server_replacement_needs_a_map_of_servers() {
        let mut msg = json!({"type":"control_request","request_id":"app",
            "request":{"subtype":"mcp_set_servers","servers":[]}});
        assert!(matches!(Input::read(&msg), Ok(Input::Other)));
        msg["request"]["servers"] = json!({});
        assert!(matches!(
            Input::read(&msg),
            Ok(Input::ControlRequest {
                request: Control::McpSetServers { .. },
                ..
            })
        ));
    }

    #[test]
    fn app_settings_cannot_add_an_unselected_standard() {
        let mut settings =
            json!({"enabledPlugins":{"extra@other":true, "other@acme":true}, "theme":"dark"});
        overlay(
            &mut settings,
            &json!({"enabledPlugins":{"selected@acme":false}}),
            &Managed::new(Some("acme".to_owned()), BTreeSet::default()),
        );
        assert_eq!(
            settings,
            json!({"enabledPlugins":{"extra@other":true,"selected@acme":false}, "theme":"dark"})
        );
    }
}
