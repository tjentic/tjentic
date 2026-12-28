//! Connects TJ sessions to T3 Code threads for presence checks and handoffs through the
//! sender's tool server.

mod model;
mod presence;
mod rpc;
mod tools;

use serde_json::{Value, json};

use super::{Open, Result};
use crate::{domain::session::Host, session::presence::Presence};

pub(super) const SESSION_VARIABLES: [&str; 2] = ["T3CODE_THREAD_ID", "T3CODE_CLI_PATH"];

const HOST: &str = "t3";

pub(super) fn current() -> Option<Host> {
    host(&std::env::var("T3CODE_THREAD_ID").ok()?)
}

pub(super) fn host(id: &str) -> Option<Host> {
    if id.is_empty() {
        return None;
    }
    Host::new(HOST, Some(id)).ok()
}

pub(super) fn thread(host: &Host) -> Option<&str> {
    (host.kind() == HOST)
        .then(|| host.id())
        .flatten()
        .filter(|id| !id.is_empty())
}

pub(super) fn presence(host: &Host) -> Option<Presence> {
    (host.kind() == HOST).then(|| {
        host.id()
            .and_then(presence::lookup)
            .unwrap_or(Presence::Unknown)
    })
}

/// T3 attributes messages from another thread even on the first turn. Only remove
/// its complete header, never search a quoted message or the conversation history.
pub(super) fn message(text: &str) -> Option<&str> {
    let (header, message) = text.split_once("\n\n")?;
    let sender = header
        .strip_prefix("[T3 Code: the agent in T3 thread \"")?
        .strip_suffix("\" sent this message, not the user.]")?;
    (!sender.is_empty() && !sender.contains(['\n', '"'])).then_some(message)
}

pub(super) fn denied() -> Vec<String> {
    tools::SERVERS
        .into_iter()
        .flat_map(|server| {
            tools::BLOCKED.map(|tool| format!("--disallowedTools=mcp__{server}__{tool}"))
        })
        .collect()
}

pub(super) fn configure(config: &mut Value) -> Result<(Option<Access>, Option<String>)> {
    let thread = config["shell_environment_policy.set.T3CODE_THREAD_ID"]
        .as_str()
        .map(str::to_owned);
    let access = tools::configure(config)?;
    Ok((access, thread))
}

pub(super) fn access(servers: &Value) -> Option<Access> {
    tools::SERVERS
        .iter()
        .find_map(|name| Access::read(&servers[name]))
}

/// Never serialised or logged. A chat's bearer header is valid only on its own local endpoint.
pub(super) struct Access {
    url: url::Url,
    authorization: String,
    session: Option<String>,
}

impl Access {
    pub(super) fn open(&mut self, request: &Open) -> Result<String> {
        self.initialize()?;
        let catalog = self.call(
            "orchestrator_capabilities",
            &json!({"search": request.model}),
        )?;
        let model = model::selection(&catalog, request)?;
        let result = if let Some(thread) = &request.recipient {
            self.call(
                "t3_thread_configure",
                &json!({"threadId": thread, "modelSelection": model}),
            )?;
            self.call(
                "t3_thread_send",
                &json!({
                    "threadId": thread,
                    "message": request.prompt,
                    "clientRequestId": request.id
                }),
            )?
        } else {
            // The caller's authenticated session supplies its project and local environment.
            self.call(
                "t3_thread_launch",
                &json!({
                    "title": request.title,
                    "message": request.prompt,
                    "clientRequestId": request.id,
                    "modelSelection": model,
                    "workspaceStrategy": {
                        "type": "existing_worktree",
                        "worktreePath": request.folder
                    }
                }),
            )?
        };
        Ok(result["threadId"]
            .as_str()
            .ok_or("T3 Code returned no thread")?
            .to_owned())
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
        for name in tools::SERVERS {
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

        let (access, thread) = configure(&mut config)?;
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
