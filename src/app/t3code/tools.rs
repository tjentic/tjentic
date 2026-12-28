//! Configures T3 Code's tool servers so the relay controls the lane and model for delegated
//! work.

use serde_json::{Value, json};

use super::Access;
use crate::app::Result;

pub(super) const SERVERS: [&str; 2] = ["t3-code", "t3-code-direct"];

// Calling these tools directly would let an agent bypass TJ's lane and model selection.
pub(super) const BLOCKED: [&str; 4] = [
    "delegate_task",
    "create_threads",
    "t3_thread_launch",
    "t3_thread_configure",
];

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

pub(super) fn configure(config: &mut Value) -> Result<Option<Access>> {
    let mut access = None;
    for name in SERVERS {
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
            access = Access::read(server);
        }
        if let Some(allow) = server
            .get_mut("enabled_tools")
            .and_then(Value::as_array_mut)
        {
            allow.retain(|v| !BLOCKED.contains(&v.as_str().unwrap_or_default()));
        }
        let mut deny = server["disabled_tools"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for tool in BLOCKED {
            if !deny.iter().any(|v| v == tool) {
                deny.push(json!(tool));
            }
        }
        server["disabled_tools"] = json!(deny);
    }
    Ok(access)
}
