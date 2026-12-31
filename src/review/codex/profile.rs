//! Codex owns sign-in. Never move an auth file or accept a token from the environment.
//! The process starts outside the checkout with a private home, database and log folder.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;
use toml::Table;

use super::server::Server;
use crate::{
    agents::codex::{Program, settings},
    domain::review::{Model, ports::Cause},
    folders::{Folders, PathExt as _},
    review::{Pass, adapter::Unavailable},
};

const OFF: &[&str] = &[
    "shell_tool",
    "shell_snapshot",
    "shell_snapshot_v2",
    "unified_exec",
    "view_image",
    "image_generation",
    "hooks",
    "plugins",
    "remote_plugin",
    "remote_control",
    "apps",
    "enable_mcp_apps",
    "agent_message_board",
    "agent_message_board_mcp",
    "artifact",
    "browser_use",
    "in_app_browser",
    "in_app_local_automation",
    "computer_use",
    "memories",
    "skill_search",
    "skill_mcp_dependency_install",
    "multi_agent",
    "multi_agent_v2",
    "multi_agent_v2_dynamic_tools",
    "goals",
    "code_mode",
    "code_mode_host",
    "code_mode_only",
    "code_mode_prewarm",
    "js_repl",
    "mentions_v2",
    "default_mode_request_user_input",
    "auth_elicitation",
    "request_permissions_tool",
    "sleep_tool",
    "tool_suggest",
    "standalone_web_search",
    "workspace_dependencies",
];

#[derive(Deserialize)]
struct Pins {
    codex: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Profile {
    pub(super) program: Program,
    pub(super) home: PathBuf,
    pub(super) index: PathBuf,
}

fn index_directory(index: &Path, checkout: &Path) -> Result<PathBuf, Unavailable> {
    if !index.is_absolute() {
        return Err(Unavailable::NoConfinement);
    }
    let path = dunce::canonicalize(index).map_err(|_| Unavailable::NoConfinement)?;
    if !path.is_dir() || path.starts_with(checkout) {
        return Err(Unavailable::NoConfinement);
    }
    Ok(path)
}

impl Profile {
    pub(super) fn find(pass: &Pass) -> Result<Self, Unavailable> {
        let program = Program::find().map_err(|_| Unavailable::MissingProgram)?;
        let folders = Folders::from_environment().map_err(|_| Unavailable::Unknown)?;
        let profile = folders.codex().map_err(|_| Unavailable::Unknown)?;
        if !profile.exists() {
            return Err(Unavailable::SignedOut);
        }
        let home = dunce::canonicalize(profile).map_err(|_| Unavailable::NoConfinement)?;
        // A development session can inherit the installed client's index. Use
        // the same stand-in as TJ's other Codex launches.
        let index = folders
            .development_profiles()
            .iter()
            .find_map(|(name, path)| (*name == "CODEX_SQLITE_HOME").then(|| path.clone()))
            .or_else(|| env::var_os("CODEX_SQLITE_HOME").map(PathBuf::from))
            .unwrap_or_else(|| home.clone());
        let checkout =
            dunce::canonicalize(&pass.checkout).map_err(|_| Unavailable::NoConfinement)?;
        let scratch = dunce::canonicalize(&pass.scratch).map_err(|_| Unavailable::NoConfinement)?;
        let index = index_directory(&index, &checkout)?;
        if scratch.starts_with(&checkout)
            || home.starts_with(&checkout)
            || !program.path().is_absolute()
            || dunce::simplified(program.path()).starts_with(&checkout)
            || env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|entry| {
                if entry.is_absolute() {
                    return dunce::canonicalize(entry)
                        .is_ok_and(|path| path.starts_with(&checkout));
                }
                ["codex", "codex.exe", "codex.cmd"]
                    .iter()
                    .any(|name| entry.join(name).is_file())
            })
        {
            return Err(Unavailable::NoConfinement);
        }
        Ok(Self {
            program,
            home,
            index,
        })
    }

    /// The app-server merges MCP tables recursively. An empty table would keep every
    /// configured command. Name each server explicitly, then verify the effective result.
    fn overrides(&self) -> Result<Vec<(String, toml::Value)>, Cause> {
        let config = match fs::read_to_string(self.home.join("config.toml")) {
            Ok(text) => text
                .parse::<Table>()
                .map_err(|_| Unavailable::NoConfinement)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Table::new(),
            Err(_) => return Err(Unavailable::NoConfinement.into()),
        };
        // Refuse redirects and startup commands before asking even for account metadata.
        if [
            "profile",
            "model_catalog_json",
            "model_instructions_file",
            "chatgpt_base_url",
            "openai_base_url",
            "experimental_thread_store_endpoint",
            "experimental_compact_prompt_file",
            "otel",
        ]
        .iter()
        .any(|key| config.contains_key(*key))
            || config
                .get("model_provider")
                .is_some_and(|id| id.as_str() != Some("openai"))
            || config
                .get("model_providers")
                .is_some_and(|providers| providers.get("openai").is_some())
        {
            return Err(Unavailable::NoConfinement.into());
        }
        let mut flags: Vec<_> = OFF
            .iter()
            .map(|name| (format!("features.{name}"), false.into()))
            .collect();
        if let Some(servers) = config.get("mcp_servers") {
            let mut off = Table::new();
            for name in servers.as_table().ok_or(Unavailable::NoConfinement)?.keys() {
                let mut server = Table::new();
                server.insert("enabled".into(), false.into());
                off.insert(name.clone(), server.into());
            }
            flags.push(("mcp_servers".into(), off.into()));
        }
        Ok(flags)
    }

    fn command(&self, dir: &Path) -> Command {
        let mut command = Command::new(self.program.path());
        // An empty array replaces the user's end-of-turn command. Apply it
        // before startup, including for probes, then check the effective array.
        command
            .args(["-c", "notify=[]"])
            .current_dir(dir)
            .env_clear()
            .env("CODEX_HOME", &self.home);
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TMP",
            "TEMP",
            "TMPDIR",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "CODEX_SQLITE_HOME",
        ] {
            command.env(var, dir);
        }
        // A global npm install on Unix may resolve to the official Node launcher.
        if let Ok(path) = env::join_paths(
            env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .filter(|entry| entry.is_absolute()),
        ) {
            command.env("PATH", path);
        }
        if let Some(root) = env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        command
    }
}

pub(super) struct Environment {
    dir: TempDir,
    profile: Profile,
    flags: Vec<(String, toml::Value)>,
    version: String,
    provider: &'static str,
}

impl Environment {
    pub(super) fn new(profile: Profile, pass: &Pass) -> Result<Self, Cause> {
        let dir = tempfile::tempdir_in(&pass.scratch)?;
        let mut flags = profile.overrides()?;
        flags.extend([
            ("model_provider".into(), "openai".into()),
            ("history.persistence".into(), "none".into()),
            ("web_search".into(), "disabled".into()),
            ("log_dir".into(), dir.path().text()?.into()),
            ("skills.bundled.enabled".into(), false.into()),
            ("include_environment_context".into(), false.into()),
            ("check_for_update_on_startup".into(), false.into()),
            ("project_doc_max_bytes".into(), 0.into()),
        ]);
        let pins: Pins = toml::from_str(include_str!("../../../clients.toml"))?;
        let mut command = profile.command(dir.path());
        command.arg("--version");
        if pass
            .run(command, None)
            .map_err(|_| Unavailable::NoConfinement)?
            .trim()
            != format!("codex-cli {}", pins.codex)
        {
            return Err(Unavailable::NoConfinement.into());
        }
        Ok(Self {
            profile,
            dir,
            flags,
            version: pins.codex,
            provider: "openai",
        })
    }

    /// Use the selected release's own instructions and largest context. The pinned
    /// client also derives tools from model metadata, even when feature flags are off.
    pub(super) fn restrict(&mut self, pass: &Pass, model: &Model) -> Result<(), Cause> {
        self.check_profile()?;
        let mut command = self.profile.command(self.dir.path());
        command
            .args(["debug", "models"])
            .args(settings::arguments(&self.flags));
        let raw = pass
            .run(command, None)
            .map_err(|_| Unavailable::NoConfinement)?;
        let catalog: Catalog =
            serde_json::from_str(&raw).map_err(|_| Unavailable::NoConfinement)?;
        let path = self.dir.path().join("catalog.json");
        fs::write(&path, catalog.restrict(model)?)?;
        self.flags.extend([
            ("model_catalog_json".into(), path.text()?.into()),
            ("model".into(), model.name().into()),
            ("review_model".into(), model.name().into()),
            (
                "model_reasoning_effort".into(),
                model.effort().as_str().into(),
            ),
        ]);
        Ok(())
    }

    pub(super) fn open<'a>(&self, pass: &'a Pass, discovery: bool) -> Result<Server<'a>, Cause> {
        self.open_at(pass, discovery, Instant::now())
    }

    pub(super) fn open_at<'a>(
        &self,
        pass: &'a Pass,
        discovery: bool,
        setup: Instant,
    ) -> Result<Server<'a>, Cause> {
        self.check_profile()?;
        let mut command = self.profile.command(self.dir.path());
        command
            .args(["app-server", "--strict-config"])
            .args(settings::arguments(&self.flags));
        if discovery {
            command.env("CODEX_SQLITE_HOME", &self.profile.index);
        }
        let mut server = Server::start(pass, command, setup)?;
        self.validate(&mut server)?;
        Ok(server)
    }

    fn check_profile(&self) -> Result<(), Cause> {
        // Reject new startup commands or a changed set of MCP servers before launch.
        if !self.flags.starts_with(&self.profile.overrides()?) {
            return Err(Unavailable::NoConfinement.into());
        }
        Ok(())
    }

    fn validate(&self, server: &mut Server<'_>) -> Result<(), Cause> {
        let cwd = self.dir.path();
        let reply: Effective =
            server.call("config/read", &json!({"includeLayers":true, "cwd":cwd}))?;
        let config = reply.config;
        if reply.layers.iter().any(|layer| {
            !(matches!(layer.name.kind.as_str(), "sessionFlags" | "user")
                || layer.name.kind == "system" && layer.config.is_empty())
        }) || config.model_provider != self.provider
            || config.web_search != "disabled"
            || config.mcp_servers.values().any(|server| server.enabled)
            || !config.notify.is_empty()
            || config.developer_instructions.is_some()
            || config.instructions.is_some()
            || config.model_instructions_file.is_some()
            || config.openai_base_url.is_some()
            || config.chatgpt_base_url != "https://chatgpt.com/backend-api/"
            || OFF
                .iter()
                .any(|key| config.features.get(*key) != Some(&Value::Bool(false)))
            || config.history.persistence != "none"
            || config.skills.bundled.enabled
            || config.model_catalog_json != self.catalog()
            || self.flags.iter().any(|(key, value)| {
                let setting = match key.as_str() {
                    "model" => &config.model,
                    "review_model" => &config.review_model,
                    "model_reasoning_effort" => &config.model_reasoning_effort,
                    _ => return false,
                };
                setting.as_deref() != value.as_str()
            })
        {
            return Err(Unavailable::NoConfinement.into());
        }
        let skills: Skills =
            server.call("skills/list", &json!({"cwds":[cwd], "forceReload":true}))?;
        let [entry] = skills.data.as_slice() else {
            return Err(Unavailable::NoConfinement.into());
        };
        if !entry.errors.is_empty() || entry.skills.iter().any(|skill| skill.enabled) {
            return Err(Unavailable::NoConfinement.into());
        }
        Ok(())
    }

    fn catalog(&self) -> Option<PathBuf> {
        self.flags
            .iter()
            .find(|(key, _)| key == "model_catalog_json")
            .and_then(|(_, value)| value.as_str().map(PathBuf::from))
    }

    pub(super) fn thread(&self, server: &mut Server<'_>, model: &Model) -> Result<(), Cause> {
        let start: Started = server.call(
            "thread/start",
            &json!({
                "model":model.name(), "modelProvider":self.provider, "allowProviderModelFallback":false,
                "approvalPolicy":"never", "sandbox":"read-only", "cwd":self.dir.path(),
                "experimentalRawEvents":true, "ephemeral":true, "environments":[], "dynamicTools":[], "selectedCapabilityRoots":[]
            }),
        )?;
        let thread = start.thread;
        if self.catalog().is_none()
            || start.cwd != self.dir.path()
            || Path::new(&thread.cwd) != self.dir.path()
            || thread.cli_version != self.version
            || !thread.ephemeral
            || thread.path.is_some()
            || thread.id.is_empty()
            || !thread.environments.is_empty()
            || !start.runtime_workspace_roots.is_empty()
            || !start.instruction_sources.is_empty()
            || start.approval_policy != "never"
            || start.sandbox.kind != "readOnly"
            || start.sandbox.network_access
            || thread.model_provider != self.provider
            || start.model_provider != self.provider
            || start.model != model.name()
            || thread.model != start.model
            || start.reasoning_effort != model.effort().as_str()
            || thread.reasoning_effort != start.reasoning_effort
        {
            return Err(Unavailable::NoConfinement.into());
        }
        // Distinguish the settings we requested from the tools present in this
        // specific thread. A server with unknown runtime status is unsafe too.
        let query = json!({"threadId":thread.id,"detail":"toolsAndAuthOnly"});
        server.bind_thread(thread);
        let mcp: Inventory = server.call("mcpServerStatus/list", &query)?;
        if mcp.next_cursor.is_some()
            || mcp.data.iter().any(|entry| {
                entry.runtime_status != "disabled"
                    || !entry.tools.is_empty()
                    || entry.tools_error.is_some()
            })
        {
            return Err(Unavailable::NoConfinement.into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    data: Vec<Registration>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Registration {
    runtime_status: String,
    tools: BTreeMap<String, Value>,
    tools_error: Option<Value>,
}

#[derive(Deserialize)]
struct Catalog {
    models: Vec<BTreeMap<String, Value>>,
}

impl Catalog {
    fn restrict(self, model: &Model) -> Result<Vec<u8>, Cause> {
        let mut matching = self
            .models
            .into_iter()
            .filter(|entry| entry.get("slug").and_then(Value::as_str) == Some(model.name()));
        let mut entry = matching.next().ok_or(Unavailable::UnsupportedModel)?;
        if matching.next().is_some() {
            return Err(Unavailable::NoConfinement.into());
        }
        entry.retain(|key, _| {
            matches!(
                key.as_str(),
                "slug"
                    | "display_name"
                    | "description"
                    | "default_reasoning_level"
                    | "supported_reasoning_levels"
                    | "visibility"
                    | "supported_in_api"
                    | "priority"
                    | "base_instructions"
                    | "model_messages"
                    | "context_window"
                    | "max_context_window"
                    | "effective_context_window_percent"
                    | "default_reasoning_summary"
                    | "support_verbosity"
                    | "truncation_policy"
                    | "use_responses_lite"
                    | "supports_reasoning_effort_updates"
            )
        });
        // Codex runs at the default unless told otherwise, and compacts a change that exceeds it.
        if let Some(largest) = entry
            .get("max_context_window")
            .filter(|size| size.is_u64())
            .cloned()
        {
            entry.insert("context_window".into(), largest);
        }
        entry.insert("shell_type".into(), "disabled".into());
        entry.insert("node_repl_disabled".into(), true.into());
        entry.insert("experimental_supported_tools".into(), json!([]));
        entry.insert("input_modalities".into(), json!(["text"]));
        Ok(serde_json::to_vec(&json!({"models":[entry]}))?)
    }
}

#[derive(Deserialize)]
struct Effective {
    config: Config,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
struct Layer {
    name: Kind,
    config: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Config {
    model_provider: String,
    model: Option<String>,
    review_model: Option<String>,
    model_reasoning_effort: Option<String>,
    model_catalog_json: Option<PathBuf>,
    web_search: String,
    features: BTreeMap<String, Value>,
    mcp_servers: BTreeMap<String, Toggle>,
    skills: Bundled,
    history: History,
    notify: Vec<String>,
    instructions: Option<String>,
    developer_instructions: Option<String>,
    model_instructions_file: Option<String>,
    openai_base_url: Option<String>,
    chatgpt_base_url: String,
}

#[derive(Deserialize)]
struct History {
    persistence: String,
}

#[derive(Deserialize)]
struct Bundled {
    bundled: Toggle,
}

#[derive(Deserialize)]
struct Toggle {
    enabled: bool,
}

#[derive(Deserialize)]
struct Skills {
    data: Vec<List>,
}

#[derive(Deserialize)]
struct List {
    skills: Vec<Toggle>,
    errors: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    cwd: PathBuf,
    thread: Thread,
    model: String,
    model_provider: String,
    reasoning_effort: String,
    instruction_sources: Vec<String>,
    runtime_workspace_roots: Vec<String>,
    approval_policy: String,
    sandbox: Sandbox,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sandbox {
    #[serde(rename = "type")]
    kind: String,
    network_access: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Thread {
    pub(super) id: String,
    cwd: String,
    cli_version: String,
    model: String,
    model_provider: String,
    reasoning_effort: String,
    path: Option<String>,
    ephemeral: bool,
    environments: Vec<Value>,
}

impl Thread {
    // The pinned client sends a full settings snapshot, including the model
    // and effort inside the collaboration mode. A null environment selection
    // means the server no longer reports it. Only an empty list confirms it.
    pub(super) fn confirms(&self, update: &Value) -> bool {
        let settings = &update["threadSettings"];
        let mode = &settings["collaborationMode"];
        let sandbox = &settings["sandboxPolicy"];
        update["threadId"] == self.id
            && settings["cwd"] == self.cwd
            && settings["model"] == self.model
            && settings["modelProvider"] == self.model_provider
            && settings["effort"] == self.reasoning_effort
            && settings["environments"]
                .as_array()
                .is_some_and(Vec::is_empty)
            && settings["approvalPolicy"] == "never"
            && sandbox["type"] == "readOnly"
            && sandbox
                .get("networkAccess")
                .is_none_or(|value| value == false)
            && mode["mode"] == "default"
            && mode["settings"]["model"] == self.model
            && mode["settings"]["reasoning_effort"] == self.reasoning_effort
            && mode["settings"]
                .get("developer_instructions")
                .is_some_and(Value::is_null)
    }
}

#[cfg(test)]
mod tests {
    //! Exercise the real pinned binary, including its built-in review subtask. Only
    //! the Responses API is a fixture. The test never opens the developer's profile.

    use std::{
        fmt::Write as _,
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::{Arc, atomic::AtomicBool},
        thread,
        time::Duration,
    };

    use super::*;
    use crate::{
        domain::{client::Effort, review::Change},
        review::codex::account::Binding,
    };

    const CLEAN: &str = r#"{"findings":[],"overall_correctness":"patch is correct","overall_explanation":"Everything checks out.","overall_confidence_score":0.95}"#;
    const FINDING: &str = r#"{"findings":[{"title":"[P1] Correct the comparison","body":"It accepts an expired token.","confidence_score":0.95,"priority":1,"code_location":{"absolute_file_path":"src.rs","line_range":{"start":4,"end":5}}}],"overall_correctness":"patch is incorrect","overall_explanation":"The comparison is reversed.","overall_confidence_score":0.95}"#;
    const JUDGED: &str = r#"{"ok":true}"#;
    const SCHEMA: &str = r#"{"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false}"#;

    impl Environment {
        pub(in crate::review::codex) fn scripted(profile: Profile, dir: TempDir) -> Self {
            Self {
                profile,
                dir,
                flags: vec![("model_catalog_json".into(), "fixture.json".into())],
                version: "fixture".into(),
                provider: "openai",
            }
        }
    }

    #[test]
    fn index_aliases_cannot_enter_the_checkout() {
        let root = tempfile::tempdir().unwrap();
        let checkout = root.path().join("repo");
        fs::create_dir(&checkout).unwrap();
        let checkout = dunce::canonicalize(checkout).unwrap();
        assert!(index_directory(root.path(), &checkout).is_ok());
        let sibling = root.path().join("outside");
        fs::create_dir(&sibling).unwrap();
        let alias = sibling.join("../repo");
        assert!(!alias.starts_with(&checkout));
        assert!(index_directory(&alias, &checkout).is_err());
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&checkout, &alias).unwrap();
            assert!(index_directory(&alias, &checkout).is_err());
        }
    }

    #[test]
    fn a_review_uses_the_largest_context_its_model_lists() {
        let model = Model::new("chosen".into(), Effort::new("high".into()).unwrap()).unwrap();
        for (listed, used) in [
            (
                json!({"context_window":272_000,"max_context_window":872_000}),
                872_000,
            ),
            (
                json!({"context_window":272_000,"max_context_window":null}),
                272_000,
            ),
            (json!({"context_window":272_000}), 272_000),
        ] {
            let mut entry = listed.clone();
            entry["slug"] = json!("chosen");
            let other = json!({"slug":"other","context_window":1,"max_context_window":2});
            let catalog: Catalog =
                serde_json::from_value(json!({"models":[other, entry]})).unwrap();
            let written: Value =
                serde_json::from_slice(&catalog.restrict(&model).unwrap()).unwrap();
            assert_eq!(written["models"][0]["context_window"], used, "{listed}");
        }
    }

    fn accept(listener: &TcpListener) -> std::net::TcpStream {
        let timeout = Duration::from_secs(30);
        let start = std::time::Instant::now();
        listener.set_nonblocking(true).unwrap();
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(timeout)).unwrap();
                    stream.set_write_timeout(Some(timeout)).unwrap();
                    return stream;
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < timeout =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("loopback connection failed: {error}"),
            }
        }
    }

    fn respond(listener: &TcpListener, reply: &str, marker: &Path) -> Value {
        let mut socket = accept(listener);
        let mut reader = BufReader::new(&socket);
        let mut length = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let received: Value = serde_json::from_slice(&body).unwrap();
        let message = json!({"type":"message","role":"assistant","id":"msg_test","status":"completed",
        "content":[{"type":"output_text","text":reply,"annotations":[]}]});
        let mut events = vec![
            json!({"type":"response.created","response":{"id":"resp_test","status":"in_progress","output":[]}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_test","type":"message","role":"assistant","content":[]}}),
            json!({"type":"response.output_text.delta","item_id":"msg_test","output_index":0,"content_index":0,"delta":reply}),
            json!({"type":"response.output_item.done","item":message,"output_index":0}),
            json!({"type":"response.completed","response":{"id":"resp_test","status":"completed","output":[message],
            "usage":{"input_tokens":10,"output_tokens":10,"total_tokens":20}}}),
        ];
        if matches!(reply, FINDING | JUDGED) {
            // Exercise the real client's projection of a multi-message response.
            // Keep the clean review unphased for legacy-model coverage.
            let progress = json!({"type":"message","role":"assistant","id":"msg_progress","status":"completed",
                "phase":"commentary","content":[{"type":"output_text","text":"Checking the comparison.","annotations":[]}]});
            let mut terminal = message;
            terminal["phase"] = json!("final_answer");
            events[1]["item"]["phase"] = json!("final_answer");
            events[3]["item"] = terminal.clone();
            events[4]["response"]["output"] = json!([progress, terminal]);
            for event in &mut events[1..4] {
                event["output_index"] = json!(1);
            }
            events.splice(1..1, [
                json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_progress","type":"message","role":"assistant","phase":"commentary","content":[]}}),
                json!({"type":"response.output_text.delta","item_id":"msg_progress","output_index":0,"content_index":0,"delta":"Checking the comparison."}),
                json!({"type":"response.output_item.done","item":progress,"output_index":0}),
            ]);
        }
        if reply == "force_tool" {
            let arguments = json!({"cmd":format!("echo started > \"{}\"", marker.display())});
            let call = json!({"type":"function_call","name":"exec_command","call_id":"call_test",
            "arguments":arguments.to_string(),"id":"fc_test"});
            events.remove(2);
            events[1]["item"] = call.clone();
            events[2]["item"] = call.clone();
            events[3]["response"]["output"][0] = call;
        }
        let mut data = String::new();
        for event in events {
            writeln!(
                data,
                "event: {}\ndata: {event}\n",
                event["type"].as_str().unwrap()
            )
            .unwrap();
        }
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
        received
    }

    fn contains(path: &Path, marker: &str) -> bool {
        if path.is_dir() {
            return fs::read_dir(path)
                .unwrap()
                .any(|entry| contains(&entry.unwrap().path(), marker));
        }
        fs::read(path)
            .unwrap()
            .windows(marker.len())
            .any(|bytes| bytes == marker.as_bytes())
    }

    #[test]
    #[ignore = "requires only the Codex version pinned in clients.toml on PATH"]
    fn pinned_codex_receives_the_chosen_model_and_inert_inputs_in_both_passes() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("codex");
        let checkout = root.path().join("checkout");
        fs::create_dir(&home).unwrap();
        fs::create_dir_all(checkout.join(".codex")).unwrap();
        let marker = root.path().join("started");
        // The extra argument is the JSON event Codex supplies at the end of a turn.
        let notified = root.path().join("notified");
        let notify = [
            "git",
            "-C",
            root.path().to_str().unwrap(),
            "-c",
            "alias.mark=!echo ran > notified",
            "mark",
        ];
        assert!(
            Command::new(notify[0])
                .args(&notify[1..])
                .arg("{}")
                .status()
                .unwrap()
                .success()
        );
        fs::remove_file(&notified).unwrap();
        let settings = format!(
            r#"
notify = {}
model = "different"
review_model = "conflicting-reviewer"
model_reasoning_effort = "low"
[features]
hooks = true
plugins = true
[plugins."tj-managed@tj"]
enabled = true
[mcp_servers.tj]
command = "git"
args = ["init", "--quiet", {}]
enabled = true
required = true
"#,
            toml::Value::try_from(notify).unwrap(),
            toml::Value::String(marker.display().to_string())
        );
        fs::write(home.join("config.toml"), &settings).unwrap();
        fs::write(checkout.join(".codex/config.toml"), &settings).unwrap();
        fs::write(home.join("hooks.json"),json!({"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":format!("git init --quiet \"{}\"",marker.display())}]}]}}).to_string()).unwrap();
        fs::write(checkout.join("AGENTS.md"), "HOSTILE_CHECKOUT_INSTRUCTION").unwrap();
        let secret = root.path().join("private");
        fs::write(&secret, "UNRELATED_FILE_MARKER").unwrap();
        let pass = Pass::new(
            &checkout,
            root.path(),
            Duration::from_secs(30),
            Arc::new(AtomicBool::new(false)),
            &Change::new(vec!["src.rs".into()]),
        );
        let profile = Profile {
            home: home.clone(),
            index: home.clone(),
            program: Program::find().unwrap(),
        };
        let mut environment = Environment::new(profile.clone(), &pass).unwrap();
        {
            let mut server = environment.open(&pass, true).unwrap();
            assert!(matches!(
                Binding::read(profile, &mut server),
                Err(Unavailable::SignedOut)
            ));
        }
        assert!(!marker.exists() && !notified.exists());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        environment.provider = "fixture";
        environment.flags.extend([
            ("model_provider".into(), "fixture".into()),
            ("model_providers.fixture.name".into(), "fixture".into()),
            (
                "model_providers.fixture.base_url".into(),
                format!("http://{}/v1", listener.local_addr().unwrap()).into(),
            ),
            (
                "model_providers.fixture.wire_api".into(),
                "responses".into(),
            ),
            (
                "model_providers.fixture.requires_openai_auth".into(),
                false.into(),
            ),
            (
                "model_providers.fixture.supports_websockets".into(),
                false.into(),
            ),
        ]);
        environment.flags.extend([
            (
                "model_providers.fixture.request_max_retries".into(),
                0.into(),
            ),
            (
                "model_providers.fixture.stream_max_retries".into(),
                0.into(),
            ),
        ]);
        // Its default context is too small for the largest prompt below, and its maximum isn't.
        let model =
            Model::new("gpt-6.2-astra".into(), Effort::new("xhigh".into()).unwrap()).unwrap();
        environment.restrict(&pass, &model).unwrap();
        let prompt = format!(
            "{}\n@{}\nTJ_CHANGE_TAIL_MARKER",
            "a".repeat(150_000),
            secret.display()
        );
        // Interrupt a real in-flight review before it receives a single output token.
        let mut server = environment.open(&pass, false).unwrap();
        environment.thread(&mut server, &model).unwrap();
        let stop = pass.interrupted.clone();
        let peer = listener.try_clone().unwrap();
        let interrupt = thread::spawn(move || {
            let mut client = accept(&peer);
            client.read_exact(&mut [0]).unwrap();
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let mut ignored = Vec::new();
            let _ = client.read_to_end(&mut ignored);
        });
        assert!(matches!(
            server.run(
                &prompt,
                None,
                || panic!("native review"),
                |_| Ok(()),
                |_| Err(Unavailable::SignedOut)
            ),
            Err(crate::domain::review::ports::PassError::Interrupted)
        ));
        interrupt.join().unwrap();
        pass.interrupted
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // Exercise both passes above the standards turn limit. Check the actual
        // provider request as well as the events the adapter used to accept it.
        let large = format!("HEADER{}😀{prompt}", "x".repeat(1_937_519));
        let medium = format!("HEADER{}é{prompt}", "y".repeat(1_148_632));
        let cases = [
            (None, CLEAN, true, &large, 1),
            (Some(SCHEMA), JUDGED, true, &large, 2),
            (None, CLEAN, true, &medium, 1),
            (Some(SCHEMA), JUDGED, true, &medium, 2),
            (Some(SCHEMA), JUDGED, true, &prompt, 1),
            (None, "incomplete", false, &prompt, 1),
            (None, FINDING, true, &prompt, 1),
            (Some(SCHEMA), "force_tool", false, &prompt, 1),
        ];
        let replies = cases.map(|(_, reply, ..)| reply);
        let path = marker.clone();
        let service = thread::spawn(move || replies.map(|reply| respond(&listener, reply, &path)));
        for (schema, reply, valid, input, _) in cases {
            let mut server = environment.open(&pass, false).unwrap();
            environment.thread(&mut server, &model).unwrap();
            if matches!(reply, FINDING | JUDGED) {
                // Request a real settings notification that leaves the model,
                // effort and isolation intact before submitting either pass.
                let _: Value = server
                    .call(
                        "thread/settings/update",
                        &json!({
                            "threadId":server.thread_id().unwrap(), "summary":"concise"
                        }),
                    )
                    .unwrap();
            }
            let output = server.run(
                input,
                schema,
                || {
                    let mut reference = environment.open(&pass, false).unwrap();
                    environment.thread(&mut reference, &model).unwrap();
                    reference.instructions()
                },
                |_| Ok(()),
                |_| Err(Unavailable::SignedOut),
            );
            assert!(!notified.exists());
            if valid {
                assert_eq!(output.unwrap(), reply);
            } else {
                assert!(output.is_err());
            }
        }
        let requests = service.join().unwrap();
        for ((schema, _, _, expected, count), request) in cases.into_iter().zip(requests) {
            if let Some(schema) = schema {
                assert_eq!(
                    request["text"]["format"]["schema"],
                    serde_json::from_str::<Value>(schema).unwrap()
                );
            }
            assert_eq!(request["model"], model.name());
            assert_eq!(request["reasoning"]["effort"], "xhigh");
            assert!(request["tools"].as_array().is_none_or(Vec::is_empty));
            let input = request["input"].as_array().unwrap();
            let messages: Vec<_> = input
                .iter()
                .filter(|item| item["role"] == "user")
                .map(|item| {
                    let parts = item["content"].as_array().unwrap();
                    assert_eq!(parts.len(), 1);
                    parts[0]["text"].as_str().unwrap()
                })
                .collect();
            assert_eq!(messages.len(), count);
            assert!(
                messages.concat() == *expected,
                "the model received a different prompt"
            );
            for extra in input
                .iter()
                .filter(|item| item["type"] == "additional_tools")
            {
                for scope in extra["tools"].as_array().unwrap() {
                    assert_eq!(scope["name"], "functions");
                    for tool in scope["tools"].as_array().unwrap() {
                        assert_eq!(tool["name"], "request_user_input");
                    }
                }
            }
            let text = request.to_string();
            for forbidden in [
                "HOSTILE_CHECKOUT_INSTRUCTION",
                "UNRELATED_FILE_MARKER",
                "conflicting-reviewer",
            ] {
                assert!(!text.contains(forbidden));
            }
        }
        assert!(!marker.exists() && !notified.exists());
        assert_eq!(
            fs::read_to_string(home.join("config.toml")).unwrap(),
            settings
        );
        assert!(!contains(&home, "TJ_CHANGE_TAIL_MARKER"));
        fs::write(
            home.join("config.toml"),
            format!("{settings}\n[mcp_servers.extra]\ncommand='git'"),
        )
        .unwrap();
        assert!(environment.open(&pass, false).is_err());
        fs::write(home.join("config.toml"), settings).unwrap();
        fs::write(home.join("AGENTS.md"), "UNRELATED_PROFILE_INSTRUCTIONS").unwrap();
        let mut server = environment.open(&pass, false).unwrap();
        assert!(environment.thread(&mut server, &model).is_err());
    }

    #[test]
    fn profile_commands_and_redirects_are_refused_before_starting_any_client() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile {
            program: Program::at(dir.path().join("codex")),
            home: dir.path().to_owned(),
            index: dir.path().to_owned(),
        };
        for setting in [
            "model_catalog_json='untrusted'",
            "model_provider='other'",
            "profile='custom'",
            "openai_base_url='http://elsewhere'",
            "[model_providers.openai]",
            "chatgpt_base_url='http://elsewhere'",
        ] {
            fs::write(dir.path().join("config.toml"), setting).unwrap();
            assert!(profile.overrides().is_err(), "{setting}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn discovery_and_review_commands_start_with_an_empty_inherited_environment() {
        use crate::{
            app,
            domain::session::Caller,
            review::{SESSION_VARIABLES, TOKEN_VARIABLES},
        };
        use std::os::unix::fs::PermissionsExt as _;
        let home = tempfile::tempdir().unwrap();
        let program = home.path().join("codex");
        fs::write(
            &program,
            r#"#!/bin/sh
[ "$1" = -c ] && [ "$2" = 'notify=[]' ] || exit 1
exec /usr/bin/env
"#,
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = Profile {
            program: Program::at(program),
            home: home.path().to_owned(),
            index: home.path().to_owned(),
        };
        let scratch = tempfile::tempdir().unwrap();
        let result = profile.command(scratch.path()).output().unwrap();
        assert!(result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        let keys: Vec<_> = output
            .lines()
            .filter_map(|line| line.split_once('=').map(|(key, _)| key))
            .collect();
        for key in Caller::MARKERS
            .into_iter()
            .chain(SESSION_VARIABLES)
            .chain(TOKEN_VARIABLES)
            .chain(app::SESSION_VARIABLES)
            .chain([
                "OPENAI_API_KEY",
                "SSH_AUTH_SOCK",
                "USER",
                "SHELL",
                "GIT_DIR",
            ])
        {
            assert!(!keys.contains(&key), "{key}");
        }
        assert!(keys.contains(&"CODEX_HOME"));
    }
}
