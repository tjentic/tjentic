//! One private stdio connection. Unlike a session's short request/response calls, a
//! pass must keep reading notifications and remain interruptible even while writing.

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

use crate::{
    domain::review::ports::PassError,
    processes::child::{Child, Seat},
    review::{POLL, Pass, unreadable},
};

const INVALID: &str = "Codex sent an unexpected or incomplete response";
const PROGRAM: &str = "codex app-server";

pub(super) struct Server<'a> {
    pass: &'a Pass,
    started: Instant,
    limit: Duration,
    child: Child,
    input: Option<Sender<Vec<u8>>>,
    output: Receiver<String>,
    next: u64,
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
#[serde(rename_all = "camelCase")]
struct Started {
    turn: Turn,
    review_thread_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Completed {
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
    AgentMessage { text: String, phase: Option<String> },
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
        role: String,
        content: Vec<Text>,
        status: Option<String>,
    },
    Reasoning {},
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
struct Text {
    text: String,
}

/// The built-in review returns this document before Codex formats it for display.
/// Codex also accepts arbitrary prose as an exited review, so require the document.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Native {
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
    code_location: Location,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    absolute_file_path: String,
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
    pub(super) fn start(pass: &'a Pass, mut command: Command) -> Result<Self, PassError> {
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
            started: Instant::now(),
            limit: pass.deadline.min(Duration::from_secs(60)),
            next: 0,
        };
        let _: Value = server.call("initialize", &json!({
            "clientInfo":{"name":"tjentic", "title":"TJentic", "version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}
        }))?;
        server.send(&json!({"method":"initialized"}))?;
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

    fn send(&self, message: &Value) -> Result<(), PassError> {
        self.remaining()?;
        let mut line = serde_json::to_vec(message).map_err(unreadable("request"))?;
        line.push(b'\n');
        self.input
            .as_ref()
            .ok_or_else(|| unreadable("request")(INVALID))?
            .send(line)
            .map_err(|_| unreadable("request")(INVALID))
    }

    fn read(&self) -> Result<Message, PassError> {
        loop {
            let line = match self.output.recv_timeout(self.remaining()?.min(POLL)) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(unreadable("response")(INVALID));
                }
            };
            // Never quote the wire or Codex's own errors. They may carry account details.
            let message: Message = decode(&line)?;
            if message.error.is_some()
                || message.id.is_some() == message.method.is_some()
                || matches!(
                    message.method.as_deref(),
                    Some(
                        "error"
                            | "model/rerouted"
                            | "account/updated"
                            | "configWarning"
                            | "thread/compacted"
                    )
                )
            {
                return Err(unreadable("response")(INVALID));
            }
            return Ok(message);
        }
    }

    pub(super) fn call<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<T, PassError> {
        self.next += 1;
        self.send(&json!({"id":self.next,"method":method,"params":params}))?;
        loop {
            let message = self.read()?;
            if message.id == Some(self.next) {
                return decode_value(message.result);
            }
            if message.id.is_some()
                || matches!(
                    message.method.as_deref(),
                    Some(
                        "turn/completed"
                            | "item/started"
                            | "item/completed"
                            | "rawResponseItem/completed"
                    )
                )
            {
                return Err(unreadable("response")(INVALID));
            }
        }
    }

    pub(super) fn run(
        mut self,
        thread: &str,
        prompt: &str,
        schema: Option<&str>,
    ) -> Result<String, PassError> {
        self.limit = self.pass.deadline;
        let started: Started = match schema {
            None => self.call(
                "review/start",
                &json!({
                    "threadId":thread, "delivery":"inline",
                    "target":{"type":"custom","instructions":prompt}
                }),
            )?,
            Some(schema) => self.call(
                "turn/start",
                &json!({
                    "threadId":thread, "environments":[],
                    "input":[{"type":"text","text":prompt}], "outputSchema":decode::<Value>(schema)?
                }),
            )?,
        };
        let failed = || unreadable("review")(INVALID);
        if started.turn.id.is_empty()
            || started.turn.status != "inProgress"
            || started.turn.error.is_some()
            || started.review_thread_id.as_deref() != schema.is_none().then_some(thread)
        {
            return Err(failed());
        }
        let answer = collect(thread, &started.turn.id, prompt, schema.is_none(), || {
            self.read()
        })?;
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
    mut next: impl FnMut() -> Result<Message, PassError>,
) -> Result<String, PassError> {
    let failed = || unreadable("review")(INVALID);
    let mut entered = false;
    let mut exited = None;
    let mut original = None;
    let mut saw_prompt = false;
    let answer = loop {
        let event = next()?;
        match event.method.as_deref() {
            Some(method @ ("item/started" | "item/completed")) => {
                let progress: Progress = decode_value(event.params)?;
                if progress.thread_id != thread || progress.turn_id != turn {
                    return Err(failed());
                }
                match progress.item {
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
                    // This built-in prompt is unavailable in Default and native
                    // review modes. Neither TJ nor a human will answer a request.
                    Response::AdditionalTools { tools } => {
                        if !tools.iter().all(|scope| {
                            scope.name == "functions"
                                && scope
                                    .tools
                                    .iter()
                                    .all(|tool| tool.name == "request_user_input")
                        }) {
                            return Err(failed());
                        }
                    }
                    Response::Message {
                        role,
                        content,
                        status,
                    } => {
                        if role == "user" && content.len() == 1 && content[0].text == prompt {
                            saw_prompt = true;
                        }
                        if role == "assistant" && status.is_some() {
                            if !saw_prompt
                                || original.is_some()
                                || status.as_deref() != Some("completed")
                            {
                                return Err(failed());
                            }
                            let [answer] = content.as_slice() else {
                                return Err(failed());
                            };
                            original = Some(answer.text.clone());
                        }
                    }
                    Response::Reasoning {} => {}
                }
            }
            Some("turn/completed") => {
                let done: Completed = decode_value(event.params)?;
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
                if text.trim().is_empty()
                    || !matches!(phase.as_deref(), None | Some("final_answer"))
                {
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
    if exited.as_deref() != Some(&answer) || !decode::<Native>(&text)?.check() {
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

    const CLEAN: &str = r#"{"findings":[],"overall_correctness":"patch is correct","overall_explanation":"Sound.","overall_confidence_score":0.95}"#;

    fn evidence(answer: &str) -> Vec<Value> {
        let event = |method, item| json!({"method":method,"params":{"turnId":"turn","threadId":"thread","item":item}});
        vec![
            event("item/completed", json!({"type":"enteredReviewMode"})),
            event(
                "rawResponseItem/completed",
                json!({"type":"message","role":"user","content":[{"text":"change"}]}),
            ),
            event(
                "rawResponseItem/completed",
                json!({"type":"message","role":"assistant","status":"completed","content":[{"text":answer}]}),
            ),
            event(
                "item/completed",
                json!({"type":"exitedReviewMode","review":"Sound."}),
            ),
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"turn","status":"completed","items":[{"type":"agentMessage","text":"Sound."}]}}}),
        ]
    }

    fn result(events: Vec<Value>) -> Result<String, PassError> {
        let mut events = events.into_iter();
        collect("thread", "turn", "change", true, || {
            decode_value(events.next())
        })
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
            collect("thread", "turn", "change", true, || Err(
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
