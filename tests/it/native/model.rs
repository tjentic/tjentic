//! A loopback model: an HTTP server speaking Claude's Messages and Codex's Responses streams,
//! which records every request a client sends and answers each with the turn a case scripted: a
//! call to one of TJ's tools or of the client's own, or text.

use std::{
    fmt::Write as _,
    io::{BufRead, BufReader, Read, Write},
    iter,
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use serde_json::{Value, json};

/// The server, which runs until the test process ends.
pub(super) struct Model {
    port: u16,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    requests: Vec<Value>,
    calls: Vec<Call>,
    /// The call after which the next answer waits for its sender to be dropped.
    held: Option<(String, Receiver<()>)>,
    /// The prompt of the turn to refuse, as [`Model::refuse`] says.
    refused: Option<String>,
    /// The later prompt whose requests are answered all the same.
    answered: Option<String>,
}

/// A call that a turn asks the client to make, once: the next one, unless it waits for its own.
#[derive(Clone)]
struct Call {
    id: String,
    /// The tool's name in Claude's Messages.
    claude: String,
    /// The tool's name in Codex's Responses, and the namespace Codex gives it, if any.
    codex: (String, Option<String>),
    arguments: Value,
    /// The prompt of the conversation that makes it, as [`Model::only_when_asked`] says.
    prompt: Option<String>,
    /// Whether the conversation then fills the model's context.
    fills_context: bool,
    sent: bool,
}

impl Call {
    /// Whether `request` offers the tool, where it is TJ's: Codex takes a turn before it has loaded
    /// those of its tool servers. It gives some models their tools in an item of the conversation.
    fn is_offered(&self, request: &Value) -> bool {
        let (name, Some(namespace)) = &self.codex else {
            return true;
        };
        let listed = |holder: &Value, name: &str| {
            let mut tools = holder["tools"].as_array().into_iter().flatten();
            tools.find(|tool| tool["name"] == name).cloned()
        };
        let items = request["input"].as_array().into_iter().flatten();
        iter::once(request).chain(items).any(|holder| {
            listed(holder, &self.claude).is_some()
                || listed(holder, namespace).is_some_and(|space| listed(&space, name).is_some())
        })
    }

    /// The call as a Responses `function_call` item, in its namespace if it has one.
    fn codex(&self, id: &str) -> Value {
        let (name, namespace) = &self.codex;
        let mut item = json!({
            "type": "function_call",
            "id": id,
            "call_id": self.id,
            "name": name,
            "arguments": self.arguments.to_string(),
        });
        if let Some(namespace) = namespace {
            item["namespace"] = json!(namespace);
        }
        item
    }
}

/// What a reply says, in either protocol.
enum Reply {
    /// Make this call.
    Call(Call),
    /// End the turn with text.
    Done,
}

impl Model {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let state = Arc::clone(&shared);
                thread::spawn(move || answer(&stream, &state));
            }
        });
        Self { port, state }
    }

    /// The base URL, without Codex's `/v1`.
    pub(super) fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Every model request so far, as JSON.
    pub(super) fn requests(&self) -> Vec<Value> {
        self.state().requests.clone()
    }

    /// The first request whose user message holds a text block that is exactly `prompt`: a title
    /// or a summary can quote a prompt, but only the user's own message starts the turn.
    pub(super) fn request_with(&self, prompt: &str) -> Option<Value> {
        self.state()
            .requests
            .iter()
            .find(|request| asks(request, prompt))
            .cloned()
    }

    /// How many requests hold `prompt` as [`Self::request_with`] says.
    pub(super) fn times_asked(&self, prompt: &str) -> usize {
        let state = self.state();
        let asked = state.requests.iter();
        asked.filter(|request| asks(request, prompt)).count()
    }

    /// Whether a turn made the scripted call `call`.
    pub(super) fn has_made(&self, call: &str) -> bool {
        let state = self.state();
        state.calls.iter().any(|made| made.id == call && made.sent)
    }

    /// Makes the next turn that is offered TJ's tool `name` call it once with `arguments`, then
    /// end. Returns the call's ID, which the client's result names.
    pub(super) fn call_tj(&self, name: &str, arguments: Value) -> String {
        self.script(
            format!("mcp__tj__{name}"),
            (name.to_owned(), Some("mcp__tj".to_owned())),
            arguments,
        )
    }

    /// Makes the next turn call Claude's own tool `name` once with `arguments`, as
    /// [`Self::call_tj`] does for TJ's.
    pub(super) fn call_claude(&self, name: &str, arguments: Value) -> String {
        self.script(name.to_owned(), (String::new(), None), arguments)
    }

    /// Makes the next turn call Codex's own tool `name`, of the tool namespace `namespace` if any,
    /// once with `arguments`, as [`Self::call_tj`] does for TJ's.
    pub(super) fn call_codex(
        &self,
        namespace: Option<&str>,
        name: &str,
        arguments: Value,
    ) -> String {
        self.script(
            String::new(),
            (name.to_owned(), namespace.map(str::to_owned)),
            arguments,
        )
    }

    /// Leaves the last scripted call to the conversation that `prompt` starts, such as a
    /// subagent's, whatever others ask meanwhile. A client's own screen also sends requests of its
    /// own, such as a title's, which can come first.
    pub(super) fn only_when_asked(&self, prompt: &str) {
        let mut state = self.state();
        let call = state.calls.last_mut().expect("a scripted call");
        call.prompt = Some(prompt.to_owned());
    }

    /// Says that the conversation fills the model's context once it makes the call `call`, so Codex
    /// compacts it before it goes on.
    #[cfg(unix)]
    pub(super) fn fill_context_with(&self, call: &str) {
        let mut state = self.state();
        let call = state.calls.iter_mut().find(|made| made.id == call);
        call.expect("a scripted call").fills_context = true;
    }

    /// Leaves the turn that makes the call `call` unfinished, once the client has returned what
    /// the call gave, until what this returns is dropped.
    pub(super) fn hold_after(&self, call: &str) -> Sender<()> {
        let (sender, dropped) = mpsc::channel();
        self.state().held = Some((call.to_owned(), dropped));
        sender
    }

    /// Refuses each request that asks `prompt`, as the API does one it can't answer, until this
    /// is given `None`. A client can send one again before it gives up.
    #[cfg(unix)]
    pub(super) fn refuse(&self, prompt: Option<&str>) {
        let mut state = self.state();
        state.refused = prompt.map(str::to_owned);
        state.answered = None;
    }

    /// Refuses each request that asks `prompt`, as [`Self::refuse`] does, unless it goes on to ask
    /// `later`.
    #[cfg(unix)]
    pub(super) fn refuse_until(&self, prompt: &str, later: &str) {
        let mut state = self.state();
        state.refused = Some(prompt.to_owned());
        state.answered = Some(later.to_owned());
    }

    fn script(&self, claude: String, codex: (String, Option<String>), arguments: Value) -> String {
        let call = format!("call_{}", serial());
        self.state().calls.push(Call {
            id: call.clone(),
            claude,
            codex,
            arguments,
            prompt: None,
            fills_context: false,
            sent: false,
        });
        call
    }

    /// The text the client returned for the call `call`, from the request that carried it.
    pub(super) fn output(&self, call: &str) -> Option<String> {
        self.state()
            .requests
            .iter()
            .find_map(|request| result(request, call))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Reads one request from `stream` and answers it, closing the connection after.
fn answer(stream: &TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    let mut start = String::new();
    reader.read_line(&mut start).unwrap();
    let path = start
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().unwrap(),
            "content-encoding" | "transfer-encoding" => {
                panic!("the loopback model reads only plain bodies, not {name}: {value}")
            }
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if path.ends_with("/messages") || path.ends_with("/responses") {
        let held = {
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            state.requests.push(request.clone());
            let held = &mut state.held;
            held.take_if(|(call, _)| result(&request, call).is_some())
        };
        if let Some((_, dropped)) = held {
            // Nothing is sent: it ends once the sender is dropped.
            let _ = dropped.recv();
        }
    }
    let refused = {
        let state = state.lock().unwrap_or_else(PoisonError::into_inner);
        let asked =
            |prompt: &Option<String>| prompt.as_ref().is_some_and(|prompt| asks(&request, prompt));
        asked(&state.refused) && !asked(&state.answered)
    };
    let status = if refused { "400 Bad Request" } else { "200 OK" };
    let (kind, payload) = if refused {
        let error = json!({"type":"error","error":{"type":"invalid_request_error","message":"Refused by the test"}});
        ("application/json", error.to_string())
    } else if path.ends_with("/messages") {
        // Only a streamed request is a turn of the conversation; one that isn't, such as a
        // title, never takes the scripted call.
        let streamed = request["stream"] == true;
        let asked = request["model"].clone();
        let reply = reply(state, &request, streamed);
        if streamed {
            ("text/event-stream", events(&messages(&reply, &asked)))
        } else {
            ("application/json", message(&reply, &asked).to_string())
        }
    } else if path.ends_with("/responses") {
        let reply = reply(state, &request, true);
        ("text/event-stream", events(&responses(&reply)))
    } else {
        ("application/json", "{}".to_owned())
    };
    let mut stream = stream;
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
}

/// Decides the reply to `request`: the scripted call, once, if `scripted` allows it,
/// and otherwise text.
fn reply(state: &Mutex<State>, request: &Value, scripted: bool) -> Reply {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let next = state.calls.iter_mut().find(|call| {
        let its = call.prompt.as_ref();
        !call.sent && its.is_none_or(|prompt| asks(request, prompt)) && call.is_offered(request)
    });
    match next {
        Some(call) if scripted => {
            call.sent = true;
            Reply::Call(call.clone())
        }
        _ => Reply::Done,
    }
}

/// Server-sent events, each named by its `type`.
fn events(events: &[Value]) -> String {
    let mut stream = String::new();
    for event in events {
        let name = event["type"].as_str().unwrap();
        writeln!(stream, "event: {name}\ndata: {event}\n").unwrap();
    }
    stream
}

/// A complete Messages reply from the model `asked`, for a request that doesn't stream.
fn message(reply: &Reply, asked: &Value) -> Value {
    let (content, stop) = match reply {
        Reply::Call(call) => (
            json!([{"type": "tool_use", "id": call.id, "name": call.claude, "input": call.arguments}]),
            "tool_use",
        ),
        Reply::Done => (json!([{"type": "text", "text": "Done."}]), "end_turn"),
    };
    json!({
        "id": format!("msg_{}", serial()),
        "type": "message",
        "role": "assistant",
        "model": asked,
        "content": content,
        "stop_reason": stop,
        "usage": {"input_tokens": 1, "output_tokens": 1},
    })
}

/// A streamed Messages reply from the model `asked`.
fn messages(reply: &Reply, asked: &Value) -> Vec<Value> {
    let (block, delta, stop) = match reply {
        Reply::Call(call) => (
            json!({"type": "tool_use", "id": call.id, "name": call.claude, "input": {}}),
            json!({"type": "input_json_delta", "partial_json": call.arguments.to_string()}),
            "tool_use",
        ),
        Reply::Done => (
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": "Done."}),
            "end_turn",
        ),
    };
    let mut start = message(&Reply::Done, asked);
    start["content"] = json!([]);
    start["stop_reason"] = Value::Null;
    vec![
        json!({"type": "message_start", "message": start}),
        json!({"type": "content_block_start", "index": 0, "content_block": block}),
        json!({"type": "content_block_delta", "index": 0, "delta": delta}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 1}}),
        json!({"type": "message_stop"}),
    ]
}

/// A streamed Responses reply.
fn responses(reply: &Reply) -> Vec<Value> {
    let id = serial();
    let item = match reply {
        Reply::Call(call) => call.codex(&format!("fc_{id}")),
        Reply::Done => json!({
            "type": "message",
            "id": format!("msg_{id}"),
            "role": "assistant",
            "content": [{"type": "output_text", "text": "Done."}],
        }),
    };
    let input = match reply {
        Reply::Call(call) if call.fills_context => 1_000_000,
        _ => 1,
    };
    let response = json!({
        "id": format!("resp_{id}"),
        "object": "response",
        "status": "completed",
        "output": [item],
        "usage": {"input_tokens": input, "output_tokens": 1, "total_tokens": input + 1},
    });
    let mut created = response.clone();
    created["status"] = json!("in_progress");
    created["output"] = json!([]);
    vec![
        json!({"type": "response.created", "response": created}),
        json!({"type": "response.output_item.added", "output_index": 0, "item": item}),
        json!({"type": "response.output_item.done", "output_index": 0, "item": item}),
        json!({"type": "response.completed", "response": response}),
    ]
}

/// The output of the call `call` anywhere in `value`: Claude's `tool_result` block or Codex's
/// `function_call_output` item.
fn result(value: &Value, call: &str) -> Option<String> {
    match value {
        Value::Object(fields) => {
            let named = fields.get("tool_use_id").or_else(|| fields.get("call_id"));
            let output = fields.get("content").or_else(|| fields.get("output"));
            if named.and_then(Value::as_str) == Some(call)
                && matches!(
                    fields.get("type").and_then(Value::as_str),
                    Some("tool_result" | "function_call_output")
                )
            {
                return output.map(text);
            }
            fields.values().find_map(|child| result(child, call))
        }
        Value::Array(items) => items.iter().find_map(|child| result(child, call)),
        _ => None,
    }
}

/// The text in a tool result, which is a string or a list of text blocks.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(text).collect(),
        Value::Object(fields) => fields.get("text").map_or_default(text),
        _ => String::new(),
    }
}

/// Whether `request` has a user message with a text block that is exactly `prompt`, in Claude's
/// `messages` or Codex's `input`.
fn asks(request: &Value, prompt: &str) -> bool {
    ["messages", "input"]
        .iter()
        .filter_map(|field| request[field].as_array())
        .flatten()
        .filter(|message| message["role"] == "user")
        .any(|message| match &message["content"] {
            Value::String(text) => text == prompt,
            Value::Array(blocks) => blocks.iter().any(|block| block["text"] == prompt),
            _ => false,
        })
}

/// How many times `text` occurs in the strings anywhere in `value`.
pub(super) fn occurrences(value: &Value, text: &str) -> usize {
    match value {
        Value::String(string) => string.matches(text).count(),
        Value::Array(items) => items.iter().map(|item| occurrences(item, text)).sum(),
        Value::Object(fields) => fields.values().map(|item| occurrences(item, text)).sum(),
        _ => 0,
    }
}

/// A number no other reply or call in this test process has, for their IDs.
fn serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
