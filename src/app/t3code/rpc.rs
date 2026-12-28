//! Connects the relay to a T3 Code thread's local MCP endpoint and matches tool replies to
//! requests.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Access, tools::Call};
use crate::app::Result;

const PROTOCOL_VERSION: &str = "2025-06-18";

impl Access {
    pub(in crate::app) fn read(server: &Value) -> Option<Self> {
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

    pub(super) fn initialize(&mut self) -> Result<()> {
        self.session = None;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "tj", "version": env!("CARGO_PKG_VERSION")}
            }
        }))?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(())
    }

    pub(super) fn call(&mut self, call: &Call<'_>) -> Result<Value> {
        let name = call.tool().name();
        let result = self.send(&json!({
            "jsonrpc": "2.0",
            "id": uuid::Uuid::new_v4(),
            "method": "tools/call",
            "params": {"name": name, "arguments": call}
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
                .header("MCP-Protocol-Version", PROTOCOL_VERSION);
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
}
