//! Tracks one Claude conversation from initialization through the reply that confirms a
//! handoff.

use crate::{
    agents::relay::{
        self, Result,
        chat::{Chat, FirstTurn},
        stream::{Delivery, Handler},
    },
    app,
};
use serde_json::{Value, json};
use std::process::ExitCode;
use uuid::Uuid;

pub(super) struct Conversation<'a> {
    id: Uuid,
    chat: Chat<'a>,
    init: Option<Vec<String>>,
    own: String,
    pending: Option<FirstTurn>,
}

impl<'a> Conversation<'a> {
    pub(super) fn new(id: Uuid, chat: Chat<'a>, init: Vec<String>) -> Self {
        Self {
            id,
            chat,
            init: Some(init),
            own: Uuid::new_v4().to_string(),
            pending: None,
        }
    }
}

impl Handler for Conversation<'_> {
    fn agent(&mut self, msg: &Value) -> Result<Delivery> {
        if msg["type"] == "control_response" && msg["response"]["request_id"] == self.own {
            if msg["response"]["subtype"] == "error" {
                return refusal(self.id, "Claude refused TJ's initialization").map(Delivery::Stop);
            }
            return Ok(Delivery::Consumed);
        }
        if self.pending.is_some()
            && let Some(accepted) = acknowledged(msg, self.id)
        {
            // A refusal releases the reservation and permits another first turn.
            let turn = self.pending.take();
            if accepted && let Some(turn) = turn {
                self.chat.started(turn)?;
            }
        }
        Ok(Delivery::Pass)
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let mut msg = message?;
        let mut delivery = Delivery::Pass;
        if let Some(mut init) = self.init.take() {
            let initialize =
                msg["type"] == "control_request" && msg["request"]["subtype"] == "initialize";
            if initialize && let Some(prompt) = msg["request"]["appendSystemPrompt"].as_str() {
                init.push(prompt.to_owned());
            }
            init.push(self.chat.settings.instructions.clone());
            let text = init.join("\n\n");
            if initialize {
                msg["request"]["appendSystemPrompt"] = json!(text);
                return Ok(Delivery::Replace(msg));
            }
            delivery = Delivery::Prepend(json!({
                "type":"control_request", "request_id":self.own,
                "request":{"subtype":"initialize","appendSystemPrompt":text}
            }));
        }
        if msg["type"] == "control_request" && msg["request"]["subtype"] == "mcp_set_servers" {
            // The SDK can send (and replace) servers after initialization.
            self.chat.listen(app::access(&msg["request"]["servers"]))?;
        }
        if msg["type"] == "user" {
            if self.pending.is_some() {
                return refusal(self.id, "wait for Claude to start the handoff")
                    .map(Delivery::Stop);
            }
            let body = &msg["message"]["content"];
            let text = body.as_str().or_else(|| body[0]["text"].as_str());
            match self.chat.first_turn(text) {
                Ok(Some(turn)) if turn.has_handoff() => self.pending = Some(turn),
                // Ordinary stream input has no request ID or start reply.
                Ok(Some(turn)) => self.chat.started(turn)?,
                Ok(None) => {}
                Err(error) => return refusal(self.id, &error.to_string()).map(Delivery::Stop),
            }
        }
        Ok(delivery)
    }
}

// Initialization and tool traffic can precede the user message. Only a
// response from this conversation acknowledges its turn.
fn acknowledged(msg: &Value, id: Uuid) -> Option<bool> {
    if msg["session_id"] != id.to_string() || !msg["parent_tool_use_id"].is_null() {
        return None;
    }
    match msg["type"].as_str()? {
        "assistant" if msg["message"]["role"] == "assistant" => Some(msg["error"].is_null()),
        "result" => Some(msg["subtype"] == "success" && msg["is_error"] == false),
        _ => None,
    }
}

pub(super) fn refusal(id: Uuid, why: &str) -> Result<ExitCode> {
    relay::reply(&json!({
        "type":"result","subtype":"error_during_execution","is_error":true,
        "session_id":id,"uuid":Uuid::new_v4(),"duration_ms":0,"duration_api_ms":0,
        "num_turns":0,"total_cost_usd":0,"usage":{},"modelUsage":{},
        "permission_denials":[],"errors":[why],"result":why
    }))?;
    eprintln!("tj: {why}");
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reply_to_this_turn_can_accept_the_assignment() {
        let id = Uuid::new_v4();
        for msg in [
            json!({"type":"system","subtype":"init","session_id":id}),
            json!({"type":"assistant","message":{"role":"assistant"},"session_id":Uuid::new_v4()}),
            json!({"type":"assistant","message":{"role":"assistant"},"session_id":id,"parent_tool_use_id":"tool"}),
        ] {
            assert_eq!(acknowledged(&msg, id), None);
        }
        for (msg, accepted) in [
            (
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"session_id":id}),
                false,
            ),
            (
                json!({"type":"assistant","message":{"role":"assistant"},"error":"authentication_failed","session_id":id}),
                false,
            ),
            (
                json!({"type":"assistant","message":{"role":"assistant"},"session_id":id}),
                true,
            ),
            (
                json!({"type":"result","subtype":"success","is_error":false,"session_id":id}),
                true,
            ),
        ] {
            assert_eq!(acknowledged(&msg, id), Some(accepted));
        }
    }
}
