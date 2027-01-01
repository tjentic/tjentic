//! Tracks one Claude conversation from initialization through the reply that confirms a
//! handoff.

use super::{Control, Input};
use crate::{
    agents::relay::{
        self, Result,
        stream::{Delivery, Handler},
        threads::{Threads, Update},
    },
    agents::trust::Trust,
    app,
    domain::plugin::Managed,
};
use display_full_error::DisplayFullErrorExt as _;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use serde_with::{DefaultOnError, DeserializeFromStr, serde_as};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::ExitCode,
};
use strum::EnumString;
use uuid::Uuid;

pub(super) struct Conversation<'a> {
    id: Uuid,
    trust: &'a Trust,
    threads: Threads<'a>,
    managed: Managed,
    init: Option<(Vec<String>, String)>,
    own: Option<String>,
    pending: Option<Carrier>,
    /// Whether Claude has yet to end a turn that failed. It names the error first, and then the
    /// turn's result, which would otherwise be taken for the next turn's.
    failing: bool,
    /// What the user sent while Claude had yet to start on a handoff, or to end the turn that
    /// failed to.
    waiting: VecDeque<Value>,
    /// The interrupts Claude has yet to answer that came while messages were held, by request ID.
    interrupts: HashMap<String, Interrupt>,
}

/// What an interrupt does to the messages TJ holds once Claude grants it.
enum Interrupt {
    /// It leaves them held.
    Keep,
    /// It drops those with these UUIDs.
    Cancel(Vec<String>),
}

/// The message that carries a handoff, until Claude answers it or drops it.
struct Carrier {
    turn: Update,
    uuid: String,
    /// Whether a turn took the message in. That turn's result then settles the handoff.
    started: bool,
}

impl<'a> Conversation<'a> {
    pub(super) fn new(
        id: Uuid,
        trust: &'a Trust,
        threads: Threads<'a>,
        managed: Managed,
        init: Vec<String>,
        instructions: String,
    ) -> Self {
        Self {
            id,
            trust,
            threads,
            managed,
            init: Some((init, instructions)),
            own: None,
            pending: None,
            failing: false,
            waiting: VecDeque::new(),
            interrupts: HashMap::new(),
        }
    }

    /// Whether the next message has to wait.
    fn holds(&self) -> bool {
        self.pending.is_some()
            || self.failing
            || self
                .interrupts
                .values()
                .any(|interrupt| matches!(interrupt, Interrupt::Cancel(_)))
    }

    /// The chat ended for `why`, and with it what the user sent meanwhile.
    fn ended(&self, why: &str) -> Result<ExitCode> {
        if self.waiting.is_empty() {
            return refusal(self.id, why);
        }
        refusal(
            self.id,
            &format!("{why}. Claude never got what you sent since, so send that again too"),
        )
    }

    /// Prepare for the user message `msg`. A refusal ends the chat with the code returned.
    fn user(&mut self, msg: &mut Value) -> Result<Option<ExitCode>> {
        let text = Block::first_text(&msg["message"]["content"]);
        match self.threads.turn(self.id, None, text.into_iter()) {
            Ok(Some(turn)) if turn.has_handoff() => {
                self.pending = Some(Carrier {
                    turn,
                    uuid: identify(msg),
                    started: false,
                });
            }
            // Ordinary stream input has no request ID or start reply.
            Ok(Some(turn)) => self.threads.confirm(turn, Ok(()))?,
            Ok(None) => {}
            Err(error) => return self.ended(&error.display_full().to_string()).map(Some),
        }
        Ok(None)
    }

    /// Follow the message `uuid` to `stage`. Claude can answer a withdrawal with
    /// `"cancelled":false` and still drop the message, so only its stage says what became of it.
    fn follow(&mut self, uuid: &str, stage: &Stage) {
        let Some(carrier) = self.pending.as_mut().filter(|carrier| carrier.uuid == uuid) else {
            return;
        };
        match stage {
            Stage::Started => carrier.started = true,
            Stage::Cancelled | Stage::Discarded | Stage::Refused if !carrier.started => {
                if let Some(carrier) = self.pending.take() {
                    self.threads.withdraw(&carrier.turn);
                }
            }
            _ => {}
        }
    }

    /// Have Claude's `answer` to `interrupt` cover the messages TJ holds too. One that Claude
    /// refused, or answered with no list to add them to, drops none of them.
    fn settle(&mut self, interrupt: Interrupt, answer: &mut Value) {
        let list = match interrupt {
            Interrupt::Keep => "still_queued",
            Interrupt::Cancel(_) => "cancelled",
        };
        let Some(listed) = answer
            .pointer_mut("/response/response")
            .and_then(Value::as_object_mut)
            .and_then(|receipt| {
                receipt
                    .entry(list)
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
            })
        else {
            return;
        };
        let held = self.waiting.iter().map(|held| held["uuid"].clone());
        let Interrupt::Cancel(cancelled) = interrupt else {
            listed.extend(held);
            return;
        };
        let is_cancelled = |uuid: &Value| cancelled.iter().any(|cancelled| uuid == cancelled);
        listed.extend(held.filter(is_cancelled));
        self.waiting.retain(|held| !is_cancelled(&held["uuid"]));
    }
}

/// The UUID of the user message `msg`, which gets one when the app gave it none. Claude says what
/// becomes of a message only by its UUID.
fn identify(msg: &mut Value) -> String {
    if let Some(uuid) = msg["uuid"].as_str() {
        return uuid.to_owned();
    }
    let uuid = Uuid::new_v4().to_string();
    msg["uuid"] = json!(uuid);
    uuid
}

#[serde_as]
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Output<'a> {
    ControlResponse {
        response: Reply,
    },
    Assistant {
        session_id: Uuid,
        parent_tool_use_id: Option<IgnoredAny>,
        agent_id: Option<IgnoredAny>,
        aborted: Option<IgnoredAny>,
        message: Message,
        error: Option<IgnoredAny>,
    },
    Result {
        session_id: Uuid,
        parent_tool_use_id: Option<IgnoredAny>,
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        subtype: Outcome,
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        is_error: Option<bool>,
        #[serde(default, borrow)]
        #[serde_as(as = "DefaultOnError")]
        result: Option<&'a str>,
        #[serde(default = "TerminalReason::omitted")]
        #[serde_as(as = "DefaultOnError")]
        terminal_reason: TerminalReason,
    },
    CommandLifecycle {
        session_id: Uuid,
        command_uuid: String,
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        state: Stage,
    },
    #[serde(other)]
    Other,
}

/// How far Claude has got with a message. `Other` includes the stages TJ has no use for.
#[derive(Default, EnumString, DeserializeFromStr)]
#[strum(serialize_all = "snake_case")]
enum Stage {
    Started,
    Cancelled,
    Discarded,
    Refused,
    #[default]
    #[strum(disabled)]
    Other,
}

#[serde_as]
#[derive(Deserialize)]
struct Reply {
    request_id: String,
    // Keep the ID even when Claude sends an unreadable outcome.
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    subtype: Outcome,
    error: Option<IgnoredAny>,
}

#[derive(Default, EnumString, DeserializeFromStr)]
#[strum(serialize_all = "snake_case")]
enum Outcome {
    Success,
    Error,
    #[default]
    Unknown,
}

// Claude can report success even when the query loop aborted. A local command
// bypasses the loop and omits the reason entirely.
#[derive(Default, EnumString, DeserializeFromStr)]
#[strum(serialize_all = "snake_case")]
enum TerminalReason {
    Completed,
    #[strum(disabled)]
    Omitted,
    #[default]
    Other,
}

impl TerminalReason {
    fn omitted() -> Self {
        Self::Omitted
    }
}

#[serde_as]
#[derive(Deserialize)]
struct Message {
    role: Role,
    // A synthetic error still releases the reservation without usable content.
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    content: Option<Vec<IgnoredAny>>,
}

// A nested Serde tag can also be a numeric variant index.
#[derive(EnumString, DeserializeFromStr)]
#[strum(serialize_all = "snake_case")]
enum Role {
    Assistant,
    User,
}

impl<'a> Output<'a> {
    fn read(msg: &'a Value) -> serde_json::Result<Self> {
        // Serde accepts positional arrays for both tagged messages and nested structs.
        if !msg.is_object() {
            return Ok(Self::Other);
        }
        let output = Self::deserialize(msg)?;
        match output {
            Self::Assistant { .. } if !msg["message"].is_object() => Ok(Self::Other),
            Self::ControlResponse { .. } if !msg["response"].is_object() => Ok(Self::Other),
            _ => Ok(output),
        }
    }

    fn acknowledged(&self, id: Uuid) -> Option<bool> {
        match self {
            Self::Assistant {
                session_id,
                parent_tool_use_id: None,
                agent_id: None,
                aborted: None,
                message:
                    Message {
                        role: Role::Assistant,
                        content,
                    },
                error,
            } if *session_id == id => match (error, content) {
                (Some(_), _) => Some(false),
                (None, Some(_)) => Some(true),
                (None, None) => None,
            },
            Self::Result {
                session_id,
                parent_tool_use_id: None,
                subtype,
                is_error,
                result,
                terminal_reason,
            } if *session_id == id => Some(
                matches!(subtype, Outcome::Success)
                    && *is_error == Some(false)
                    && result.is_some()
                    && matches!(
                        terminal_reason,
                        TerminalReason::Completed | TerminalReason::Omitted
                    ),
            ),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block<'a> {
    Text {
        text: &'a str,
    },
    #[serde(other)]
    Other,
}

impl<'a> Block<'a> {
    fn first_text(content: &'a Value) -> Option<&'a str> {
        if let Some(text) = content.as_str() {
            return Some(text);
        }
        let first = content
            .as_array()?
            .first()
            .filter(|block| block.is_object())?;
        match Self::deserialize(first).ok()? {
            Self::Text { text } => Some(text),
            Self::Other => None,
        }
    }
}

impl Handler for Conversation<'_> {
    fn preparing(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn ready(&mut self) -> Result<Option<Delivery>> {
        if self.holds() {
            return Ok(None);
        }
        let Some(mut msg) = self.waiting.front().cloned() else {
            return Ok(None);
        };
        // It waits until it can go, so that a refusal counts it among what Claude never got.
        if let Some(code) = self.user(&mut msg)? {
            return Ok(Some(Delivery::Stop(code)));
        }
        self.waiting.pop_front();
        Ok(Some(Delivery::Replace(msg)))
    }

    fn agent(&mut self, msg: &Value) -> Result<Delivery> {
        if self.own.is_none() && !self.holds() && self.interrupts.is_empty() {
            return Ok(Delivery::Pass);
        }
        let Ok(output) = Output::read(msg) else {
            return Ok(Delivery::Pass);
        };
        if let Output::ControlResponse { response } = &output
            && self.own.as_ref() == Some(&response.request_id)
        {
            self.own = None;
            // Check the optional payload after correlation so an invalid reply stays private.
            if matches!(response.subtype, Outcome::Success)
                && response.error.is_none()
                && msg["response"].get("response").is_none_or(Value::is_object)
            {
                return Ok(Delivery::Consumed);
            }
            return self
                .ended("Claude refused TJ's initialization")
                .map(Delivery::Stop);
        }
        if let Output::ControlResponse { response } = &output
            && let Some(interrupt) = self.interrupts.remove(&response.request_id)
        {
            let mut answer = msg.clone();
            if matches!(response.subtype, Outcome::Success) && response.error.is_none() {
                self.settle(interrupt, &mut answer);
            }
            return Ok(Delivery::Replace(answer));
        }
        if self.failing {
            self.failing = !matches!(
                output,
                Output::Result { session_id, parent_tool_use_id: None, .. } if session_id == self.id
            );
        } else if let Output::CommandLifecycle {
            session_id,
            command_uuid,
            state,
        } = &output
        {
            if *session_id == self.id {
                self.follow(command_uuid, state);
            }
        } else if self.pending.is_some()
            && let Some(accepted) = output.acknowledged(self.id)
        {
            // A refusal releases the reservation. The assignment stays in the conversation, so
            // the next turn reserves it again.
            let carrier = self.pending.take();
            self.failing = !accepted && matches!(output, Output::Assistant { .. });
            if accepted
                && let Some(carrier) = carrier
                && let Err(error) = self.threads.confirm(carrier.turn, Ok(()))
            {
                return self
                    .ended(&error.display_full().to_string())
                    .map(Delivery::Stop);
            }
        }
        Ok(Delivery::Pass)
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery> {
        let mut msg = message?;
        let Ok(input) = Input::read(&msg) else {
            relay::reply(&super::refused_control(
                &msg["request_id"],
                super::UNREADABLE,
            ))?;
            return Ok(Delivery::Consumed);
        };
        if let Input::ControlRequest {
            request_id,
            request,
        } = &input
        {
            let refused = match request {
                Control::SetCwd {} | Control::ClaimSession {} | Control::RegisterRepoRoot {} => {
                    Some("TJ can't give an open Claude chat another project folder. Open a new chat there".to_owned())
                }
                Control::ReloadPlugins { add_plugins } => add_plugins
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|plugin| plugin["path"].as_str())
                    .find_map(|path| super::require_plugin(self.trust, Path::new(path)).err())
                    .map(|error| error.to_string()),
                Control::ApplyFlagSettings {} if self.init.is_some() => {
                    Some("initialize the chat before changing its settings".to_owned())
                }
                _ => None,
            };
            if let Some(why) = refused {
                relay::reply(&super::refused_control(&json!(request_id), &why))?;
                return Ok(Delivery::Consumed);
            }
            if let Control::CancelAsyncMessage { message_uuid } = request
                && let Some(at) = self.waiting.iter().position(|held| {
                    held["uuid"]
                        .as_str()
                        .is_some_and(|id| id.eq_ignore_ascii_case(message_uuid))
                })
            {
                self.waiting.remove(at);
                let answer = json!({"cancelled":true,"message_uuid":message_uuid});
                relay::reply(&super::granted_control(request_id, &answer))?;
                return Ok(Delivery::Consumed);
            }
            if let Control::Interrupt { cancel_queued } = request
                && !self.waiting.is_empty()
            {
                let interrupt = if *cancel_queued == json!(true) {
                    Interrupt::Cancel(self.waiting.iter_mut().map(identify).collect())
                } else {
                    Interrupt::Keep
                };
                self.interrupts.insert(request_id.clone(), interrupt);
            }
            if matches!(request, Control::ApplyFlagSettings {}) {
                // The project selects these, whatever the app's own settings say.
                if let Some(plugins) = msg["request"]["settings"].get_mut("enabledPlugins") {
                    relay::app_plugins(plugins, &self.managed);
                }
                return Ok(Delivery::Replace(msg));
            }
        }
        let mut initialization = None;
        if let Some((mut init, instructions)) = self.init.take() {
            if let Input::ControlRequest {
                request: Control::Initialize { prompt },
                ..
            } = input
            {
                init.extend(prompt);
                init.push(instructions);
                msg["request"]["appendSystemPrompt"] = json!(init.join("\n\n"));
                return Ok(Delivery::Replace(msg));
            }
            self.own = Some(Uuid::new_v4().to_string());
            init.push(instructions);
            initialization = Some(json!({
                "type":"control_request", "request_id":self.own,
                "request":{"subtype":"initialize","appendSystemPrompt":init.join("\n\n")}
            }));
        }
        if let Input::ControlRequest {
            request: Control::McpSetServers { servers },
            ..
        } = &input
        {
            self.threads.listen(self.id, app::access(servers))?;
        }
        let mut identified = None;
        if matches!(input, Input::User) {
            // Until Claude starts on a handoff, it isn't known whose work the next message is about.
            if self.preparing() || self.holds() {
                identify(&mut msg);
                self.waiting.push_back(msg);
                return Ok(Delivery::Consumed);
            }
            if let Some(code) = self.user(&mut msg)? {
                return Ok(Delivery::Stop(code));
            }
            // It carries a handoff, so it has a UUID by now.
            identified = self.pending.is_some().then_some(msg);
        }
        Ok(match (initialization, identified) {
            (Some(initialization), msg) => Delivery::Prepend(initialization, msg),
            (None, Some(msg)) => Delivery::Replace(msg),
            (None, None) => Delivery::Pass,
        })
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

    /// Whether each message TJ holds is still held once Claude answers an interrupt with
    /// `response`, and what the app then reads.
    fn interrupt(cancel_queued: bool, response: &Value) -> (Vec<bool>, Value) {
        let trust = Trust::new(Path::new("/state"), None, [""; 0]);
        let id = Uuid::new_v4();
        let mut chat = Conversation::new(
            id,
            &trust,
            Threads::default(),
            Managed::default(),
            vec![],
            String::new(),
        );
        chat.init = None;
        chat.failing = true;
        for uuid in ["first", "second"] {
            let held = json!({"type":"user","uuid":uuid,"message":{"role":"user","content":uuid}});
            assert!(matches!(chat.app(Ok(held)).unwrap(), Delivery::Consumed));
        }
        chat.app(Ok(json!({"type":"control_request","request_id":"stop",
            "request":{"subtype":"interrupt","cancel_queued":cancel_queued}})))
            .unwrap();
        let mut answer = json!({"type":"control_response","response":response});
        answer["response"]["request_id"] = json!("stop");
        let Delivery::Replace(told) = chat.agent(&answer).unwrap() else {
            panic!("the app never got Claude's answer");
        };
        let is_held = |uuid| chat.waiting.iter().any(|held| held["uuid"] == uuid);
        (["first", "second"].map(is_held).into(), told)
    }

    #[test]
    fn a_granted_interrupt_says_what_became_of_the_held_messages() {
        let (held, told) = interrupt(
            true,
            &json!({"subtype":"success","response":{"cancelled":["claude's"]}}),
        );
        assert_eq!(held, [false; 2]);
        assert_eq!(
            told["response"]["response"]["cancelled"],
            json!(["claude's", "first", "second"])
        );

        let (held, told) = interrupt(
            false,
            &json!({"subtype":"success","response":{"still_queued":["claude's"]}}),
        );
        assert_eq!(held, [true; 2]);
        assert_eq!(
            told["response"]["response"]["still_queued"],
            json!(["claude's", "first", "second"])
        );
    }

    #[test]
    fn a_refused_interrupt_drops_no_held_message() {
        for response in [
            json!({"subtype":"error","error":"not now"}),
            json!({"subtype":"success"}),
            json!({"subtype":"success","response":null}),
            json!({"subtype":"success","response":{"cancelled":7}}),
        ] {
            let (held, mut told) = interrupt(true, &response);

            assert_eq!(held, [true; 2], "{response}");
            told["response"]
                .as_object_mut()
                .unwrap()
                .remove("request_id");
            assert_eq!(told["response"], response);
        }
    }

    #[test]
    fn only_a_leading_text_block_can_offer_a_handoff() {
        let text = json!({"type":"text","text":"first","extra":42});
        let image = json!({"type":"image","text":"metadata"});
        let offer = format!("TJ handoff {}", Uuid::new_v4());
        assert_eq!(Block::first_text(&json!([["text", offer]])), None);
        assert_eq!(Block::first_text(&json!([text, image])), Some("first"));
        assert_eq!(Block::first_text(&json!([image, text])), None);
        assert_eq!(
            Block::first_text(&json!([{"type":0,"text":"invalid"}])),
            None
        );
    }

    #[test]
    fn assistant_content_can_be_empty_or_thinking_only_but_must_be_an_array() {
        let id = Uuid::new_v4();
        let mut msg = json!({"type":"assistant","session_id":id,"parent_tool_use_id":null,
            "message":{"role":"assistant","extra":42}});
        assert_eq!(Output::read(&msg).unwrap().acknowledged(id), None);
        for content in [Value::Null, json!(false), json!(""), json!({})] {
            msg["message"]["content"] = content;
            assert_eq!(Output::read(&msg).unwrap().acknowledged(id), None);
        }
        for content in [
            json!([]),
            json!([{"type":"thinking","thinking":"considering","signature":"signed"}]),
            json!([{"type":"future","extra":true}]),
        ] {
            msg["message"]["content"] = content;
            assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(true));
        }
    }

    #[test]
    fn even_an_empty_successful_result_must_be_text() {
        let id = Uuid::new_v4();
        let mut msg = json!({"type":"result","subtype":"success","session_id":id,
            "is_error":false,"structured_output":{"extra":true}});
        assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(false));
        for result in [json!(false), Value::Null, json!(0), json!([]), json!({})] {
            msg["result"] = result;
            assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(false));
        }
        for result in ["", "answer"] {
            msg["result"] = json!(result);
            assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(true));
        }
    }

    #[test]
    fn a_success_with_a_terminal_reason_needs_a_completed_query() {
        let id = Uuid::new_v4();
        let mut msg = json!({"type":"result","session_id":id,"subtype":"success",
            "is_error":false,"result":"","extra":true});
        assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(true));
        msg["terminal_reason"] = json!("completed");
        assert_eq!(Output::read(&msg).unwrap().acknowledged(id), Some(true));
        for reason in [
            json!("aborted_streaming"),
            json!("aborted_tools"),
            json!("turn_setup_failed"),
            json!("api_error"),
            json!("budget_exhausted"),
            json!("omitted"),
            json!("future"),
            json!(0),
            json!({"completed":null}),
            Value::Null,
        ] {
            msg["terminal_reason"] = reason;
            assert_eq!(
                Output::read(&msg).unwrap().acknowledged(id),
                Some(false),
                "{msg}"
            );
        }
    }

    #[test]
    fn only_a_reply_to_this_turn_can_accept_the_assignment() {
        let id = Uuid::new_v4();
        for msg in [
            json!(["result", id, null, "success", false, "ok"]),
            json!(["assistant", id, null, null, null, {"role":"assistant","content":[]}, null]),
            json!({"type":1,"message":{"role":"assistant","content":[]},"session_id":id}),
            json!({"type":2,"result":"ok","subtype":"success","is_error":false,"session_id":id}),
            json!({"type":"result","result":"ok","subtype":"success","is_error":false,"session_id":Uuid::new_v4()}),
            json!({"type":"result","result":"ok","subtype":"success","is_error":false,"session_id":id,"parent_tool_use_id":"tool"}),
            json!({"type":"assistant","message":{"role":"assistant","content":[]},"session_id":id,"agent_id":"child"}),
            json!({"type":"assistant","message":{"role":"assistant","content":[]},"session_id":id,"aborted":true}),
            json!({"type":"assistant","message":["assistant",[]],"session_id":id}),
            json!({"type":"assistant","message":{"role":0,"content":[]},"session_id":id}),
            json!({"type":"system","subtype":"init","session_id":id}),
            json!({"type":"assistant","message":{"role":"user","content":[]},"session_id":id}),
            json!({"type":"assistant","message":{"role":"assistant","content":[]},"session_id":Uuid::new_v4()}),
            json!({"type":"assistant","message":{"role":"assistant","content":[]},"session_id":id,"parent_tool_use_id":"tool"}),
        ] {
            assert_eq!(
                Output::read(&msg).ok().and_then(|msg| msg.acknowledged(id)),
                None,
                "{msg}"
            );
        }
        for msg in [
            json!({"type":"result","result":"ok","subtype":"future","is_error":false,"session_id":id}),
            json!({"type":"result","result":"ok","subtype":"success","session_id":id}),
            json!({"type":"result","result":"ok","subtype":"success","is_error":true,"session_id":id}),
            json!({"type":"result","subtype":"error_during_execution","is_error":true,"session_id":id}),
            json!({"type":"assistant","message":{"role":"assistant"},"error":"authentication_failed","session_id":id}),
        ] {
            assert_eq!(
                Output::read(&msg).unwrap().acknowledged(id),
                Some(false),
                "{msg}"
            );
        }
    }
}
