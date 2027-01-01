//! Tracks one Claude conversation from initialization through the reply that confirms a
//! handoff.

mod state;

use self::state::State;
use super::{Client, Control, Input, Point};
use crate::{
    agents::relay::{
        self, Result,
        stream::{Delivery, Handler},
        threads::{Opening, Threads, Update},
    },
    agents::trust::Trust,
    app,
};
use display_full_error::DisplayFullErrorExt as _;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use serde_with::{DefaultOnError, DeserializeFromStr, serde_as};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::{Command, ExitCode},
};
use strum::EnumString;
use uuid::Uuid;

/// Prepares a Claude for the chat with its project's skills and settings as they are now.
pub(super) type Open<'a> = dyn Fn(Point) -> Result<(Opening<'a>, Client)> + 'a;

pub(super) struct Conversation<'a> {
    id: Uuid,
    trust: &'a Trust,
    open: Box<Open<'a>>,
    threads: Threads<'a>,
    init: Option<(Vec<String>, String)>,
    /// TJ's own requests that Claude has yet to answer, by request ID.
    own: HashMap<String, Own>,
    state: State,
    /// Where another Claude would take it up.
    point: Point,
    /// What the app set in the Claude before this one, for this one.
    again: VecDeque<Value>,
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

/// A request of TJ's own.
#[derive(Clone, Copy)]
enum Own {
    Initialization,
    /// The permission mode of the Claude before this one.
    Mode,
    /// Another thing the app had set in that one.
    Setting,
}

impl Own {
    /// The one that `msg`, which the app sent before, now is.
    fn of(msg: &Value) -> Self {
        match msg["request"]["subtype"].as_str() {
            Some("initialize") => Self::Initialization,
            Some("set_permission_mode") => Self::Mode,
            _ => Self::Setting,
        }
    }

    /// Why the chat can't go on once Claude refused it, if it can't: it would run without its
    /// project's instructions, or be allowed more than the app shows.
    fn ends_chat(self) -> Option<&'static str> {
        match self {
            Self::Initialization => Some("Claude refused TJ's initialization"),
            Self::Mode => Some("Claude restarted and refused this chat's permission mode"),
            Self::Setting => None,
        }
    }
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
        open: Box<Open<'a>>,
        threads: Threads<'a>,
        instructions: (Vec<String>, String),
    ) -> Self {
        Self {
            id,
            trust,
            open,
            threads,
            init: Some(instructions),
            own: HashMap::new(),
            state: State::default(),
            point: Point::Asked,
            again: VecDeque::new(),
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
        let is_next = self.state.is_idle();
        match self.threads.turn(self.id, None, text.into_iter(), is_next) {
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
        self.state.send(identify(msg));
        Ok(None)
    }

    /// TJ's own initialization, unless something initialized this Claude.
    fn initialization(&mut self) -> Option<Value> {
        let (mut init, instructions) = self.init.take()?;
        init.push(instructions);
        let id = Uuid::new_v4().to_string();
        self.own.insert(id.clone(), Own::Initialization);
        Some(json!({
            "type":"control_request", "request_id":id,
            "request":{"subtype":"initialize","appendSystemPrompt":init.join("\n\n")}
        }))
    }

    /// Give this Claude the next of what the app set in the one before it, once it is initialized.
    fn give_again(&mut self) -> Result<Option<Delivery>> {
        let Some(mut msg) = self.again.pop_front() else {
            return Ok(None);
        };
        let own = Own::of(&msg);
        if !matches!(own, Own::Initialization)
            && let Some(first) = self.initialization()
        {
            self.again.push_front(msg);
            return Ok(Some(Delivery::Replace(first)));
        }
        let id = Uuid::new_v4().to_string();
        msg["request_id"] = json!(id);
        self.own.insert(id, own);
        Ok(Some(match self.app(Ok(msg.clone()))? {
            Delivery::Pass => Delivery::Replace(msg),
            delivery => delivery,
        }))
    }

    /// Refuse the control request `id` for `why`, to the app where that made it.
    fn refuse(&mut self, id: &str, why: &str) -> Result<Delivery> {
        let Some(own) = self.own.remove(id) else {
            relay::reply(&super::refused_control(&json!(id), why))?;
            return Ok(Delivery::Consumed);
        };
        if let Some(ends) = own.ends_chat() {
            return self.ended(ends).map(Delivery::Stop);
        }
        eprintln!("tj: Claude restarted without a setting of this chat: {why}");
        Ok(Delivery::Consumed)
    }

    /// Whether another Claude can take the place of this one now.
    fn is_resting(&self) -> bool {
        self.state.is_resting()
            && self.own.is_empty()
            && self.again.is_empty()
            && self.waiting.is_empty()
            && self.interrupts.is_empty()
            && !self.holds()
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
    #[serde(rename_all = "camelCase")]
    System {
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        subtype: Option<String>,
        #[serde(default)]
        #[serde_as(as = "DefaultOnError")]
        permission_mode: Option<String>,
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
    Completed,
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

    fn reopen(&mut self) -> Result<Option<Command>> {
        if !self.threads.due().any(|id| id == self.id) || !self.is_resting() {
            return Ok(None);
        }
        let folder = self.threads.folder(self.id).map(Path::to_path_buf);
        let folder = folder.ok_or("the chat has no folder")?;
        let (opening, client) = match (self.open)(self.point) {
            Ok(opened) => opened,
            Err(why) => {
                self.threads.restarted(self.id, Err(why));
                return Ok(None);
            }
        };
        self.threads.restarted(self.id, Ok(()));
        self.threads.close(self.id);
        self.threads
            .opened(opening, Ok((self.id, folder)), None, client.access)?;
        self.init = Some(client.instructions);
        self.again = self.state.take().into();
        Ok(Some(client.command))
    }

    fn ready(&mut self) -> Result<Option<Delivery>> {
        if let Some(delivery) = self.give_again()? {
            return Ok(Some(delivery));
        }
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
        let Ok(output) = Output::read(msg) else {
            return Ok(Delivery::Pass);
        };
        self.state.hear(&output);
        if self.state.is_running() {
            self.point = Point::LastTurn;
        }
        if let Output::ControlResponse { response } = &output
            && self.own.contains_key(&response.request_id)
        {
            // Check the optional payload after correlation so an invalid reply stays private.
            if matches!(response.subtype, Outcome::Success)
                && response.error.is_none()
                && msg["response"].get("response").is_none_or(Value::is_object)
            {
                self.own.remove(&response.request_id);
                return Ok(Delivery::Consumed);
            }
            let why = msg["response"]["error"]
                .as_str()
                .unwrap_or("it was refused");
            return self.refuse(&response.request_id, why);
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
        if let Input::ControlCancelRequest { request_id } = &input {
            self.state.withdraw(request_id);
        }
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
                return self.refuse(request_id, &why);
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
            let kept = request.changes_process().then(|| msg.clone());
            self.state.ask(request_id.clone(), kept);
            if matches!(request, Control::ApplyFlagSettings {}) {
                // The project selects these, whatever the app's own settings say.
                if let Some(plugins) = msg["request"]["settings"].get_mut("enabledPlugins") {
                    relay::app_plugins(plugins);
                }
                return Ok(Delivery::Replace(msg));
            }
        }
        if let Input::ControlRequest {
            request: Control::Initialize { prompt },
            ..
        } = &input
            && let Some((mut init, instructions)) = self.init.take()
        {
            init.extend(prompt.clone());
            init.push(instructions);
            msg["request"]["appendSystemPrompt"] = json!(init.join("\n\n"));
            return Ok(Delivery::Replace(msg));
        }
        let initialization = self.initialization();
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
            let unnamed = msg["uuid"].is_null();
            if let Some(code) = self.user(&mut msg)? {
                return Ok(Delivery::Stop(code));
            }
            identified = (unnamed || self.pending.is_some()).then_some(msg);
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

    fn control(id: &Value, response: &Value) -> Value {
        let mut answer = json!({"type":"control_response","response":response});
        answer["response"]["request_id"] = id.clone();
        answer
    }

    #[test]
    fn a_restarted_claude_that_refuses_a_setting_ends_the_chat_only_where_that_loosens_it() {
        for (request, ends) in [
            (json!({"subtype":"set_permission_mode","mode":"plan"}), true),
            (json!({"subtype":"set_model","model":"retired"}), false),
        ] {
            let trust = Trust::new(Path::new("/state"), None, [""; 0]);
            let open: Box<Open<'_>> = Box::new(|_| Err("only a restart opens another".into()));
            let id = Uuid::new_v4();
            let mut chat =
                Conversation::new(id, &trust, open, Threads::default(), Default::default());
            chat.again = [json!({"type":"control_request","request":request})].into();
            let mut given = || {
                let Some(Delivery::Replace(given)) = chat.ready().unwrap() else {
                    panic!("Claude was given nothing for {request}");
                };
                let is_last = given["request"] == request;
                let answer = if is_last {
                    json!({"subtype":"error","error":"no such thing"})
                } else {
                    json!({"subtype":"success"})
                };
                let told = chat.agent(&control(&given["request_id"], &answer)).unwrap();
                (given["request"]["subtype"].clone(), told)
            };

            let (first, told) = given();
            assert_eq!(
                first, "initialize",
                "the app gave this Claude no instructions"
            );
            assert!(matches!(told, Delivery::Consumed));
            let (second, told) = given();
            assert_eq!(second, request["subtype"]);
            assert_eq!(matches!(told, Delivery::Stop(_)), ends, "{request}");
            assert!(chat.own.is_empty());
        }
    }

    #[test]
    fn a_message_claude_never_started_on_leaves_nothing_to_go_on_after() {
        let trust = Trust::new(Path::new("/state"), None, [""; 0]);
        let open: Box<Open<'_>> = Box::new(|_| Err("only a restart opens another".into()));
        let id = Uuid::new_v4();
        let mut chat = Conversation::new(id, &trust, open, Threads::default(), Default::default());
        for (uuid, stage, goes_on) in [("one", "cancelled", false), ("two", "started", true)] {
            chat.state.send(uuid.to_owned());
            chat.agent(&json!({"type":"command_lifecycle","session_id":id,
                "command_uuid":uuid,"state":stage}))
                .unwrap();
            assert_eq!(chat.point == Point::LastTurn, goes_on, "{stage}");
        }
    }

    /// Whether each message TJ holds is still held once Claude answers an interrupt with
    /// `response`, and what the app then reads.
    fn interrupt(cancel_queued: bool, response: &Value) -> (Vec<bool>, Value) {
        let trust = Trust::new(Path::new("/state"), None, [""; 0]);
        let id = Uuid::new_v4();
        let open: Box<Open<'_>> = Box::new(|_| Err("only a restart opens another".into()));
        let mut chat = Conversation::new(id, &trust, open, Threads::default(), Default::default());
        chat.init = None;
        chat.failing = true;
        for uuid in ["first", "second"] {
            let held = json!({"type":"user","uuid":uuid,"message":{"role":"user","content":uuid}});
            assert!(matches!(chat.app(Ok(held)).unwrap(), Delivery::Consumed));
        }
        chat.app(Ok(json!({"type":"control_request","request_id":"stop",
            "request":{"subtype":"interrupt","cancel_queued":cancel_queued}})))
            .unwrap();
        let answer = control(&json!("stop"), response);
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
