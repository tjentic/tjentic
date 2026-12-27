//! Tool restrictions keep delegation and model choice with TJ.

use serde_json::{Value, json};

use super::Access;
use crate::app::Result;

pub(super) const SERVERS: [&str; 2] = ["t3-code", "t3-code-direct"];
pub(super) const BLOCKED: [&str; 4] = [
    "delegate_task",
    "create_threads",
    "t3_thread_launch",
    "t3_thread_configure",
];

pub(super) fn configure(config: &mut Value) -> Result<Option<Access>> {
    let mut access = None;
    for name in SERVERS {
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
