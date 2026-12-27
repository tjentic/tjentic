//! Check folders named in app-server parameters and apply TJ's settings to a request.
use crate::{
    agents::{
        relay::{self, Result, Settings},
        trust::Trust,
    },
    app,
};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn configure(
    params: &mut Value,
    settings: &Settings,
) -> Result<(Option<app::Access>, Option<String>)> {
    let config = &mut params["config"];
    if config.is_null() {
        *config = json!({});
    }
    if !config.is_object() {
        return Err("Codex config must be an object".into());
    }
    app_plugins(config);
    let (access, host) = servers(config)?;
    for (k, v) in settings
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
        [own, &settings.instructions]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    Ok((access, host))
}

/// Codex accepts both nested tables and dotted configuration overrides.
fn servers(config: &mut Value) -> Result<(Option<app::Access>, Option<String>)> {
    let thread = config[format!("shell_environment_policy.set.{}", app::THREAD_ID)]
        .as_str()
        .map(str::to_owned);
    let mut access = None;
    for name in app::SERVERS {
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

/// Codex rebuilds developer instructions at compaction. Until then send
/// changed standards once, alongside the app's own context.
pub(super) fn standards(params: &mut Value, text: &str) -> Result<()> {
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
    let update = format!("These project standards replace the previous TJ standards.\n{text}");
    context.insert(key, json!({"kind":"application", "value":update}));
    Ok(())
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

pub(super) fn check_field(key: &str, value: &Value, trust: &Trust) -> Result<()> {
    if value.is_null() {
        return Ok(());
    }
    match key {
        "cwd" => {
            trust.require(Path::new(value.as_str().ok_or("invalid cwd")?))?;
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
            ];
            assert_eq!(disabled.len(), expected.len());
            for name in expected {
                assert!(disabled.iter().any(|tool| tool == name), "{name}");
            }
        }
        Ok(())
    }
}
