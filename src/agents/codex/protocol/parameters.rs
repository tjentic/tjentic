//! Checks the folders and settings in a Codex request before applying the project's standards.

use super::Refusal;
use crate::{
    agents::{
        relay::{self, Result, Settings},
        trust::Trust,
    },
    app,
    domain::plugin::Managed,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use serde_with::{DefaultOnError, DeserializeFromStr, serde_as};
use std::{
    collections::BTreeSet,
    mem,
    path::{Path, PathBuf},
};
use strum::EnumString;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "method")]
pub(super) enum Request {
    #[serde(rename = "thread/start")]
    Start { params: Start },
    #[serde(rename = "thread/resume")]
    Resume { params: Target },
    #[serde(rename = "thread/fork")]
    Fork { params: Target },
    #[serde(rename = "turn/start")]
    Turn { params: Turn },
    #[serde(rename = "thread/settings/update")]
    Settings { params: Target },
    // Codex starts these turns itself, without a request TJ could tie a handoff to.
    #[serde(rename = "thread/queue/add", alias = "thread/queue/update")]
    Queue { params: Message },
    /// A message that joins the turn that runs.
    #[serde(rename = "turn/steer")]
    Steer { params: Message },
    #[serde(rename = "thread/unsubscribe")]
    Unsubscribe { params: Subscription },
    #[serde(
        rename = "config/read",
        alias = "skills/list",
        alias = "thread/read",
        alias = "thread/list",
        alias = "model/list",
        alias = "account/read",
        alias = "thread/loaded/list"
    )]
    Inspect,
    #[serde(other)]
    Other,
}

impl Request {
    pub(super) fn read(msg: &Value) -> Result<Self> {
        if !msg["method"].is_string() {
            return Err("missing Codex method".into());
        }
        let request = Self::deserialize(msg)?;
        let params = &msg["params"];
        // Named parameters and input blocks must not decode from positional arrays.
        if !matches!(request, Self::Inspect | Self::Other) && !params.is_object() {
            return Err(Refusal::Parameters.into());
        }
        if matches!(
            request,
            Self::Turn { .. } | Self::Queue { .. } | Self::Steer { .. }
        ) && !params["input"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().all(Value::is_object))
        {
            return Err("Codex turn input must be an array of objects".into());
        }
        Ok(request)
    }
}

#[derive(Deserialize)]
pub(super) struct Start {
    pub(super) cwd: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Subscription {
    pub(super) thread_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Target {
    pub(super) thread_id: Uuid,
    pub(super) cwd: Option<PathBuf>,
}

#[derive(Deserialize)]
pub(super) struct Turn {
    #[serde(flatten)]
    pub(super) target: Target,
    pub(super) input: Vec<Input>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Message {
    pub(super) thread_id: Uuid,
    pub(super) input: Vec<Input>,
}

impl Message {
    /// What its user typed, without what else it holds.
    pub(super) fn text(&self) -> String {
        let texts: Vec<&str> = self.input.iter().filter_map(Input::text).collect();
        texts.join("\n")
    }
}

#[serde_as]
#[derive(Deserialize)]
pub(super) struct Input {
    #[serde(rename = "type")]
    #[serde_as(as = "DefaultOnError")]
    kind: Kind,
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    text: Option<String>,
}

#[derive(Default, EnumString, DeserializeFromStr)]
#[strum(serialize_all = "camelCase")]
enum Kind {
    Text,
    #[default]
    Other,
}

impl Input {
    pub(super) fn text(&self) -> Option<&str> {
        match self.kind {
            Kind::Text => self.text.as_deref(),
            Kind::Other => None,
        }
    }
}

/// Add TJ's `settings` to `params`, which open a thread. `chosen` are the plugins the app server's
/// own arguments name, which TJ turns off where the thread's project has their marketplace pinned.
pub(super) fn configure(
    params: &mut Value,
    settings: &Settings,
    chosen: &BTreeSet<String>,
) -> Result<(Option<app::Access>, Option<String>)> {
    let config = &mut params["config"];
    if config.is_null() {
        *config = json!({});
    }
    if !config.is_object() {
        return Err("Codex config must be an object".into());
    }
    if !matches!(config["plugins"], Value::Null | Value::Object(_)) {
        return Err("Codex config.plugins must be an object".into());
    }
    let managed = Managed::from(&settings.managed);
    app_plugins(config, &managed);
    for identity in chosen.iter().filter(|identity| managed.covers(identity)) {
        config["plugins"][identity] = json!({"enabled":false});
    }
    let (access, host) = servers(config)?;
    let own = settings
        .config
        .as_object()
        .ok_or("invalid TJ configuration")?;
    let table = config.as_object_mut().ok_or("invalid Codex settings")?;
    for server in own.keys().filter_map(|key| server_field(key)) {
        remove_server(table, server.0);
    }
    if own.contains_key("hooks") {
        let hooks = &mut config["hooks"];
        if !hooks.is_object() {
            *hooks = json!({});
        }
        // So that the app's `hooks.PreToolUse` is found too.
        one_form(config)?;
    }
    for (k, v) in own {
        if k == "hooks" {
            add_hooks(&mut config[k], v);
        } else if k == "plugins" || k == "projects" {
            json_patch::merge(&mut config[k], v);
        } else {
            config[k] = v.clone();
        }
    }
    one_form(config)?;
    let own = match &params["developerInstructions"] {
        Value::Null => "",
        Value::String(text) => text.as_str(),
        _ => return Err("Codex developerInstructions must be text".into()),
    };
    params["developerInstructions"] = json!(
        [own, &settings.instructions]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    Ok((access, host))
}

/// Take from `params`, which opened a thread, what a turn or an update can have changed since, so
/// that Codex loads the thread with what it saved of those.
pub(super) fn keep_changed(params: &mut Value) {
    const CHANGED: [&str; 10] = [
        "approvalPolicy",
        "approvalsReviewer",
        "history",
        "model",
        "modelProvider",
        "path",
        "permissions",
        "personality",
        "sandbox",
        "serviceTier",
    ];
    /// The same as settings, which can be tables.
    const CHANGED_SETTINGS: [&str; 10] = [
        "approval_policy",
        "approvals_reviewer",
        "default_permissions",
        "model",
        "model_provider",
        "model_reasoning_effort",
        "personality",
        "sandbox_mode",
        "sandbox_workspace_write",
        "service_tier",
    ];
    if let Some(params) = params.as_object_mut() {
        params.retain(|key, _| !CHANGED.contains(&key.as_str()));
    }
    if let Some(config) = params["config"].as_object_mut() {
        config.retain(|key, _| {
            let setting = key.split_once('.').map_or(key.as_str(), |(table, _)| table);
            !CHANGED_SETTINGS.contains(&setting)
        });
    }
}

/// Add TJ's `own` hooks to the app's `hooks`, after its own for the same event, so that both run
/// and those the app or the user trusts keep their keys.
fn add_hooks(hooks: &mut Value, own: &Value) {
    let mut trusted = own["state"].clone();
    for (event, groups) in own.as_object().into_iter().flatten() {
        if event == "state" {
            continue;
        }
        let (Some(theirs), Some(groups)) = (hooks[event].as_array_mut(), groups.as_array()) else {
            hooks[event] = groups.clone();
            continue;
        };
        if let Some(state) = trusted.as_object_mut() {
            *state = mem::take(state)
                .into_iter()
                .map(|(key, hash)| (moved(&key, event, theirs.len()).unwrap_or(key), hash))
                .collect();
        }
        theirs.extend(groups.iter().cloned());
    }
    if !trusted.is_null() {
        json_patch::merge(&mut hooks["state"], &trusted);
    }
}

/// The key in `hooks.state` of the hook `key`, once `places` groups come before its own, or `None`
/// for a hook that isn't among the `event`'s in the settings TJ gives. Codex keys each hook
/// [by its place](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/hooks/src/lib.rs#L125),
/// as in `/<session-flags>/config.toml:pre_tool_use:0:0`.
fn moved(key: &str, event: &str, places: usize) -> Option<String> {
    let mut parts = key.rsplitn(4, ':');
    let (hook, group) = (parts.next()?, parts.next()?.parse::<usize>().ok()?);
    let (label, source) = (parts.next()?, parts.next()?);
    let ours =
        source.contains("<session-flags>") && label.replace('_', "").eq_ignore_ascii_case(event);
    ours.then(|| format!("{source}:{label}:{}:{hook}", group + places))
}

/// The server and field that the dotted setting `key` names, if it names both.
fn server_field(key: &str) -> Option<(&str, &str)> {
    key.strip_prefix("mcp_servers.")?.split_once('.')
}

/// Remove the app's server `name`, however it is written.
fn remove_server(table: &mut Map<String, Value>, name: &str) {
    table.retain(|key, _| {
        key.strip_prefix("mcp_servers.") != Some(name)
            && server_field(key).is_none_or(|(server, _)| server != name)
    });
    if let Some(servers) = table.get_mut("mcp_servers").and_then(Value::as_object_mut) {
        servers.remove(name);
    }
}

/// Move each dotted setting into the table it is about, where `config` has that table too. Codex
/// takes the settings in no fixed order, so a table can replace the fields named beside it.
fn one_form(config: &mut Value) -> Result<()> {
    let table = config.as_object_mut().ok_or("invalid Codex settings")?;
    // A feature is on or off, or a table that says so in `enabled`.
    let is_feature_with_fields = |key: &String| {
        let fields = format!("{key}.");
        key.starts_with("features.") && table.keys().any(|other| other.starts_with(&fields))
    };
    let features: Vec<_> = table
        .iter()
        .filter(|(key, on)| on.is_boolean() && is_feature_with_fields(key))
        .map(|(key, _)| key.clone())
        .collect();
    for key in features {
        let on = table.remove(&key).ok_or("missing Codex setting")?;
        table.insert(format!("{key}.enabled"), on);
    }
    let dotted: Vec<_> = table
        .keys()
        .filter(|key| {
            key.split_once('.')
                .is_some_and(|(root, _)| table.get(root).is_some_and(Value::is_object))
        })
        .cloned()
        .collect();
    for key in dotted {
        let value = table.remove(&key).ok_or("missing Codex setting")?;
        let mut parts = key.split('.');
        let mut slot = parts
            .next()
            .and_then(|root| table.get_mut(root))
            .ok_or("missing Codex setting")?;
        for part in parts {
            if slot.is_null() {
                *slot = json!({});
            } else if slot.is_boolean() && key.starts_with("features.") {
                *slot = json!({"enabled": slot.take()});
            }
            slot = slot
                .as_object_mut()
                .ok_or_else(|| format!("{key} is set twice"))?
                .entry(part)
                .or_insert(Value::Null);
        }
        json_patch::merge(slot, &value);
    }
    Ok(())
}

/// Fold Codex's per-field overrides into the server before inspecting access
/// or filtering tools. Reject conflicting definitions rather than guessing precedence.
fn normalize_server(config: &mut Value, name: &str) -> Result<()> {
    let key = format!("mcp_servers.{name}");
    let prefix = format!("{key}.");
    let table = config.as_object_mut().ok_or("invalid Codex settings")?;
    let fields: Vec<_> = table
        .keys()
        .filter(|k| k.starts_with(&prefix))
        .cloned()
        .collect();
    let nested = table.get("mcp_servers").and_then(|v| v.get(name)).is_some();
    if nested && table.contains_key(&key) {
        return Err("duplicate app tool server".into());
    }
    for field in fields {
        let value = table.remove(&field).ok_or("missing app tool field")?;
        let mut slot = if nested {
            &mut table
                .get_mut("mcp_servers")
                .ok_or("missing app tool server")?[name]
        } else {
            table.entry(&key).or_insert_with(|| json!({}))
        };
        for part in field[prefix.len()..].split('.') {
            if slot.is_null() {
                *slot = json!({});
            }
            slot = slot
                .as_object_mut()
                .ok_or("invalid app tool field")?
                .entry(part)
                .or_insert(Value::Null);
        }
        if !slot.is_null() {
            return Err("duplicate app tool field".into());
        }
        *slot = value;
    }
    Ok(())
}

/// Codex accepts both nested tables and dotted configuration overrides.
fn servers(config: &mut Value) -> Result<(Option<app::Access>, Option<String>)> {
    let thread = config[format!("shell_environment_policy.set.{}", app::THREAD_ID)]
        .as_str()
        .map(str::to_owned);
    let mut access = None;
    for name in app::SERVERS {
        normalize_server(config, name)?;
        let key = format!("mcp_servers.{name}");
        let server = if config.get(&key).is_some() {
            &mut config[&key]
        } else if config["mcp_servers"].get(name).is_some() {
            &mut config["mcp_servers"][name]
        } else {
            continue;
        };
        if !server.is_object() {
            return Err("invalid app tool server".into());
        }
        if access.is_none() {
            access = app::Access::read(server);
        }
        if let Some(allow) = server
            .get_mut("enabled_tools")
            .and_then(Value::as_array_mut)
        {
            allow.retain(|v| !app::restricted_tools().any(|tool| v == tool));
        }
        let mut deny = server["disabled_tools"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for tool in app::restricted_tools() {
            if !deny.iter().any(|v| v == tool) {
                deny.push(json!(tool));
            }
        }
        server["disabled_tools"] = json!(deny);
    }
    Ok((access, thread))
}

/// Send `text` with a message, alongside the app's own context, as `key` or near it.
pub(super) fn add_context(params: &mut Value, key: &str, text: &str) -> Result<()> {
    let context = &mut params["additionalContext"];
    if context.is_null() {
        *context = json!({});
    }
    let context = context
        .as_object_mut()
        .ok_or("invalid Codex additionalContext")?;
    let mut key = key.to_owned();
    while context.contains_key(&key) {
        key.push('-');
    }
    context.insert(key, json!({"kind":"application", "value":text}));
    Ok(())
}

/// The request `id`, which adds `text` to what the thread `thread` holds, whether or not it runs.
pub(super) fn inject(id: &str, thread: Uuid, text: &str) -> Value {
    json!({
        "id":id, "method":"thread/inject_items", "params":{"threadId":thread, "items":[
            {"type":"message", "role":"developer", "content":[{"type":"input_text", "text":text}]}
        ]}
    })
}

/// Send changed standards once, alongside the app's own context.
// WORKAROUND(Codex 0.172.0, https://github.com/openai/codex/issues/19045): a resumed thread
// keeps its old developer instructions, one that was still loaded even after it compacts. Remove
// when its next turn follows the developer instructions the resume named.
pub(super) fn standards(params: &mut Value, text: &str) -> Result<()> {
    add_context(params, "tj-conventions", &replacing(text))
}

/// What a thread reads when its standards change to `text`, which is empty where no skill its project
/// selects is always on any more.
pub(super) fn replacing(text: &str) -> String {
    if text.is_empty() {
        return "Any standards TJ gave in full earlier in this conversation no longer apply."
            .to_owned();
    }
    format!("These project standards replace the previous TJ standards.\n{text}")
}

fn app_plugins(config: &mut Value, managed: &Managed) {
    if let Some(table) = config.as_object_mut() {
        if let Some(plugins) = table.get_mut("plugins") {
            relay::app_plugins(plugins, managed);
        }
        // Codex also accepts dotted overrides alongside whole tables.
        table.retain(|key, _| !named_plugin(key).is_some_and(|name| relay::managed(name, managed)));
    }
}

/// The plugin the dotted setting `key` is about, if any.
fn named_plugin(key: &str) -> Option<&str> {
    let name = key.strip_prefix("plugins.")?;
    let identity = name.strip_suffix(".enabled").unwrap_or(name);
    Some(identity.trim_matches(['"', '\'']))
}

/// The app server's own `args`, without the settings that choose a TJ copy of a plugin, and the
/// other plugins they name. They apply to every thread, whatever its project selects, so
/// [`configure`] turns off those a thread's project has pinned.
pub(super) fn arguments(args: Vec<String>) -> (Vec<String>, BTreeSet<String>) {
    let mut kept = Vec::with_capacity(args.len());
    let mut chosen = BTreeSet::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            kept.push(arg);
            break;
        }
        let setting = if matches!(arg.as_str(), "-c" | "--config") {
            args.next()
        } else {
            arg.strip_prefix("--config=")
                .or_else(|| arg.strip_prefix("-c"))
                .map(|setting| setting.trim_start_matches('=').to_owned())
        };
        match setting {
            Some(setting) => {
                if let Some(setting) = without_copies(setting, &mut chosen) {
                    kept.extend(["-c".to_owned(), setting]);
                }
            }
            None => kept.push(arg),
        }
    }
    kept.extend(args);
    (kept, chosen)
}

/// The `key=value` setting without TJ's copies, or `None` when nothing else is left of it. Every
/// other plugin it names goes into `chosen`.
fn without_copies(setting: String, chosen: &mut BTreeSet<String>) -> Option<String> {
    let Some((key, value)) = setting.split_once('=') else {
        return Some(setting);
    };
    let none = Managed::default();
    let mut keep = |identity: &str| {
        let kept = !relay::managed(identity, &none);
        if kept {
            chosen.insert(identity.to_owned());
        }
        kept
    };
    let key = key.trim();
    if let Some(identity) = named_plugin(key) {
        return keep(identity).then_some(setting);
    }
    if key != "plugins" {
        return Some(setting);
    }
    let Ok(mut table) = toml::from_str::<toml::Table>(&format!("plugins = {value}")) else {
        // Codex refuses it too, and says why.
        return Some(setting);
    };
    if let Some(plugins) = table.get_mut(key).and_then(toml::Value::as_table_mut) {
        plugins.retain(|identity, _| keep(identity));
    }
    table.get(key).map(|plugins| format!("{key}={plugins}"))
}

/// Fields whose contents belong to a tool, a server or the model, where a `cwd` is only a name.
const OPAQUE: [&str; 10] = [
    "additionalContext",
    "arguments",
    "dynamicTools",
    "env",
    "env_http_headers",
    "http_headers",
    "input",
    "inputSchema",
    "outputSchema",
    "shell_environment_policy",
];

pub(super) fn check_field(key: &str, value: &Value, trust: &Trust) -> Result<()> {
    // A server can have any name, such as "env" or "cwd".
    if let Some(server) = key.strip_prefix("mcp_servers.") {
        return match server.split_once('.') {
            Some((_, field)) => check_field(field, value, trust),
            None => check_paths(value, trust),
        };
    }
    // Codex also takes a setting's whole path as one dotted key.
    if value.is_null() || key.split('.').any(|part| OPAQUE.contains(&part)) {
        return Ok(());
    }
    match key {
        "cwd" => {
            trust.require(Path::new(value.as_str().ok_or("invalid cwd")?))?;
        }
        // The names in this table are the servers'.
        "mcp_servers" => {
            for server in value
                .as_object()
                .into_iter()
                .flat_map(|table| table.values())
            {
                check_paths(server, trust)?;
            }
        }
        // Codex loads the plugins or skills in these folders, and starts the plugins' servers.
        "selectedCapabilityRoots" | "extraRoots" => {
            if value.as_array().is_none_or(|roots| !roots.is_empty()) {
                return Err(format!(
                    "TJ chooses a thread's plugins and skills, so an app can't add folders of \
                     them with {key}"
                )
                .into());
            }
        }
        "cwds" => {
            for path in value.as_array().ok_or("invalid cwds")? {
                trust.require(Path::new(path.as_str().ok_or("invalid cwd")?))?;
            }
        }
        _ => check_paths(value, trust)?,
    }
    Ok(())
}

pub(super) fn check_paths(value: &Value, trust: &Trust) -> Result<()> {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                check_field(key, value, trust)?;
            }
        }
        Value::Array(values) => {
            for v in values {
                check_paths(v, trust)?;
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
    fn positional_input_cannot_offer_a_handoff() {
        let offer = format!("TJ handoff {}", Uuid::new_v4());
        let msg = json!({"method":"turn/start","params":{
            "threadId":Uuid::new_v4(),"input":[["text",offer]]
        }});
        assert!(Request::read(&msg).is_err());
    }

    #[test]
    fn only_text_input_can_name_a_handoff() {
        let id = Uuid::new_v4();
        let msg = json!({"method":"turn/start","params":{"threadId":id,"input":[
            {"type":"image","url":"https://example.org/image","text":"extension field"},
            {"type":0,"text":"invalid"},
            {"type":"text","text":"first user text","text_elements":[]}
        ]}});
        let Request::Turn { params } = Request::read(&msg).unwrap() else {
            panic!("expected a turn");
        };
        assert_eq!(params.target.thread_id, id);
        assert_eq!(
            params.input.iter().find_map(Input::text),
            Some("first user text")
        );
    }

    #[test]
    fn a_standards_update_preserves_the_apps_context() {
        let mut params =
            json!({"additionalContext":{"tj-conventions":"one","tj-conventions-":"two"}});
        standards(&mut params, "new rules").unwrap();
        let context = &params["additionalContext"];
        assert_eq!(context["tj-conventions"], "one");
        assert_eq!(context["tj-conventions-"], "two");
        assert!(
            context["tj-conventions--"]["value"]
                .as_str()
                .unwrap()
                .ends_with("new rules")
        );
    }

    #[test]
    fn a_thread_loaded_again_keeps_what_was_changed_since_the_app_opened_it() {
        let mut params = json!({
            "cwd":"/work", "model":"old", "approvalPolicy":"never",
            "config":{
                "model_reasoning_effort":"low", "approval_policy":"never",
                "sandbox_mode":"danger-full-access",
                "sandbox_workspace_write":{"network_access":true},
                "sandbox_workspace_write.network_access":true,
                "model_verbosity":"low", "mcp_servers.t3-code":{"url":"http://localhost"}
            }
        });
        keep_changed(&mut params);
        assert_eq!(
            params,
            json!({"cwd":"/work","config":{
                "model_verbosity":"low", "mcp_servers.t3-code":{"url":"http://localhost"}}})
        );
    }

    #[test]
    fn only_unrelated_app_plugin_overrides_survive() {
        let mut config = json!({
            "plugins": {
                "other@acme":{"enabled":true},
                "other@tj-0123456789abcdef-0000000007":{"enabled":true},
                "extra@elsewhere":{"enabled":true}
            },
            "plugins.other@acme.enabled":true,
            "plugins.\"quoted@acme\".enabled":true,
            "plugins.extra@elsewhere.enabled":true,
            "features.plugins":true
        });
        let managed = Managed::new(Some("acme".to_owned()), BTreeSet::new());
        app_plugins(&mut config, &managed);
        assert_eq!(
            config,
            json!({
                "plugins":{"extra@elsewhere":{"enabled":true}},
                "plugins.extra@elsewhere.enabled":true,
                "features.plugins":true
            })
        );
    }

    #[test]
    fn a_plugin_the_app_servers_own_arguments_choose_is_off_where_its_marketplace_is_pinned() {
        let args = [
            "-c",
            "plugins.\"notes@tj-0123456789abcdef-0000000007\".enabled=true",
            "app-server",
            "--config=plugins.other@acme.enabled=true",
            "-cmodel=\"x\"",
            "--config",
            "plugins={\"notes@tj-0123456789abcdef-0000000007\"={enabled=true},\"extra@elsewhere\"={enabled=true}}",
            "--",
            "-c",
            "plugins.last@acme.enabled=true",
        ];
        let (kept, chosen) = arguments(args.map(str::to_owned).to_vec());

        assert_eq!(
            kept,
            [
                "app-server",
                "-c",
                "plugins.other@acme.enabled=true",
                "-c",
                "model=\"x\"",
                "-c",
                "plugins={ \"extra@elsewhere\" = { enabled = true } }",
                "--",
                "-c",
                "plugins.last@acme.enabled=true",
            ]
        );
        for (pinned, off) in [
            (Some("acme"), json!({"other@acme":{"enabled":false}})),
            (None, Value::Null),
        ] {
            let managed = Managed::new(pinned.map(str::to_owned), BTreeSet::new());
            let settings = Settings {
                config: json!({}),
                managed: (&managed).into(),
                ..Settings::default()
            };
            let mut params = json!({});

            configure(&mut params, &settings, &chosen).unwrap();

            assert_eq!(params["config"]["plugins"], off);

            let mut malformed = json!({"config": {"plugins": []}});
            assert!(configure(&mut malformed, &settings, &chosen).is_err());
        }
    }

    #[test]
    fn a_cwd_counts_as_a_folder_only_where_codex_reads_one() {
        let [state, root] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let trust = Trust::new(state.path(), None, [".codex"]);
        // A folder with nothing an agent reads needs no yes.
        let read = root.path().join(".codex");
        std::fs::create_dir(&read).unwrap();
        std::fs::write(read.join("config.toml"), "").unwrap();
        for named in [
            json!({"dynamicTools":[{"inputSchema":{"properties":{"cwd":{"type":"string"}}}}]}),
            json!({"outputSchema":{"properties":{"cwd":{"type":"string"}}}}),
            json!({"config":{"mcp_servers":{"cwd":{"env":{"cwd":"anything"}}}}}),
            json!({"config":{"mcp_servers.tools.env":{"cwd":"anything"}}}),
            json!({"config":{"mcp_servers.cwd.command":"anything"}}),
            json!({"selectedCapabilityRoots":[]}),
            json!({"extraRoots":[]}),
            json!({"config":{"shell_environment_policy":{"set":{"cwd":"anything"}}}}),
        ] {
            assert!(check_paths(&named, &trust).is_ok(), "{named}");
        }
        for folder in [
            json!({"config":{"mcp_servers":{"tools":{"cwd":root.path()}}}}),
            json!({"config":{"mcp_servers.env":{"cwd":root.path()}}}),
            json!({"config":{"mcp_servers.env.cwd":root.path()}}),
            json!({"selectedCapabilityRoots":[{"id":"x","location":{"type":"environment",
                "environmentId":"local","path":root.path()}}]}),
            json!({"extraRoots":[root.path()]}),
            json!({"environments":[{"cwd":root.path()}]}),
            json!({"cwds":[root.path()]}),
        ] {
            assert!(check_paths(&folder, &trust).is_err(), "{folder}");
        }
    }

    #[test]
    fn an_apps_tables_and_tjs_dotted_settings_reach_codex_as_one_table() {
        let settings = Settings {
            config: json!({
                "features.plugins":true,
                "plugins":{"notes@tj-0123456789abcdef-0000000007":{"enabled":true}},
                "mcp_servers.tj.command":"/bin/tj",
                "mcp_servers.tj.args":["mcp"]
            }),
            ..Settings::default()
        };
        let mut params = json!({"config":{
            "features":{"plugins":false,"other":true},
            "plugins.extra@elsewhere.enabled":true,
            "mcp_servers":{"docs":{"command":"docs"},"tj":{"url":"http://localhost/other"}},
            "mcp_servers.docs.args":["serve"],
            "mcp_servers.tj.env":{"A":"1"},
            "model_reasoning_effort":"high"
        }});

        configure(&mut params, &settings, &BTreeSet::new()).unwrap();

        assert_eq!(
            params["config"],
            json!({
                "features":{"plugins":true,"other":true},
                "plugins":{
                    "notes@tj-0123456789abcdef-0000000007":{"enabled":true},
                    "extra@elsewhere":{"enabled":true}
                },
                "mcp_servers":{
                    "docs":{"command":"docs","args":["serve"]},
                    "tj":{"command":"/bin/tj","args":["mcp"]}
                },
                "model_reasoning_effort":"high"
            })
        );
    }

    #[test]
    fn a_feature_an_app_turns_on_stays_on_beside_tj_s_settings_of_it() {
        let settings = Settings {
            config: json!({"features.code_mode.direct_only_tool_namespaces":["mcp__tj"]}),
            ..Settings::default()
        };
        for (given, expected) in [
            (
                json!({"features":{"code_mode":true}}),
                json!({"features":{"code_mode":{
                    "enabled":true, "direct_only_tool_namespaces":["mcp__tj"]}}}),
            ),
            (
                json!({"features.code_mode":true}),
                json!({"features.code_mode.enabled":true,
                    "features.code_mode.direct_only_tool_namespaces":["mcp__tj"]}),
            ),
        ] {
            let mut params = json!({"config":given});
            configure(&mut params, &settings, &BTreeSet::new()).unwrap();
            assert_eq!(params["config"], expected);
        }
    }

    #[test]
    fn an_app_s_hooks_stay_before_tj_s_whose_trust_follows_their_new_places() {
        let group = |command: &str| json!({"hooks":[{"type":"command","command":command}]});
        let settings = Settings {
            config: json!({"hooks":{
                "PreToolUse":[group("tj")],
                "PostCompact":[group("tj")],
                "state":{
                    "/<session-flags>/config.toml:pre_tool_use:0:0":{"trusted_hash":"pre"},
                    "/<session-flags>/config.toml:post_compact:0:0":{"trusted_hash":"post"},
                    "notes@tj:hooks/hooks.json:pre_tool_use:0:0":{"trusted_hash":"plugin"}
                }
            }}),
            ..Settings::default()
        };
        let theirs = json!([group("one"), group("two")]);
        let state = json!({"/<session-flags>/config.toml:pre_tool_use:0:0":{"trusted_hash":"app"}});
        for config in [
            json!({"hooks":{"PreToolUse":theirs,"Stop":[group("stop")],"state":state}}),
            json!({"hooks":{"state":state},"hooks.PreToolUse":theirs,"hooks.Stop":[group("stop")]}),
        ] {
            let mut params = json!({"config":config});

            configure(&mut params, &settings, &BTreeSet::new()).unwrap();

            assert_eq!(
                params["config"],
                json!({"hooks":{
                    "PreToolUse":[group("one"),group("two"),group("tj")],
                    "PostCompact":[group("tj")],
                    "Stop":[group("stop")],
                    "state":{
                        "/<session-flags>/config.toml:pre_tool_use:0:0":{"trusted_hash":"app"},
                        "/<session-flags>/config.toml:pre_tool_use:2:0":{"trusted_hash":"pre"},
                        "/<session-flags>/config.toml:post_compact:0:0":{"trusted_hash":"post"},
                        "notes@tj:hooks/hooks.json:pre_tool_use:0:0":{"trusted_hash":"plugin"}
                    }
                }}),
                "{config}"
            );
        }
    }

    #[test]
    fn dotted_server_fields_preserve_other_permissions() {
        let mut config = json!({
            "mcp_servers.t3-code.url":"http://localhost:9000",
            "mcp_servers.t3-code.http_headers.Authorization":"test",
            "mcp_servers.t3-code.enabled_tools":["delegate_task","schedule_task"],
            "mcp_servers.t3-code.disabled_tools":["other"],
            "mcp_servers.t3-code-direct.url":"http://localhost:9001"
        });
        assert!(servers(&mut config).unwrap().0.is_some());
        let server = &config["mcp_servers.t3-code"];
        assert_eq!(server["enabled_tools"], json!(["schedule_task"]));
        assert!(
            server["disabled_tools"]
                .as_array()
                .unwrap()
                .contains(&json!("other"))
        );
        for name in app::SERVERS {
            assert!(
                config[format!("mcp_servers.{name}")]["disabled_tools"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("t3_thread_launch"))
            );
        }
    }

    #[test]
    fn both_servers_are_restricted_when_only_the_second_supplies_access() -> Result<()> {
        let server = json!({
            "enabled_tools": ["delegate_task", "schedule_task"],
            "disabled_tools": ["other", "create_threads"]
        });
        let mut config = json!({
            "shell_environment_policy.set.T3CODE_THREAD_ID": "sender",
            "mcp_servers.t3-code": server,
            "mcp_servers": {"t3-code-direct": server}
        });
        let direct = &mut config["mcp_servers"]["t3-code-direct"];
        direct["url"] = json!("http://localhost/mcp");
        direct["http_headers"] = json!({"Authorization": "Bearer fixture"});

        let (access, thread) = servers(&mut config)?;
        assert!(access.is_some());
        assert_eq!(thread.as_deref(), Some("sender"));
        for server in [
            &config["mcp_servers.t3-code"],
            &config["mcp_servers"]["t3-code-direct"],
        ] {
            assert_eq!(server["enabled_tools"], json!(["schedule_task"]));
            let disabled = server["disabled_tools"].as_array().expect("disabled tools");
            let expected = [
                "other",
                "create_threads",
                "delegate_task",
                "t3_thread_launch",
                "t3_thread_configure",
                "t3_thread_transfer",
            ];
            assert_eq!(disabled.len(), expected.len());
            for name in expected {
                assert!(disabled.iter().any(|tool| tool == name), "{name}");
            }
        }
        Ok(())
    }
}
