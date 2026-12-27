//! T3 Code thread identity and activity. A quiet thread is still open until settled or archived.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use serde::Deserialize;

use crate::{
    agents::codex::wire::Model,
    command::Group,
    domain::{
        client::{Client, Family},
        session::Terminal,
    },
    session::presence::Presence,
};

pub(super) const SESSION_VARIABLES: [&str; 2] = ["T3CODE_THREAD_ID", "T3CODE_CLI_PATH"];

const HOST: &str = "t3";

pub(crate) fn current() -> Option<Terminal> {
    let id = std::env::var("T3CODE_THREAD_ID")
        .ok()
        .filter(|id| !id.is_empty())?;
    Some(Terminal::new(HOST, Some(&id)).expect("t3 is a valid host name"))
}

#[derive(Deserialize)]
struct Reply {
    thread: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    thread_id: String,
    archived: bool,
    settled: bool,
    // A missing field is not evidence that the thread has no active run.
    #[serde(deserialize_with = "Option::deserialize")]
    active_run_id: Option<String>,
}

/// Only a matching reply from the host can release an item. Never use a title, branch or
/// shared pull request to infer which thread owns a conversation.
pub(crate) fn presence(host: &Terminal) -> Option<Presence> {
    (host.kind() == HOST).then(|| host.id().and_then(lookup).unwrap_or(Presence::Unknown))
}

fn lookup(id: &str) -> Option<Presence> {
    if id.is_empty() || id.starts_with('-') {
        return None;
    }
    // Outside an app thread use the launcher installed by T3 Code, never a repository's PATH.
    let path = match std::env::var_os("T3CODE_CLI_PATH") {
        Some(path) => PathBuf::from(path),
        None => std::env::home_dir()?
            .join(".t3/bin")
            .join(format!("t3{}", std::env::consts::EXE_SUFFIX)),
    };
    if !path.is_absolute() {
        return None;
    }
    let mut command = Command::new(path);
    command
        .args(["thread", "show", id, "--messages", "0", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = Group::new(command)
        .spawn()
        .ok()?
        .output_until(Duration::from_secs(5), &AtomicBool::new(false))
        .ok()??;
    if !output.status.success() {
        return None;
    }
    let thread = serde_json::from_slice::<Reply>(&output.stdout).ok()?.thread;
    if thread.thread_id != id {
        return None;
    }
    Some(
        if thread.active_run_id.is_none() && (thread.settled || thread.archived) {
            Presence::Closed
        } else {
            Presence::Running
        },
    )
}

use super::{Open, Result};
use serde_json::{Value, json};

const SERVERS: [&str; 2] = ["t3-code", "t3-code-direct"];
const BLOCKED: [&str; 4] = [
    "delegate_task",
    "create_threads",
    "t3_thread_launch",
    "t3_thread_configure",
];

/// T3 attributes messages from another thread even on the first turn. Only remove
/// its complete header, never search a quoted message or the conversation history.
pub(super) fn message(text: &str) -> Option<&str> {
    let (header, message) = text.split_once("\n\n")?;
    let sender = header
        .strip_prefix("[T3 Code: the agent in T3 thread \"")?
        .strip_suffix("\" sent this message, not the user.]")?;
    (!sender.is_empty() && !sender.contains(['\n', '"'])).then_some(message)
}

pub(super) fn thread(host: &Terminal) -> Option<&str> {
    (host.kind() == HOST)
        .then(|| host.id())
        .flatten()
        .filter(|id| !id.is_empty())
}

pub(super) fn host(id: &str) -> Option<Terminal> {
    if id.is_empty() {
        return None;
    }
    Terminal::new(HOST, Some(id)).ok()
}
pub(super) fn denied() -> Vec<String> {
    SERVERS
        .into_iter()
        .flat_map(|server| BLOCKED.map(|tool| format!("--disallowedTools=mcp__{server}__{tool}")))
        .collect()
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

pub(super) fn configure(config: &mut Value) -> Result<(Option<super::Access>, Option<String>)> {
    let thread = config["shell_environment_policy.set.T3CODE_THREAD_ID"]
        .as_str()
        .map(str::to_owned);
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
            access = Access::read(server).map(super::Access);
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
    Ok((access, thread))
}
pub(super) fn access(servers: &Value) -> Option<Access> {
    SERVERS.iter().find_map(|name| Access::read(&servers[name]))
}

/// Never serialised or logged. A chat's bearer header is valid only on its own local endpoint.
pub(super) struct Access {
    url: url::Url,
    authorization: String,
    session: Option<String>,
}
impl Access {
    fn read(server: &Value) -> Option<Self> {
        let url = url::Url::parse(server["url"].as_str()?).ok()?;
        if url.scheme() != "http" || !matches!(url.host_str()?, "127.0.0.1" | "[::1]" | "localhost")
        {
            return None;
        }
        let authorization = ["http_headers", "headers"]
            .into_iter()
            .find_map(|key| server[key]["Authorization"].as_str())?
            .to_owned();
        Some(Self {
            url,
            authorization,
            session: None,
        })
    }

    fn send(&mut self, body: &Value) -> Result<Value> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        let mut post = agent
            .post(self.url.as_str())
            .header("Authorization", &self.authorization)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        if let Some(id) = &self.session {
            post = post
                .header("Mcp-Session-Id", id)
                .header("MCP-Protocol-Version", "2025-06-18");
        }
        let mut response = post
            .send(body.to_string().as_bytes())
            .map_err(|_| "T3 Code's local tool server did not answer")?;
        if let Some(value) = response.headers().get("mcp-session-id") {
            self.session = Some(value.to_str()?.to_owned());
        }
        if body.get("id").is_none() {
            return Ok(Value::Null);
        }
        let text = response.body_mut().read_to_string()?;
        let reply: Value = serde_json::from_str(&text).or_else(|_| {
            let data = text
                .lines()
                .filter_map(|s| s.strip_prefix("data:"))
                .find(|s| serde_json::from_str::<Value>(s).is_ok_and(|v| v["id"] == body["id"]))
                .unwrap_or("");
            serde_json::from_str(data)
        })?;
        if reply["id"] != body["id"] || reply.get("error").is_some() {
            return Err("T3 Code refused the request".into());
        }
        Ok(reply["result"].clone())
    }
    fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let result = self.send(&json!({
            "jsonrpc":"2.0", "id":uuid::Uuid::new_v4(), "method":"tools/call",
            "params":{"name":name,"arguments":args}
        }))?;
        let result: rmcp::model::CallToolResult = serde_json::from_value(result)?;
        if result.is_error == Some(true) {
            return Err(format!("T3 Code refused {name}").into());
        }
        result
            .structured_content
            .or_else(|| {
                result
                    .content
                    .first()?
                    .as_text()
                    .and_then(|t| serde_json::from_str(&t.text).ok())
            })
            .ok_or_else(|| format!("T3 Code returned no result for {name}").into())
    }
    pub(super) fn open(&mut self, request: &Open) -> Result<String> {
        self.session = None;
        self.send(&json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{
                "protocolVersion":"2025-06-18","capabilities":{},
                "clientInfo":{"name":"tj","version":env!("CARGO_PKG_VERSION")}
            }
        }))?;
        self.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        let catalog = self.call(
            "orchestrator_capabilities",
            &json!({"search":request.model}),
        )?;
        let model = selection(&catalog, request)?;
        let result =
            if let Some(thread) = &request.recipient {
                self.call(
                    "t3_thread_configure",
                    &json!({"threadId":thread,"modelSelection":model}),
                )?;
                self.call(
                "t3_thread_send",
                &json!({"threadId":thread,"message":request.prompt,"clientRequestId":request.id}),
            )?
            } else {
                // The caller's authenticated session supplies its project and local environment.
                self.call("t3_thread_launch", &json!({
                "title":request.title, "message":request.prompt,
                "clientRequestId":request.id, "modelSelection":model,
                "workspaceStrategy":{"type":"existing_worktree","worktreePath":request.folder}
            }))?
            };
        Ok(result["threadId"]
            .as_str()
            .ok_or("T3 Code returned no thread")?
            .to_owned())
    }
}

fn selection(catalog: &Value, request: &Open) -> Result<Value> {
    let providers = catalog["providers"]
        .as_array()
        .ok_or("T3 Code returned no providers")?;
    let choices: Vec<_> = providers
        .iter()
        .filter(|p| {
            p["driverKind"]
                .as_str()
                .is_some_and(|s| s.trim_end_matches("Agent") == request.agent)
        })
        .collect();
    let provider = match choices.as_slice() {
        [] => return Err(format!("T3 Code has no {} provider", request.agent).into()),
        [only] => *only,
        _ => choices
            .iter()
            .copied()
            .find(|p| p["providerInstanceId"] == catalog["inheritedProviderInstanceId"])
            .ok_or_else(|| {
                format!(
                    "choose one T3 Code provider: {}",
                    choices
                        .iter()
                        .filter_map(|p| p["providerInstanceId"].as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?,
    };
    let models = provider["models"]
        .as_array()
        .ok_or("T3 Code returned no models")?;
    let family = Family::parse(&request.model, Client::parse(&request.agent)?)?;
    let model = models
        .iter()
        .filter_map(|m| release(m["id"].as_str()?, family).map(|version| (version, m)))
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, model)| model)
        .ok_or_else(|| format!("T3 Code offers no {}", request.model))?;
    let effort = model["options"]
        .as_array()
        .and_then(|opts| {
            opts.iter().find(|o| {
                matches!(o["id"].as_str(), Some("effort" | "reasoningEffort"))
                    && o["values"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == &request.effort))
            })
        })
        .and_then(|o| o["id"].as_str())
        .ok_or("T3 Code cannot use this lane's effort")?;
    Ok(
        json!({"instanceId":provider["providerInstanceId"],"model":model["id"],"options":{(effort):request.effort}}),
    )
}

fn release(id: &str, family: Family) -> Option<Vec<u32>> {
    match family.client() {
        Client::Codex => Model {
            model: id.to_owned(),
        }
        .release(family),
        Client::Claude if id == family.to_string() => Some(Vec::new()),
        Client::Claude => id
            .strip_prefix(&format!("claude-{family}-"))?
            .split('-')
            .map(|part| part.parse().ok())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_server_fields_preserve_other_permissions() {
        let mut config = json!({
            "mcp_servers.t3-code.url":"http://localhost:9000",
            "mcp_servers.t3-code.http_headers.Authorization":"test",
            "mcp_servers.t3-code.enabled_tools":["delegate_task","schedule_task"],
            "mcp_servers.t3-code.disabled_tools":["other"],
            "mcp_servers.t3-code-direct.url":"http://localhost:9001"
        });
        assert!(configure(&mut config).unwrap().0.is_some());
        let server = &config["mcp_servers.t3-code"];
        assert_eq!(server["enabled_tools"], json!(["schedule_task"]));
        assert!(
            server["disabled_tools"]
                .as_array()
                .unwrap()
                .contains(&json!("other"))
        );
        for name in SERVERS {
            assert!(
                config[format!("mcp_servers.{name}")]["disabled_tools"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("t3_thread_launch"))
            );
        }
    }

    #[test]
    fn only_a_release_of_the_requested_family_matches() {
        assert_eq!(release("gpt-5.10-terra", Family::Terra), Some(vec![5, 10]));
        assert_eq!(release("gpt-5.10-terra-mini", Family::Terra), None);
        assert_eq!(release("fable", Family::Fable), Some(vec![]));
        assert_eq!(release("claude-fable-5-2", Family::Fable), Some(vec![5, 2]));
        assert_eq!(release("claude-fable-5-2-mini", Family::Fable), None);
        assert_eq!(release("other-fable-5-2", Family::Fable), None);
    }
}
