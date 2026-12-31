//! One private stdio connection. Unlike a session's short request/response calls, a
//! pass must keep reading notifications and remain interruptible even while writing.

mod history;

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use serde_with::{DeserializeAs, serde_as};

use super::profile::Thread;
use crate::{
    domain::review::ports::PassError,
    processes::child::{Child, Seat},
    review::{JsonObject, POLL, Pass, adapter::Unavailable, unreadable},
};

const INVALID: &str =
    "Codex sent an unexpected or incomplete response. Retry with the pinned client";
const PROGRAM: &str = "codex app-server";

pub(super) struct Server<'a> {
    pass: &'a Pass,
    started: Instant,
    limit: Duration,
    child: Child,
    input: Option<Sender<Vec<u8>>>,
    output: Receiver<String>,
    next: u64,
    routing_update: bool,
    limits_update: bool,
    thread: Option<Thread>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<u64>,
    method: Option<String>,
    result: Option<Value>,
    params: Option<Value>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct RpcFailure {
    data: Option<InputFailure>,
}

#[derive(Deserialize)]
struct InputFailure {
    input_error_code: Option<InputCode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InputCode {
    InputTooLarge,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct ProgressKind {
    item: ItemKind,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ItemKind {
    ContextCompaction,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct TurnOutcome {
    turn: Outcome,
}

#[derive(Deserialize)]
struct Outcome {
    error: Option<ClientFailure>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientFailure {
    codex_error_info: Option<FailureCode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum FailureCode {
    ContextWindowExceeded,
    #[serde(other)]
    Other,
}

impl Message {
    // Outside a turn, an unsolicited reply or any turn evidence is invalid.
    fn check_idle(&self) -> Result<(), PassError> {
        if self.id.is_some()
            || matches!(
                self.method.as_deref(),
                Some(
                    "turn/started"
                        | "item/agentMessage/delta"
                        | "turn/completed"
                        | "item/started"
                        | "item/completed"
                        | "rawResponseItem/completed"
                )
            )
        {
            return Err(unreadable("response")(INVALID));
        }
        Ok(())
    }

    fn check_context(&self) -> Result<(), PassError> {
        let compacted = || {
            unreadable("review input")(
                "Codex compacted the review context. Split the change and retry",
            )
        };
        if let Some(error) = &self.error
            && error.is_object()
            && error.get("data").is_some_and(Value::is_object)
            && let Ok(failure) = RpcFailure::deserialize(error)
            && matches!(
                failure.data.and_then(|data| data.input_error_code),
                Some(InputCode::InputTooLarge)
            )
        {
            return Err(unreadable("review input")(
                "the input exceeds the Codex client limit. Split the change and retry",
            ));
        }
        let params = self.params.as_ref().filter(|value| value.is_object());
        let outcome = match self.method.as_deref() {
            Some("thread/compacted") => return Err(compacted()),
            Some("item/started" | "item/completed") => {
                if let Some(ProgressKind {
                    item: ItemKind::ContextCompaction,
                }) = params.and_then(|value| ProgressKind::deserialize(value).ok())
                {
                    return Err(compacted());
                }
                None
            }
            Some("error") => params
                .filter(|p| p.get("error").is_some_and(Value::is_object))
                .and_then(|value| Outcome::deserialize(value).ok()),
            Some("turn/completed") => params
                .filter(|p| {
                    p.get("turn").is_some_and(Value::is_object)
                        && p.pointer("/turn/error").is_some_and(Value::is_object)
                })
                .and_then(|value| TurnOutcome::deserialize(value).ok())
                .map(|result| result.turn),
            _ => None,
        };
        if matches!(
            outcome
                .and_then(|value| value.error)
                .and_then(|error| error.codex_error_info),
            Some(FailureCode::ContextWindowExceeded)
        ) {
            return Err(unreadable("review input")(
                "the complete change does not fit the model context. Split the change and retry",
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    turn: Turn,
    review_thread_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnEvent {
    thread_id: String,
    turn: Turn,
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    status: String,
    error: Option<Value>,
    items: Vec<Item>,
}

impl Turn {
    fn is_in_progress(&self) -> bool {
        !self.id.is_empty() && self.status == "inProgress" && self.error.is_none()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    thread_id: String,
    turn_id: String,
    item: Item,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Item {
    AgentMessage { text: String, phase: Option<Phase> },
    EnteredReviewMode {},
    ExitedReviewMode { review: String },
    UserMessage {},
    Reasoning {},
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    thread_id: String,
    turn_id: String,
    item: Response,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    AdditionalTools {
        tools: Vec<Namespace>,
    },
    Message {
        role: Role,
        content: Content,
        status: Option<String>,
        phase: Option<Phase>,
    },
    Reasoning {},
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Commentary,
    PartialAnswer,
    FinalAnswer,
}

#[derive(Deserialize)]
struct Namespace {
    name: String,
    tools: Vec<Tool>,
}

#[derive(Deserialize)]
struct Tool {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Developer,
    User,
    Assistant,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Text {
    InputText { text: String },
    OutputText { text: String },
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub(super) struct Content(Vec<Text>);

impl Content {
    fn matches_input(&self, expected: &str) -> bool {
        matches!(self.0.as_slice(), [Text::InputText { text }] if text == expected)
    }

    fn is_instruction(&self) -> bool {
        !self.0.is_empty()
            && self
                .0
                .iter()
                .all(|part| matches!(part, Text::InputText { .. }))
    }
}

impl Namespace {
    // This built-in prompt is unavailable in Default and native review modes.
    fn check(&self) -> Result<(), PassError> {
        if self.name != "functions"
            || self
                .tools
                .iter()
                .any(|tool| tool.name != "request_user_input")
        {
            return Err(unreadable("review")(INVALID));
        }
        Ok(())
    }
}

/// The built-in review returns this document before Codex formats it for display.
/// Codex also accepts arbitrary prose as an exited review, so require the document.
#[serde_as]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Native {
    #[serde_as(as = "Vec<JsonObject>")]
    findings: Vec<Finding>,
    overall_correctness: String,
    overall_explanation: String,
    overall_confidence_score: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finding {
    title: String,
    body: String,
    confidence_score: f64,
    priority: Option<u8>,
    #[serde(deserialize_with = "JsonObject::deserialize_as")]
    code_location: Location,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    absolute_file_path: String,
    #[serde(deserialize_with = "JsonObject::deserialize_as")]
    line_range: Lines,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines {
    start: u32,
    end: u32,
}

impl Native {
    fn check(&self) -> bool {
        matches!(
            self.overall_correctness.as_str(),
            "patch is correct" | "patch is incorrect"
        ) && !self.overall_explanation.trim().is_empty()
            && (0.0..=1.0).contains(&self.overall_confidence_score)
            && self.findings.iter().all(|finding| {
                !finding.title.trim().is_empty()
                    && !finding.body.trim().is_empty()
                    && (0.0..=1.0).contains(&finding.confidence_score)
                    && finding.priority.is_none_or(|priority| priority <= 3)
                    && !finding.code_location.absolute_file_path.trim().is_empty()
                    && finding.code_location.line_range.start > 0
                    && finding.code_location.line_range.end
                        >= finding.code_location.line_range.start
            })
    }
}

impl<'a> Server<'a> {
    pub(super) fn start(
        pass: &'a Pass,
        mut command: Command,
        started: Instant,
    ) -> Result<Self, PassError> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = Child::start(command, Seat::Apart).map_err(|source| PassError::Start {
            program: PROGRAM.into(),
            source: source.into(),
        })?;
        let (mut stdin, stdout) = child
            .take_pipes()
            .ok_or_else(|| unreadable("pipes")(INVALID))?;
        let (input, writes) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            for line in writes {
                if stdin.write_all(&line).is_err() {
                    break;
                }
            }
        });
        let (lines, output) = mpsc::sync_channel(16);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            child,
            pass,
            input: Some(input),
            output,
            started,
            limit: pass.deadline.min(Duration::from_secs(60)),
            next: 0,
            routing_update: false,
            limits_update: false,
            thread: None,
        };
        let _: Value = server.call("initialize", &json!({
            "clientInfo":{"name":"tjentic", "title":"TJentic", "version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}
        }))?;
        server.send(Self::encode(&json!({"method":"initialized"}))?)?;
        Ok(server)
    }

    fn remaining(&self) -> Result<Duration, PassError> {
        if self.pass.interrupted.load(Ordering::SeqCst) {
            return Err(PassError::Interrupted);
        }
        self.limit
            .checked_sub(self.started.elapsed())
            .ok_or_else(|| PassError::Timeout {
                program: PROGRAM.into(),
                limit: self.limit,
            })
    }

    fn encode(message: &Value) -> Result<Vec<u8>, PassError> {
        let mut line = serde_json::to_vec(message).map_err(unreadable("request"))?;
        line.push(b'\n');
        Ok(line)
    }

    fn send(&self, line: Vec<u8>) -> Result<(), PassError> {
        self.remaining()?;
        self.input
            .as_ref()
            .ok_or_else(|| unreadable("request")(INVALID))?
            .send(line)
            .map_err(|_| unreadable("request")(INVALID))
    }

    pub(super) fn take_routing_update(&mut self) -> bool {
        std::mem::take(&mut self.routing_update)
    }

    /// Include notifications already queued behind the last setup reply.
    /// No request is outstanding here, so no reply or turn can be accepted.
    pub(super) fn allowance_changed(&mut self) -> Result<bool, PassError> {
        while !self.limits_update && !self.routing_update {
            let Ok(line) = self.output.try_recv() else {
                break;
            };
            self.remaining()?;
            if let Some(message) = self.process(&line)? {
                message.check_idle()?;
            }
        }
        Ok(self.limits_update || self.routing_update)
    }

    pub(super) fn bind_thread(&mut self, thread: Thread) {
        self.thread = Some(thread);
    }

    pub(super) fn thread_id(&self) -> Result<&str, PassError> {
        self.thread
            .as_ref()
            .map(|thread| thread.id.as_str())
            .ok_or_else(|| unreadable("review")(INVALID))
    }

    fn read(&mut self) -> Result<Message, PassError> {
        loop {
            let remaining = self.remaining()?;
            match self.output.recv_timeout(remaining.min(POLL)) {
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(unreadable("response")(INVALID));
                }
                Ok(line) => {
                    if let Some(message) = self.process(&line)? {
                        return Ok(message);
                    }
                }
            }
        }
    }

    fn process(&mut self, line: &str) -> Result<Option<Message>, PassError> {
        // Never quote the wire or Codex's own errors. They may carry account details.
        let message: Message = decode(line)?;
        message.check_context()?;
        if message.error.is_some()
            || message.id.is_some() == message.method.is_some()
            || matches!(
                message.method.as_deref(),
                Some("error" | "model/rerouted" | "configWarning" | "thread/environment/connected")
            )
        {
            return Err(unreadable("response")(INVALID));
        }
        // This private connection has just one ephemeral thread. Check
        // updates here, including while awaiting inventory or account
        // replies before sending any of the change.
        if message.method.as_deref() == Some("thread/settings/updated") {
            if !self
                .thread
                .as_ref()
                .zip(message.params.as_ref())
                .is_some_and(|(thread, update)| thread.confirms(update))
            {
                return Err(unreadable("response")(INVALID));
            }
            return Ok(None);
        }
        if message.method.as_deref() == Some("account/rateLimits/updated") {
            // This notification is sparse. Only a fresh read can confirm
            // included usage for the selected account and model.
            self.limits_update = true;
            return Ok(None);
        }
        if message.method.as_deref() == Some("account/updated") {
            // Initial routing discovery can finish after sign-in. No other
            // account event guarantees that the authenticated owner is unchanged.
            let update = message
                .params
                .ok_or_else(|| unreadable("response")(INVALID))?;
            if update.get("reason").and_then(Value::as_str) != Some("workspaceRoutingReady")
                || update
                    .get("authMode")
                    .is_some_and(|mode| !mode.is_null() && mode != "chatgpt")
            {
                return Err(unreadable("response")(INVALID));
            }
            self.routing_update = true;
            return Ok(None);
        }
        Ok(Some(message))
    }

    fn prepare_request(&self, method: &str, params: &Value) -> Result<Vec<u8>, PassError> {
        self.remaining()?;
        Self::encode(&json!({"id":self.next + 1,"method":method,"params":params}))
    }

    fn submit_request(&mut self, line: Vec<u8>) -> Result<(), PassError> {
        self.send(line)?;
        self.next += 1;
        Ok(())
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<(), PassError> {
        self.submit_request(self.prepare_request(method, params)?)
    }

    pub(super) fn call<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<T, PassError> {
        if method == "account/rateLimits/read" {
            self.limits_update = false;
        }
        self.request(method, params)?;
        self.response(|_| Err(unreadable("response")(INVALID)))
    }

    fn response<T: DeserializeOwned>(
        &mut self,
        mut on_start: impl FnMut(Message) -> Result<(), PassError>,
    ) -> Result<T, PassError> {
        loop {
            let message = self.read()?;
            if message.id == Some(self.next) {
                return decode_value(message.result);
            }
            if message.method.as_deref() == Some("turn/started") {
                on_start(message)?;
                continue;
            }
            message.check_idle()?;
        }
    }

    fn dispatch(
        &mut self,
        method: &str,
        params: &Value,
        mut authorize: impl FnMut(&mut Self) -> Result<(), PassError>,
    ) -> Result<(), PassError> {
        // History confirmation and serialization can both take time. Drain
        // updates immediately before submission. A refresh consumes request
        // IDs, so discard the prepared line and check again with its new ID.
        loop {
            let line = self.prepare_request(method, params)?;
            if !self.allowance_changed()? {
                self.submit_request(line)?;
                return Ok(());
            }
            authorize(self)?;
        }
    }

    pub(super) fn run(
        mut self,
        prompt: &str,
        schema: Option<&str>,
        reference: impl FnOnce() -> Result<Vec<Content>, PassError>,
        mut authorize: impl FnMut(&mut Self) -> Result<(), PassError>,
        recheck: impl FnOnce(&mut Self) -> Result<(), Unavailable>,
    ) -> Result<String, PassError> {
        let thread = self.thread_id()?.to_owned();
        authorize(&mut self)?;
        // Confirm injected input within the existing local setup budget.
        let mut verified_history = false;
        let prompt = if schema.is_some() {
            let (earlier, last) = history::StandardsPrompt(prompt).split();
            if !earlier.is_empty() {
                let instructions = reference()?;
                self.history(&thread, &earlier, &instructions, &mut authorize)?;
                verified_history = true;
            }
            last
        } else {
            prompt
        };
        let (method, params) = match schema {
            None => (
                "review/start",
                json!({
                    "threadId":thread, "delivery":"inline",
                    "target":{"type":"custom","instructions":prompt}
                }),
            ),
            Some(schema) => (
                "turn/start",
                json!({
                    "threadId":thread, "environments":[],
                    "input":[{"type":"text","text":prompt}], "outputSchema":decode::<Value>(schema)?
                }),
            ),
        };
        self.dispatch(method, &params, authorize)?;
        self.limit = self.pass.deadline;
        let failed = || unreadable("review")(INVALID);
        // The listener may announce the turn before the start RPC replies.
        // Replay that single notification once we know the authoritative ID.
        let mut early = None;
        let started: Started = self.response(|event| {
            if early.replace(event).is_some() {
                return Err(failed());
            }
            Ok(())
        })?;
        // Native review/start can include a user display item. Only the raw
        // stream proves what Codex actually received.
        let display =
            schema.is_none() && matches!(started.turn.items.as_slice(), [Item::UserMessage {}]);
        if !started.turn.is_in_progress()
            || (!started.turn.items.is_empty() && !display)
            || started.review_thread_id.as_deref() != schema.is_none().then_some(thread.as_str())
        {
            return Err(failed());
        }
        let answer = collect(
            &thread,
            &started.turn.id,
            prompt,
            schema.is_none(),
            verified_history,
            || early.take().map_or_else(|| self.read(), Ok),
        )?;
        // Wait for turn completion before issuing another request, so no
        // intervening stream event can be lost to an account lookup.
        if self.take_routing_update() {
            recheck(&mut self).map_err(|_| failed())?;
        }
        drop(self.input.take());
        loop {
            let left = self.remaining()?;
            match self.child.try_wait().map_err(|_| failed())? {
                Some(status) if status.success() => break,
                Some(_) => return Err(failed()),
                None => thread::sleep(POLL.min(left)),
            }
        }
        Ok(answer)
    }
}

// Codex can emit a display summary for malformed output. Match the original message,
// the native mode events and successful completion to the very same request. The
// native subtask has a separate turn/started ID, so use the root ID from review/start.
fn collect(
    thread: &str,
    turn: &str,
    prompt: &str,
    native: bool,
    verified_history: bool,
    mut next: impl FnMut() -> Result<Message, PassError>,
) -> Result<String, PassError> {
    let failed = || unreadable("review")(INVALID);
    let mut announced = false;
    let mut entered = false;
    let mut exited = None;
    let mut original = None;
    let mut saw_prompt = false;
    let mut summary = None;
    let answer = loop {
        let event = next()?;
        match event.method.as_deref() {
            Some("item/agentMessage/delta") if !saw_prompt => return Err(failed()),
            Some("turn/started") => {
                let start: TurnEvent = decode_value(event.params)?;
                if announced
                    || start.thread_id != thread
                    || !start.turn.is_in_progress()
                    || !start.turn.items.is_empty()
                    || (!native && start.turn.id != turn)
                {
                    return Err(failed());
                }
                announced = true;
            }
            Some(method @ ("item/started" | "item/completed")) => {
                let progress: Progress = decode_value(event.params)?;
                if progress.thread_id != thread || progress.turn_id != turn {
                    return Err(failed());
                }
                match progress.item {
                    Item::AgentMessage { .. } if !saw_prompt => return Err(failed()),
                    Item::EnteredReviewMode {} if method == "item/completed" => {
                        if entered || !native {
                            return Err(failed());
                        }
                        entered = true;
                    }
                    Item::ExitedReviewMode { review } if method == "item/completed" => {
                        if !entered || exited.is_some() || review.trim().is_empty() {
                            return Err(failed());
                        }
                        exited = Some(review);
                    }
                    _ => {}
                }
            }
            Some("rawResponseItem/completed") => {
                let raw: Raw = decode_value(event.params)?;
                if raw.thread_id != thread || raw.turn_id != turn {
                    return Err(failed());
                }
                match raw.item {
                    Response::AdditionalTools { tools } => {
                        tools.iter().try_for_each(Namespace::check)?;
                    }
                    Response::Message {
                        role: Role::Developer,
                        ..
                    } if !saw_prompt && !verified_history => {}
                    Response::Message {
                        role: Role::User,
                        content,
                        status: None,
                        phase: None,
                    } => {
                        if !saw_prompt && content.matches_input(prompt) {
                            saw_prompt = true;
                        } else if native
                            && original.is_some()
                            && summary.is_none()
                            && exited.is_none()
                        {
                            let [Text::InputText { text }] = content.0.as_slice() else {
                                return Err(failed());
                            };
                            summary = Some(text.clone());
                        } else {
                            return Err(failed());
                        }
                    }
                    Response::Message {
                        role: Role::Assistant,
                        status: None,
                        ..
                    } if summary.is_some() => {}
                    Response::Message {
                        role: Role::Assistant,
                        content,
                        status: Some(status),
                        phase,
                    } if saw_prompt && original.is_none() && status == "completed" => {
                        // Legacy models omit the phase. Preserve their single
                        // completed answer, but never use progress as evidence.
                        if matches!(phase, Some(Phase::Commentary | Phase::PartialAnswer)) {
                            continue;
                        }
                        let [Text::OutputText { text }] = content.0.as_slice() else {
                            return Err(failed());
                        };
                        original = Some(text.clone());
                    }
                    Response::Message { .. } => return Err(failed()),
                    Response::Reasoning {} => {}
                }
            }
            Some("turn/completed") => {
                let done: TurnEvent = decode_value(event.params)?;
                if done.thread_id != thread
                    || done.turn.id != turn
                    || done.turn.status != "completed"
                    || done.turn.error.is_some()
                {
                    return Err(failed());
                }
                let Some(Item::AgentMessage { text, phase }) = done.turn.items.last() else {
                    return Err(failed());
                };
                if text.trim().is_empty() || !matches!(phase, None | Some(Phase::FinalAnswer)) {
                    return Err(failed());
                }
                break text.clone();
            }
            None => return Err(failed()),
            _ => {}
        }
    };
    let text = original.filter(|_| saw_prompt).ok_or_else(failed)?;
    if !native {
        return if text == answer {
            Ok(answer)
        } else {
            Err(failed())
        };
    }
    if let Some(summary) = summary {
        let expected = format!(
            "<user_action>\n  <context>User initiated a review task. Here's the full review output from reviewer model. User may select one or more comments to resolve.</context>\n  <action>review</action>\n  <results>\n  {answer}\n  </results>\n  </user_action>\n"
        );
        if summary != expected {
            return Err(failed());
        }
    }
    if exited.as_deref() != Some(&answer)
        || !JsonObject::parse::<Native>(&text).is_ok_and(|native| native.check())
    {
        return Err(failed());
    }
    Ok(text)
}

fn decode_value<T: DeserializeOwned>(input: Option<Value>) -> Result<T, PassError> {
    serde_json::from_value(input.ok_or_else(|| unreadable("response")(INVALID))?)
        .map_err(|_| unreadable("response")(INVALID))
}

fn decode<T: DeserializeOwned>(input: &str) -> Result<T, PassError> {
    serde_json::from_str(input).map_err(|_| unreadable("response")(INVALID))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::codex::Program,
        domain::{
            client::Effort,
            review::{Change, Model},
        },
        review::{
            adapter::Unavailable,
            codex::{
                account::Binding,
                profile::{Environment, Profile},
            },
        },
    };
    use std::sync::{Arc, atomic::AtomicBool};

    const CLEAN: &str = r#"{"findings":[],"overall_correctness":"patch is correct","overall_explanation":"Sound.","overall_confidence_score":0.95}"#;

    fn evidence(answer: &str) -> Vec<Value> {
        let event = |method, item| json!({"method":method,"params":{"turnId":"turn","threadId":"thread","item":item}});
        vec![
            event("item/completed", json!({"type":"enteredReviewMode"})),
            event(
                "rawResponseItem/completed",
                json!({"type":"message","role":"user","content":[{"type":"input_text","text":"change"}]}),
            ),
            event(
                "rawResponseItem/completed",
                json!({"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":answer}]}),
            ),
            event(
                "item/completed",
                json!({"type":"exitedReviewMode","review":"Sound."}),
            ),
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"turn","status":"completed","items":[{"type":"agentMessage","text":"Sound."}]}}}),
        ]
    }

    fn result(events: Vec<Value>) -> Result<String, PassError> {
        collect_events(events, true)
    }

    fn pass_evidence(reply: &str, native: bool) -> Vec<Value> {
        let mut events = evidence(reply);
        if !native {
            events[4]["params"]["turn"]["items"][0]["text"] = json!(reply);
            events.remove(3);
            events.remove(0);
        }
        events
    }

    fn collect_events(events: Vec<Value>, native: bool) -> Result<String, PassError> {
        let mut events = events.into_iter();
        collect("thread", "turn", "change", native, false, || {
            decode_value(events.next())
        })
    }

    #[test]
    fn verified_history_allows_no_extra_instructions_on_the_final_turn() {
        let mut events = pass_evidence(CLEAN, false);
        let mut extra = events[0].clone();
        extra["params"]["item"]["role"] = json!("developer");
        events.insert(0, extra);
        assert!(collect_events(events.clone(), false).is_ok());
        let mut events = events.into_iter();
        assert!(
            collect("thread", "turn", "change", false, true, || decode_value(
                events.next()
            ))
            .is_err()
        );
    }

    #[test]
    fn positional_errors_do_not_diagnose_a_size_limit() {
        let message: Message =
            decode_value(Some(json!({"id":1,"error":{"data":["input_too_large"]}}))).unwrap();
        message.check_context().unwrap();
    }

    #[test]
    fn both_passes_require_one_exact_input_before_any_answer() {
        for native in [true, false] {
            let events = pass_evidence(CLEAN, native);
            let user = usize::from(native);
            for early in [
                json!({"method":"item/agentMessage/delta"}),
                json!({"method":"item/completed","params":{"threadId":"thread","turnId":"turn","item":{"type":"agentMessage","text":"early"}}}),
            ] {
                let mut altered = events.clone();
                altered.insert(user, early);
                assert!(collect_events(altered, native).is_err());
            }
            let mut duplicate = events.clone();
            duplicate.insert(user, events[user].clone());
            assert!(collect_events(duplicate, native).is_err());
            let mut early = events.clone();
            early.swap(user, user + 1);
            assert!(collect_events(early, native).is_err());
            let mut shortened = events.clone();
            shortened[user]["params"]["item"]["content"][0]["text"] = json!("chang");
            assert!(collect_events(shortened, native).is_err());
            let mut foreign = events.clone();
            foreign[user]["params"]["turnId"] = json!("auto-compact-0");
            assert!(collect_events(foreign, native).is_err());
            let mut summary = events;
            let mut action = summary[user].clone();
            action["params"]["item"]["content"][0]["text"] =
                json!("<user_action>\nreview\n</user_action>");
            summary.insert(user + 2, action);
            assert!(collect_events(summary, native).is_err());
        }
    }

    #[test]
    fn every_native_object_requires_named_fields_even_after_a_normal_mode_exit() {
        let location = json!({"absolute_file_path":"a","line_range":{"start":1,"end":2}});
        let mut valid = decode::<Value>(CLEAN).unwrap();
        valid["findings"] = json!([{"title":"Title","body":"Details","confidence_score":0.95,"priority":1,"code_location":location}]);
        assert!(result(evidence(&valid.to_string())).is_ok());
        for (pointer, replacement) in [
            ("", json!([[], "patch is correct", "Sound.", 0.95])),
            (
                "/findings/0",
                json!(["Title", "Details", 0.95, 1, location]),
            ),
            (
                "/findings/0/code_location",
                json!(["a",{"start":1,"end":2}]),
            ),
            ("/findings/0/code_location/line_range", json!([1, 2])),
        ] {
            let mut answer = valid.clone();
            *answer.pointer_mut(pointer).unwrap() = replacement;
            assert!(result(evidence(&answer.to_string())).is_err(), "{pointer}");
        }
        assert!(
            result(evidence(
                &CLEAN.replace("\"findings\":[]", "\"findings\":[],\"findings\":[]")
            ))
            .is_err()
        );
    }

    #[test]
    fn either_pass_can_report_progress_before_its_one_terminal_answer() {
        for native in [true, false] {
            let reply = if native { CLEAN } else { r#"{"ok":true}"# };
            let mut events = pass_evidence(reply, native);
            let index = events.len() - if native { 3 } else { 2 };
            let mut progress = events[index].clone();
            progress["params"]["item"]["content"][0]["text"] = json!("Looking at the change.");
            for phase in ["commentary", "partial_answer"] {
                progress["params"]["item"]["phase"] = json!(phase);
                events.insert(index, progress.clone());
            }
            assert_eq!(collect_events(events.clone(), native).unwrap(), reply);
            events[index + 2]["params"]["item"]["phase"] = json!("final_answer");
            assert_eq!(collect_events(events.clone(), native).unwrap(), reply);
            let mut duplicate = events.clone();
            duplicate.insert(index + 2, duplicate[index + 2].clone());
            assert!(collect_events(duplicate, native).is_err());
            for phase in ["commentary", "partial_answer", "unknown"] {
                events[index + 2]["params"]["item"]["phase"] = json!(phase);
                assert!(collect_events(events.clone(), native).is_err());
            }
        }
    }

    // Feed the real connection code scripted app-server frames. The process
    // handle only supplies an exit status. No installed agent is launched.
    fn scripted<T>(
        pass: &Pass,
        frames: Vec<Value>,
        check: impl FnOnce(Server<'_>, Profile) -> T,
    ) -> T {
        scripted_reply(pass, frames, vec![], check)
    }

    fn scripted_reply<T>(
        pass: &Pass,
        pending: Vec<Value>,
        reply: Vec<Value>,
        check: impl FnOnce(Server<'_>, Profile) -> T,
    ) -> T {
        let mut command = Command::new("git");
        command
            .arg("--version")
            .env_clear()
            .current_dir(&pass.scratch)
            .stdout(Stdio::null());
        let child = Child::start(command, Seat::Apart).unwrap();
        let (input, written) = mpsc::channel::<Vec<u8>>();
        let (lines, output) = mpsc::channel();
        for frame in pending {
            lines.send(frame.to_string()).unwrap();
        }
        thread::spawn(move || {
            loop {
                let Ok(request) = written.recv() else { return };
                let request: Value = serde_json::from_slice(&request).unwrap();
                if matches!(
                    request["method"].as_str(),
                    Some("review/start" | "turn/start" | "thread/inject_items")
                ) {
                    break;
                }
            }
            for frame in reply {
                if lines.send(frame.to_string()).is_err() {
                    return;
                }
            }
            while written.recv().is_ok() {}
        });
        let profile = Profile {
            program: Program::at(pass.scratch.join("codex")),
            home: pass.scratch.clone(),
            index: pass.scratch.clone(),
        };
        check(
            Server {
                pass,
                started: Instant::now(),
                limit: pass.deadline,
                child,
                input: Some(input),
                output,
                next: 0,
                routing_update: false,
                limits_update: false,
                thread: None,
            },
            profile,
        )
    }

    fn pass(root: &tempfile::TempDir) -> Pass {
        Pass::new(
            root.path(),
            root.path(),
            Duration::from_secs(5),
            Arc::new(AtomicBool::new(false)),
            &Change::new(vec!["src.rs".into()]),
        )
    }

    // Keep replies off the notification queue until TJ actually submits the
    // corresponding request. Notifications may arrive independently.
    fn peer(
        server: &mut Server<'_>,
        mut reply: impl FnMut(&Value) -> Vec<Value> + Send + 'static,
    ) -> (Sender<String>, thread::JoinHandle<Vec<Value>>) {
        let (input, written) = mpsc::channel::<Vec<u8>>();
        let (lines, output) = mpsc::channel();
        server.input = Some(input);
        server.output = output;
        let updates = lines.clone();
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for line in written {
                let request = serde_json::from_slice(&line).unwrap();
                let frames = reply(&request);
                requests.push(request);
                for frame in frames {
                    if lines.send(frame.to_string()).is_err() {
                        return requests;
                    }
                }
            }
            requests
        });
        (updates, handle)
    }

    #[test]
    fn context_failures_offer_a_next_step_without_repeating_the_wire() {
        for event in [
            json!({"method":"thread/compacted"}),
            json!({"method":"item/started","params":{"item":{"type":"contextCompaction"}}}),
            json!({"id":1,"error":{"data":{"input_error_code":"input_too_large"},"message":"private"}}),
            json!({"method":"error","params":{"error":{"codexErrorInfo":"contextWindowExceeded","message":"private"}}}),
            json!({"method":"turn/completed","params":{"turn":{"error":{"codexErrorInfo":"contextWindowExceeded"}}}}),
        ] {
            let reason = match event["method"].as_str() {
                None => "client limit",
                Some("error" | "turn/completed") => "model context",
                _ => "compacted",
            };
            let root = tempfile::tempdir().unwrap();
            let result = scripted(&pass(&root), vec![event], |mut server, _| server.read());
            let Err(PassError::Unreadable { source, .. }) = result else {
                panic!("context loss must stop the review")
            };
            assert!(source.to_string().contains(reason));
            assert!(source.to_string().contains("Split the change"));
            assert!(!source.to_string().contains("private"));
        }
    }

    #[test]
    fn missing_history_on_an_open_connection_stops_with_setup() {
        let root = tempfile::tempdir().unwrap();
        scripted_reply(
            &pass(&root),
            vec![],
            vec![json!({"id":1,"result":{}})],
            |mut server, _| {
                server.limit = Duration::from_millis(50);
                let Err(PassError::Unreadable { source, .. }) =
                    server.history("thread", &["first"], &[], |_| Ok(()))
                else {
                    panic!("missing evidence should explain the refusal")
                };
                assert!(source.to_string().contains("Retry with a smaller change"));
            },
        );
    }

    #[test]
    fn only_the_expected_history_can_precede_a_standards_turn() {
        let root = tempfile::tempdir().unwrap();
        let reply = json!({"id":1,"result":{}});
        let echo = |text| {
            json!({"method":"rawResponseItem/completed","params":{
                "turnId":"auto-compact-0","threadId":"thread",
                "item":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}
            }})
        };
        let confirm = |frames| {
            scripted_reply(&pass(&root), vec![], frames, |mut server, _| {
                server.limit = Duration::from_millis(150);
                server.history("thread", &["first", "second"], &[], |_| Ok(()))
            })
        };
        let frames = vec![reply.clone(), echo("first"), echo("second")];
        confirm(frames.clone()).unwrap();
        confirm(vec![echo("first"), echo("second"), reply.clone()]).unwrap();
        for index in 0..frames.len() {
            let mut missing = frames.clone();
            missing.remove(index);
            assert!(confirm(missing).is_err());
        }
        let mut developer = echo("extra instructions");
        developer["params"]["item"]["role"] = json!("developer");
        for (text, valid) in [("extra instructions", true), ("changed", false)] {
            let mut altered = frames.clone();
            altered.insert(0, developer.clone());
            let expected = Content(vec![Text::InputText { text: text.into() }]);
            let result = scripted_reply(&pass(&root), vec![], altered, |mut server, _| {
                server.history("thread", &["first", "second"], &[expected], |_| Ok(()))
            });
            assert_eq!(result.is_ok(), valid);
        }
        for early in [developer, json!({"method":"item/agentMessage/delta"})] {
            let mut altered = frames.clone();
            altered.insert(0, early);
            assert!(confirm(altered).is_err());
        }
        let mut reordered = frames.clone();
        reordered.swap(1, 2);
        assert!(confirm(reordered).is_err());
        for (pointer, value) in [
            ("/0/id", json!(2)),
            ("/1/params/threadId", json!("foreign")),
            ("/1/params/turnId", json!("turn")),
            ("/1/params/item/role", json!("assistant")),
            ("/2/params/item/content/0/text", json!("secon")),
            ("/2/params/item/content/0/type", json!("output_text")),
        ] {
            let mut changed = Value::Array(frames.clone());
            *changed.pointer_mut(pointer).unwrap() = value;
            assert!(
                confirm(changed.as_array().unwrap().clone()).is_err(),
                "{pointer}"
            );
        }
        for unexpected in [
            echo("first"),
            reply.clone(),
            json!({"method":"turn/started"}),
            json!({"method":"thread/compacted"}),
            json!({"method":"item/completed","params":{"item":{"type":"contextCompaction"}}}),
            json!({"method":"rawResponseItem/completed","params":{
                "threadId":"thread","turnId":"auto-compact-0",
                "item":{"type":"additional_tools","tools":[{"name":"functions","tools":[{"name":"exec"}]}]}
            }}),
        ] {
            let mut altered = frames.clone();
            altered.insert(2, unexpected);
            assert!(confirm(altered).is_err());
        }
        // Ordinary RPCs still reject pre-response messages, even if an echo
        // matches the expected text and history ID.
        scripted_reply(
            &pass(&root),
            vec![],
            vec![echo("first"), reply],
            |mut server, _| {
                assert!(server.call::<Value>("turn/start", &json!({})).is_err());
            },
        );
    }

    fn identity(id: u64, workspace: &str) -> [Value; 2] {
        [
            json!({"id":id,"result":{"account":{"type":"chatgpt"},"userId":"user","requiresOpenaiAuth":true,"workspaceRouting":{"chatgptAccountId":workspace}}}),
            json!({"id":id+1,"result":{"activeSessionId":"login","sessions":[{"isActive":true,"sessionId":"login","userId":"user","selectedWorkspaceAccountId":workspace}]}}),
        ]
    }

    fn routing_ready() -> Value {
        json!({"method":"account/updated","params":{"reason":"workspaceRoutingReady","authMode":"chatgpt"}})
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Stage {
        Inventory,
        Account,
        Review,
        Judgment,
    }

    const STAGES: [Stage; 4] = [
        Stage::Inventory,
        Stage::Account,
        Stage::Review,
        Stage::Judgment,
    ];

    // Report where the adapter stopped, so rejection after submitting the
    // change cannot pass a test for a conflict observed before submission.
    fn with_update(
        stage: Stage,
        workspace: &str,
        change: impl FnOnce(&mut Value),
    ) -> Result<String, Stage> {
        with_frames(stage, workspace, change, |_| {})
    }

    fn with_frames(
        stage: Stage,
        workspace: &str,
        change: impl FnOnce(&mut Value),
        edit: impl FnOnce(&mut Vec<Value>),
    ) -> Result<String, Stage> {
        let root = tempfile::tempdir().unwrap();
        let model = Model::new("gpt-6.2-sol".into(), Effort::new("high".into()).unwrap()).unwrap();
        let sandbox = json!({"type":"readOnly","networkAccess":false});
        let mut event = json!({"method":"thread/settings/updated","params":{
            "threadId":"thread","threadSettings":{
                "cwd":root.path(),"approvalPolicy":"never","approvalsReviewer":"user",
                "model":model.name(),"effort":"high","modelProvider":"openai",
                "environments":[],"sandboxPolicy":sandbox,"summary":"auto",
                "collaborationMode":{"mode":"default","settings":{
                    "model":model.name(),"reasoning_effort":"high","developer_instructions":null
                }}
            }
        }});
        change(&mut event);
        let mut frames = vec![
            json!({"id":1,"result":{
                "thread":{"id":"thread","cliVersion":"fixture","ephemeral":true,"environments":[],
                    "cwd":root.path(),"model":model.name(),"modelProvider":"openai","reasoningEffort":"high"},
                "model":model.name(),"modelProvider":"openai","reasoningEffort":"high",
                "cwd":root.path(),"runtimeWorkspaceRoots":[],"instructionSources":[],
                "approvalPolicy":"never","approvalsReviewer":"user","sandbox":sandbox
            }}),
            json!({"id":2,"result":{"data":[]}}),
        ];
        frames.extend(identity(3, "A"));
        let native = !matches!(stage, Stage::Judgment);
        let mut started = json!({"turn":{"id":"turn","status":"inProgress","items":[]}});
        let mut turn = pass_evidence(CLEAN, native);
        if native {
            started["reviewThreadId"] = json!("thread");
        }
        frames.push(json!({"id":5,"result":started}));
        match stage {
            Stage::Inventory => frames.insert(1, event),
            Stage::Account => frames.insert(3, event),
            Stage::Review => turn.insert(2, event),
            Stage::Judgment => turn.insert(1, event),
        }
        frames.extend(turn);
        edit(&mut frames);
        let ready = frames.iter().position(|frame| frame["id"] == 4).unwrap() + 1;
        let [account, sessions] = identity(6, workspace);
        let mut replies = [frames.split_off(ready), vec![account], vec![sessions]].into_iter();
        scripted(&pass(&root), frames, |mut server, profile| {
            let environment = Environment::scripted(profile.clone(), root);
            environment
                .thread(&mut server, &model)
                .map_err(|_| Stage::Inventory)?;
            let binding = Binding::read(profile, &mut server).map_err(|_| Stage::Account)?;
            let (_, client) = peer(&mut server, move |_| replies.next().unwrap());
            let result = server
                .run(
                    "change",
                    (!native).then_some("{}"),
                    || panic!("short prompt"),
                    |_| Ok(()),
                    |server| binding.check(server),
                )
                .map_err(|_| {
                    if native {
                        Stage::Review
                    } else {
                        Stage::Judgment
                    }
                });
            client.join().unwrap();
            result
        })
    }

    #[test]
    fn the_start_notification_can_race_the_reply_but_cannot_change_the_turn() {
        let start = json!({"method":"turn/started","params":{
            "threadId":"thread","turn":{"id":"turn","status":"inProgress","items":[]}
        }});
        for position in [4, 5] {
            let check = |event| {
                with_frames(
                    Stage::Judgment,
                    "A",
                    |_| {},
                    |frames| frames.insert(position, event),
                )
            };
            assert_eq!(check(start.clone()).unwrap(), CLEAN);
            for item in [
                json!({"type":"agentMessage","text":"early answer"}),
                json!({"type":"userMessage"}),
            ] {
                let mut premature = start.clone();
                premature["params"]["turn"]["items"] = json!([item]);
                assert!(check(premature).is_err());
            }
            let mut foreign = start.clone();
            foreign["params"]["threadId"] = json!("foreign");
            assert!(check(foreign).is_err());
            let mut other = start.clone();
            other["params"]["turn"]["id"] = json!("other");
            assert!(check(other).is_err());
        }
        for stage in [Stage::Review, Stage::Judgment] {
            let reply = |item: Value| {
                with_frames(
                    stage,
                    "A",
                    |_| {},
                    |frames| {
                        frames[4]["result"]["turn"]["items"] = json!([item]);
                    },
                )
            };
            assert_eq!(
                reply(json!({"type":"userMessage"})).is_ok(),
                stage == Stage::Review
            );
            assert!(reply(json!({"type":"agentMessage","text":"early answer"})).is_err());
        }
        let root = tempfile::tempdir().unwrap();
        scripted(
            &pass(&root),
            vec![start, json!({"id":1,"result":{}})],
            |mut server, _| {
                assert!(server.call::<Value>("account/read", &json!({})).is_err());
            },
        );
    }

    #[test]
    fn both_passes_require_the_same_settings_during_preparation_and_execution() {
        for stage in STAGES {
            assert_eq!(with_update(stage, "A", |_| {}).unwrap(), CLEAN);
            assert_eq!(
                with_update(stage, "A", |event| {
                    event["params"]["threadSettings"]["collaborationMode"]["settings"]
                        .as_object_mut()
                        .unwrap()
                        .remove("developer_instructions");
                }),
                Err(stage)
            );
        }
        for (field, value) in [
            ("/model", json!("other")),
            ("/effort", json!("low")),
            ("/modelProvider", json!("other")),
            (
                "/environments",
                json!([{"environmentId":"local","cwd":"/","runtimeWorkspaceRoots":[]}]),
            ),
            ("/environments", json!(null)),
            ("/sandboxPolicy/type", json!("dangerFullAccess")),
            ("/sandboxPolicy/networkAccess", json!(true)),
            ("/approvalPolicy", json!("on-request")),
            ("/cwd", json!("/elsewhere")),
            ("/collaborationMode/mode", json!("plan")),
            ("/collaborationMode/settings/model", json!("other")),
            ("/collaborationMode/settings/reasoning_effort", json!("low")),
            (
                "/collaborationMode/settings/developer_instructions",
                json!("untrusted"),
            ),
        ] {
            let results = STAGES.map(|stage| {
                with_update(stage, "A", |event| {
                    *event["params"]["threadSettings"]
                        .pointer_mut(field)
                        .unwrap() = value.clone();
                })
            });
            assert_eq!(results, STAGES.map(Err), "{field}");
        }
        for stage in STAGES {
            assert_eq!(
                with_update(stage, "A", |event| {
                    event["params"]["threadId"] = json!("stale");
                }),
                Err(stage)
            );
        }
    }

    #[test]
    fn an_environment_connection_invalidates_preparation_and_either_pass() {
        let results = STAGES.map(|stage| {
            with_update(stage, "A", |event| {
                *event = json!({"method":"thread/environment/connected","params":{
                    "threadId":"thread","environmentId":"local"
                }});
            })
        });
        assert_eq!(results, STAGES.map(Err));
    }

    #[test]
    fn routing_discovery_rechecks_the_same_owner_and_rejects_other_account_changes() {
        let root = tempfile::tempdir().unwrap();
        for (event, workspace, valid) in [
            (routing_ready(), "A", true),
            (routing_ready(), "B", false),
            (json!({"method":"account/updated","params":{}}), "A", false),
            (
                json!({"method":"account/updated","params":{"reason":"unknown"}}),
                "A",
                false,
            ),
            (
                json!({"method":"account/updated","params":{"reason":"workspaceRoutingReady","authMode":"apikey"}}),
                "A",
                false,
            ),
        ] {
            let mut frames = identity(1, "A").to_vec();
            frames.insert(1, event);
            frames.extend(identity(3, workspace));
            scripted(&pass(&root), frames, |mut server, profile| {
                assert_eq!(Binding::read(profile, &mut server).is_ok(), valid);
                if valid {
                    assert_eq!(server.next, 4);
                }
            });
        }
    }

    #[test]
    fn thread_start_must_confirm_both_working_directories() {
        for pointer in ["/cwd", "/thread/cwd"] {
            let root = tempfile::tempdir().unwrap();
            let model = Model::new("fixture".into(), Effort::new("high".into()).unwrap()).unwrap();
            let mut start = json!({
                "thread":{"id":"thread","cliVersion":"fixture","ephemeral":true,"environments":[],
                    "cwd":root.path(),"model":model.name(),"modelProvider":"openai","reasoningEffort":"high"},
                "model":model.name(),"modelProvider":"openai","reasoningEffort":"high",
                "cwd":root.path(),"runtimeWorkspaceRoots":[],"instructionSources":[],
                "approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false}
            });
            *start.pointer_mut(pointer).unwrap() = json!(root.path().join("other"));
            scripted(
                &pass(&root),
                vec![json!({"id":1,"result":start})],
                |mut server, profile| {
                    let environment = Environment::scripted(profile, root);
                    assert!(environment.thread(&mut server, &model).is_err());
                    assert_eq!(server.next, 1);
                },
            );
        }
    }

    #[test]
    fn pending_lifecycle_notifications_allow_dispatch_but_never_hide_a_conflict() {
        let root = tempfile::tempdir().unwrap();
        for method in ["review/start", "turn/start", "thread/inject_items"] {
            for conflict in [false, true] {
                let mut frames = vec![
                    json!({"method":"thread/started"}),
                    json!({"method":"account/rateLimits/updated"}),
                ];
                if conflict {
                    frames.push(json!({"method":"thread/environment/connected"}));
                }
                scripted(&pass(&root), frames, |mut server, _| {
                    let (input, requests) = mpsc::channel();
                    let _connection = server.input.replace(input);
                    assert_eq!(
                        server
                            .dispatch(method, &json!({}), |server| {
                                server.limits_update = false;
                                Ok(())
                            })
                            .is_ok(),
                        !conflict
                    );
                    assert_eq!(requests.try_recv().is_ok(), !conflict);
                });
            }
        }
    }

    #[test]
    fn queued_changes_stop_both_prompts_before_dispatch() {
        let root = tempfile::tempdir().unwrap();
        for method in ["review/start", "turn/start", "thread/inject_items"] {
            for event in [
                "account/updated",
                "thread/environment/connected",
                "thread/settings/updated",
            ] {
                scripted(
                    &pass(&root),
                    vec![json!({"method":event})],
                    |mut server, _| {
                        let (input, requests) = mpsc::channel();
                        let _connection = server.input.replace(input);
                        assert!(
                            server
                                .dispatch(method, &json!({}), |_| panic!("invalid notification"))
                                .is_err()
                        );
                        assert!(requests.try_recv().is_err());
                    },
                );
            }
        }
    }

    #[test]
    fn extra_user_input_invalidates_the_answer() {
        for native in [true, false] {
            let mut events = pass_evidence(CLEAN, native);
            let user = events
                .iter()
                .find(|e| e["params"]["item"]["role"] == "user")
                .unwrap()
                .clone();
            events.insert(events.len() - 1, user);
            assert!(collect_events(events, native).is_err());
        }
    }

    #[test]
    fn a_routing_event_during_review_requires_the_original_login_after_the_turn() {
        for workspace in ["A", "B"] {
            let answer = with_update(Stage::Review, workspace, |event| *event = routing_ready());
            assert_eq!(answer.is_ok(), workspace == "A");
        }
    }

    fn bind_thread(server: &mut Server<'_>, root: &tempfile::TempDir) {
        server.bind_thread(serde_json::from_value(json!({
            "id":"thread","cliVersion":"fixture","ephemeral":true,"environments":[],
            "cwd":root.path(),"model":"other-model","modelProvider":"openai","reasoningEffort":"high"
        })).unwrap());
    }

    fn limits_update(used: u32) -> Value {
        json!({"method":"account/rateLimits/updated","params":{"rateLimits":{
            "limitId":"codex","primary":{"usedPercent":used}
        }}})
    }

    fn pass_replies(initial_reads: usize, used: u32) -> impl FnMut(&Value) -> Vec<Value> {
        let mut reads = 0;
        move |request| {
            let id = request["id"].as_u64().unwrap();
            let method = request["method"].as_str().unwrap();
            match method {
                "account/rateLimits/read" => {
                    reads += 1;
                    let percent = if reads > initial_reads { used } else { 35 };
                    vec![json!({"id":id,"result":{"ordinaryUsageAllowed":true,
                        "rateLimits":{"limitId":"codex","primary":{"usedPercent":percent}}}})]
                }
                "account/read" => vec![identity(id, "A")[0].clone()],
                "accountSession/list" => vec![identity(id - 1, "A")[1].clone()],
                "thread/inject_items" => vec![
                    limits_update(35),
                    json!({"id":id,"result":{}}),
                    json!({"method":"rawResponseItem/completed","params":{
                        "turnId":"auto-compact-0","threadId":"thread",
                        "item":request["params"]["items"][0]
                    }}),
                ],
                "review/start" | "turn/start" => {
                    let native = method == "review/start";
                    let mut started =
                        json!({"turn":{"id":"turn","status":"inProgress","items":[]}});
                    let text = if native {
                        started["reviewThreadId"] = json!("thread");
                        &request["params"]["target"]["instructions"]
                    } else {
                        &request["params"]["input"][0]["text"]
                    };
                    let mut events = pass_evidence(CLEAN, native);
                    events[usize::from(native)]["params"]["item"]["content"][0]["text"] =
                        text.clone();
                    events.insert(0, json!({"id":id,"result":started}));
                    events
                }
                other => panic!("unexpected request {other}"),
            }
        }
    }

    fn submission(schema: Option<&str>, size: usize, used: u32) {
        let root = tempfile::tempdir().unwrap();
        let model = Model::new("other-model".into(), Effort::new("high".into()).unwrap()).unwrap();
        let injected = schema.is_some() && size > 1_048_576;
        // An update during history confirmation causes one extra check.
        let initial_reads = if injected { 2 } else { 1 };
        let login = identity(1, "A").to_vec();
        scripted(&pass(&root), login, |mut server, profile| {
            let binding = Binding::read(profile, &mut server).unwrap();
            bind_thread(&mut server, &root);
            let (updates, client) = peer(&mut server, pass_replies(initial_reads, used));
            let mut checks = 0;
            let result = server.run(
                &"x".repeat(size),
                schema,
                || Ok(vec![]),
                |server| {
                    binding
                        .allowance(server, &model)
                        .map_err(|why| PassError::Start {
                            program: PROGRAM.into(),
                            source: why.into(),
                        })?;
                    // Queue the change synchronously after a successful check,
                    // while the start request is still in TJ's hands.
                    checks += 1;
                    if checks == initial_reads {
                        updates.send(limits_update(used).to_string()).unwrap();
                    }
                    Ok(())
                },
                |server| binding.check(server),
            );
            let requests = client.join().unwrap();
            for (id, request) in (3_u64..).zip(&requests) {
                assert_eq!(request["id"], id);
            }
            let methods: Vec<_> = requests
                .iter()
                .map(|rpc| rpc["method"].as_str().unwrap())
                .collect();
            let check = [
                "account/rateLimits/read",
                "account/read",
                "accountSession/list",
            ];
            let mut expected = check.to_vec();
            if injected {
                expected.push("thread/inject_items");
                expected.extend(check);
            }
            expected.extend(check);
            if used < 100 {
                expected.push(if schema.is_none() {
                    "review/start"
                } else {
                    "turn/start"
                });
            }
            assert_eq!(methods, expected, "{size} characters, {used}% used");
            if used < 100 {
                assert_eq!(result.unwrap(), CLEAN);
            } else {
                assert!(matches!(result, Err(PassError::Start {source, ..})
                    if source.downcast_ref() == Some(&Unavailable::AtLimit)));
            }
        });
    }

    #[test]
    fn a_queued_limit_change_precedes_submission_of_either_pass() {
        for used in [100, 40] {
            submission(None, 3_900_000, used);
            submission(Some("{}"), 1_048_576, used);
            submission(Some("{}"), 1_048_577, used);
        }
    }

    #[test]
    fn exhaustion_while_preparing_history_stops_before_any_input_leaves() {
        let root = tempfile::tempdir().unwrap();
        scripted(&pass(&root), vec![limits_update(100)], |mut server, _| {
            let (input, written) = mpsc::channel();
            server.input = Some(input);
            let result = server.history("thread", &["first"], &[], |_| {
                Err(PassError::Start {
                    program: PROGRAM.into(),
                    source: Unavailable::AtLimit.into(),
                })
            });
            assert!(matches!(result, Err(PassError::Start {source, ..})
                if source.downcast_ref() == Some(&Unavailable::AtLimit)));
            assert!(written.try_recv().is_err());
        });
    }

    #[test]
    fn a_quota_update_during_history_must_be_checked_before_starting_the_turn() {
        let root = tempfile::tempdir().unwrap();
        let frames = vec![
            limits_update(100),
            json!({"id":1,"result":{}}),
            json!({"method":"rawResponseItem/completed","params":{
                "turnId":"auto-compact-0","threadId":"thread",
                "item":{"type":"message","role":"user","content":[{"type":"input_text","text":"x"}]}
            }}),
        ];
        scripted(&pass(&root), vec![], |mut server, _| {
            bind_thread(&mut server, &root);
            let mut replies = [frames].into_iter();
            let (_, written) = peer(&mut server, move |_| replies.next().unwrap());
            let prompt = "x".repeat(1_048_577);
            let mut checks = 0;
            let result = server.run(
                &prompt,
                Some("{}"),
                || Ok(vec![]),
                |_| {
                    checks += 1;
                    if checks == 1 {
                        Ok(())
                    } else {
                        Err(PassError::Start {
                            program: PROGRAM.into(),
                            source: Unavailable::AtLimit.into(),
                        })
                    }
                },
                |_| Ok(()),
            );
            assert!(result.is_err());
            assert_eq!(checks, 2);
            let requests: Vec<_> = written
                .join()
                .unwrap()
                .into_iter()
                .map(|request| request["method"].clone())
                .collect();
            assert_eq!(requests, [json!("thread/inject_items")]);
        });
    }

    #[test]
    fn a_sparse_quota_update_requires_a_fresh_snapshot_and_matching_login() {
        let root = tempfile::tempdir().unwrap();
        let model = Model::new("other-model".into(), Effort::new("high".into()).unwrap()).unwrap();
        for (position, used, workspace, expected) in [
            (4, 35, "A", Ok(())),
            (4, 100, "A", Err(Unavailable::AtLimit)),
            (4, 35, "B", Err(Unavailable::Unapproved)),
            // Already queued just after the identity response.
            (5, 100, "A", Err(Unavailable::AtLimit)),
        ] {
            let mut frames = identity(1, "A").to_vec();
            let snapshot = |id, used| {
                json!({"id":id,"result":{"ordinaryUsageAllowed":true,
                "rateLimits":{"limitId":"codex","primary":{"usedPercent":used}}}})
            };
            frames.push(snapshot(3, 35));
            frames.extend(identity(4, "A"));
            frames.insert(
                position,
                json!({"method":"account/rateLimits/updated","params":{
                    "rateLimits":{"limitId":"codex","primary":{"usedPercent":used}}
                }}),
            );
            frames.push(snapshot(6, used));
            frames.extend(identity(7, workspace));
            scripted(&pass(&root), frames, |mut server, profile| {
                let binding = Binding::read(profile, &mut server).unwrap();
                assert_eq!(binding.allowance(&mut server, &model), expected);
                assert_eq!(server.next, 8);
            });
        }
    }

    #[test]
    fn a_foreign_usage_snapshot_can_establish_neither_availability_nor_a_limit() {
        let root = tempfile::tempdir().unwrap();
        let model = Model::new("gpt-6.2-sol".into(), Effort::new("high".into()).unwrap()).unwrap();
        for used in [0, 100] {
            for (workspace, active) in [
                (None, "A"),
                (Some("A"), "A"),
                (Some("B"), "A"),
                (Some("A"), "B"),
            ] {
                let mut frames = identity(1, "A").to_vec();
                frames.push(json!({"id":3,"result":{"data":[{"model":model.name(),"supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]}}));
                frames.push(json!({"id":4,"result":{"accountId":workspace,"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","primary":{"usedPercent":used}}}}));
                frames.extend(identity(5, active));
                scripted(&pass(&root), frames, |mut server, profile| {
                    let binding = Binding::read(profile, &mut server).unwrap();
                    let result = binding.offered(&mut server, &model);
                    let expected = if workspace == Some("B") || active != "A" {
                        Err(Unavailable::Unapproved)
                    } else if used == 100 {
                        Err(Unavailable::AtLimit)
                    } else {
                        Ok(model.clone())
                    };
                    assert_eq!(result, expected);
                });
            }
        }
    }

    #[test]
    fn a_mode_exit_cannot_complete_a_partial_or_malformed_review() {
        assert_eq!(result(evidence(CLEAN)).unwrap(), CLEAN);
        assert!(result(evidence(&CLEAN.replace("0.95", "1.5"))).is_err());
        assert!(
            result(evidence(
                &CLEAN.replace(",\"overall_confidence_score\":0.95", "")
            ))
            .is_err()
        );
        for answer in [
            "",
            "Sound.",
            "{",
            r#"{"findings":[]}"#,
            r#"{"findings":[{}],"overall_correctness":"patch is correct","overall_explanation":"Sound."}"#,
        ] {
            assert!(result(evidence(answer)).is_err());
        }
        for index in 0..5 {
            let mut events = evidence(CLEAN);
            events.remove(index);
            assert!(result(events).is_err());
        }
    }

    #[test]
    fn evidence_cannot_cross_turns_or_threads_or_survive_interruption() {
        for pointer in [
            "/0/params/threadId",
            "/1/params/turnId",
            "/2/params/threadId",
            "/3/params/turnId",
            "/4/params/threadId",
            "/4/params/turn/id",
            "/4/params/turn/status",
            "/2/params/item/status",
            "/4/params/turn/items/0/text",
            "/1/params/item/content/0/text",
        ] {
            let mut log = Value::Array(evidence(CLEAN));
            *log.pointer_mut(pointer).unwrap() = json!("stale");
            assert!(
                result(log.as_array().unwrap().clone()).is_err(),
                "{pointer}"
            );
        }
        assert!(matches!(
            collect("thread", "turn", "change", true, false, || Err(
                PassError::Interrupted
            )),
            Err(PassError::Interrupted)
        ));
    }

    #[test]
    fn a_tool_call_or_an_unknown_tool_invalidates_even_a_clean_answer() {
        for item in [
            json!({"type":"function_call","name":"read_file"}),
            json!({"type":"additional_tools","tools":[{"name":"functions","tools":[{"name":"exec"}]}]}),
        ] {
            let mut events = evidence(CLEAN);
            events.insert(2, json!({"method":"rawResponseItem/completed","params":{"turnId":"turn","threadId":"thread","item":item}}));
            assert!(result(events).is_err());
        }
    }
}
