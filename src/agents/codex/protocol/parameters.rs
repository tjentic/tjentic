//! Checks the folders and settings in a Codex request before applying the project's standards.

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
    let (access, host) = app::configure(config)?;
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

// Only a thread opening carries Codex overrides. In that table the
// server name and environment keys are arbitrary, including "cwd".
pub(super) fn check_overrides(config: &Value, trust: &Trust) -> Result<()> {
    if let Some(fields) = config.as_object() {
        for (name, value) in fields {
            if let Some((_, field @ ("cwd" | "cwds"))) = name
                .strip_prefix("mcp_servers.")
                .and_then(|path| path.split_once('.'))
            {
                check_field(field, value, trust)?;
            }
        }
    }
    Ok(())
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
}
