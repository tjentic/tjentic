use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead as _, BufReader},
    path::Path,
};

use display_full_error::DisplayFullErrorExt as _;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

use super::{
    driver::{Driver, Seen, StartError},
    permissions::Permissions,
    rollout::Rollout,
    server::{self, Server},
};
use crate::domain::{
    session::{Handle, Screen, Start},
    subagent::{
        Finished,
        ports::{Output, Runner},
    },
};

/// How Codex words each refusal of a call that needed the user's yes, in what it answers the
/// model.
// WORKAROUND(codex 0.172.0, https://learn.chatgpt.com/docs/non-interactive-mode): `codex exec
// --json` prints no refused call, so its rollout's text tells. Remove when it prints one.
const REFUSALS: [&str; 5] = [
    // To leave the sandbox, or for more permissions in it.
    "; reject command \u{2014} you cannot ",
    // To write where the sandbox doesn't.
    "rejected by user approval settings",
    // To use another server's tool.
    "interactive approval is unavailable in exec mode",
    // By Codex's own reviewer, or for want of a verdict from it.
    "This action was rejected due to unacceptable risk.",
    "Automatic approval review failed",
];

/// What a run of Codex without a screen came back with couldn't be told.
#[derive(Debug, Error)]
pub enum FinishError {
    /// Its turn ended in an error.
    #[error("Codex stopped: {0}")]
    Failed(String),
    /// It printed no last message.
    #[error("Codex printed no answer{}{}", if .0.is_empty() { "" } else { ": " }, .0)]
    Nothing(String),
}

/// Which calls a run was refused couldn't be read.
#[derive(Debug, Error)]
enum RefusedError {
    #[error("Codex's app-server failed")]
    Server(#[from] server::Error),
    #[error("cannot read what Codex saved of it")]
    Rollout(#[source] io::Error),
    #[error("Codex kept no record of it")]
    Unrecorded,
}

/// A line `codex exec --json` prints.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum Printed {
    #[serde(rename = "thread.started")]
    Started { thread_id: Uuid },
    #[serde(rename = "item.completed")]
    Item { item: Item },
    #[serde(rename = "turn.failed")]
    Failed { error: Message },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    AgentMessage {
        text: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Message {
    message: String,
}

/// A line of a rollout that holds a call or its answer.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    ResponseItem {
        payload: Exchange,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Exchange {
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
    },
    CustomToolCall {
        call_id: String,
        name: String,
        input: String,
    },
    FunctionCallOutput {
        call_id: String,
        output: Value,
    },
    CustomToolCallOutput {
        call_id: String,
        output: Value,
    },
    #[serde(other)]
    Other,
}

impl Runner for Driver {
    type FinishError = FinishError;

    fn headless(
        &mut self,
        start: &Start,
        parent: Handle,
    ) -> impl Future<Output = Result<Screen, StartError>> {
        let permissions = self.permissions(parent);
        std::future::ready(self.launch(start, &Seen::Headless(permissions)))
    }

    fn finished(
        &mut self,
        output: Output<'_>,
    ) -> impl Future<Output = Result<Finished, FinishError>> {
        std::future::ready(self.said(output))
    }
}

impl Driver {
    /// The permissions the thread `parent` last recorded, or the strictest where they can't be read.
    pub(super) fn permissions(&self, parent: Handle) -> Permissions {
        let rollout = self.rollout_of(parent.native_id());
        let latest = rollout.ok().flatten().and_then(|mut rollout| {
            let latest = rollout.latest().ok()?;
            latest.permissions.clone()
        });
        latest.unwrap_or_default()
    }

    /// The rollout of `thread`, if Codex has it.
    fn rollout_of(&self, thread: Uuid) -> Result<Option<Rollout>, server::Error> {
        let mut server = Server::start(self.program().command(), env!("CARGO_PKG_VERSION"))?;
        let rollout = Rollout::of(&mut server, thread)?;
        server.close();
        Ok(rollout)
    }

    fn said(&self, output: Output<'_>) -> Result<Finished, FinishError> {
        let (thread, message) = Printed::answer(output)?;
        Ok(match self.refused(thread) {
            Ok(refused) => Finished { message, refused },
            Err(error) => Finished {
                message: error.told_after(&message),
                refused: Vec::new(),
            },
        })
    }

    /// Each call the run of `thread` was refused.
    fn refused(&self, thread: Uuid) -> Result<Vec<String>, RefusedError> {
        let rollout = self.rollout_of(thread)?.ok_or(RefusedError::Unrecorded)?;
        Line::refused(rollout.path()).map_err(RefusedError::Rollout)
    }
}

impl RefusedError {
    /// What the run said, `message`, which counts all the same, with this for its reader.
    fn told_after(&self, message: &str) -> String {
        format!(
            "{message}\n\nTJ couldn't read whether a call was refused for want of the user's yes: \
             {}.",
            self.display_full()
        )
    }
}

impl Printed {
    /// The thread of the run that left `output`, and its last message.
    fn answer(output: Output<'_>) -> Result<(Uuid, String), FinishError> {
        let mut thread = None;
        let mut last = None;
        for line in output.printed.split(|byte| *byte == b'\n') {
            match serde_json::from_slice(line) {
                Ok(Self::Started { thread_id }) => thread = Some(thread_id),
                Ok(Self::Item {
                    item: Item::AgentMessage { text },
                }) => last = Some(text),
                Ok(Self::Failed { error }) => return Err(FinishError::Failed(error.message)),
                Ok(Self::Item { item: Item::Other } | Self::Other) | Err(_) => {}
            }
        }
        thread
            .zip(last)
            .ok_or_else(|| FinishError::Nothing(output.errors.trim().to_owned()))
    }
}

impl Line {
    /// Each call that the thread with the rollout at `path` was refused, as the model made it.
    fn refused(path: &Path) -> io::Result<Vec<String>> {
        let mut calls = HashMap::new();
        let mut refused = Vec::new();
        for line in BufReader::new(File::open(path)?).split(b'\n') {
            let Ok(Self::ResponseItem { payload }) = serde_json::from_slice(&line?) else {
                continue;
            };
            match payload {
                Exchange::FunctionCall {
                    call_id,
                    name,
                    arguments: input,
                }
                | Exchange::CustomToolCall {
                    call_id,
                    name,
                    input,
                } => {
                    calls.insert(call_id, format!("{name}: {}", input.trim()));
                }
                Exchange::FunctionCallOutput { call_id, output }
                | Exchange::CustomToolCallOutput { call_id, output } => {
                    let output = output
                        .as_str()
                        .map_or_else(|| output.to_string(), str::to_owned);
                    if REFUSALS.iter().any(|refusal| output.contains(refusal)) {
                        refused.extend(calls.remove(&call_id));
                    }
                }
                Exchange::Other => {}
            }
        }
        Ok(refused)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_run_s_answer_is_its_last_message_unless_its_turn_failed() {
        let message = |text: &str| json!({"type": "item.completed", "item": {"id": "i", "type": "agent_message", "text": text}});
        let thread = "01a2ab91-597a-77b2-a308-d9217835f397";
        let started = json!({"type": "thread.started", "thread_id": thread});
        let failed = json!({"type": "turn.failed", "error": {"message": "no usage left"}});
        for (lines, expected) in [
            (
                vec![started.clone(), message("One"), message("Two")],
                Ok("Two"),
            ),
            (
                vec![started.clone(), message("One"), failed],
                Err("Codex stopped: no usage left"),
            ),
            (vec![started], Err("Codex printed no answer: it said why")),
        ] {
            let printed: String = lines.iter().map(|line| line.to_string() + "\n").collect();

            let answer = Printed::answer(Output {
                printed: printed.as_bytes(),
                errors: "it said why\n",
                folder: Path::new("/work"),
            });

            let answer = answer
                .map(|(of, message)| (of.to_string(), message))
                .map_err(|error| error.to_string());
            let expected = expected
                .map(|message| (thread.to_owned(), message.to_owned()))
                .map_err(str::to_owned);
            assert_eq!(answer, expected, "{printed}");
        }
    }

    #[test]
    fn what_a_run_said_counts_when_its_refused_calls_can_t_be_read() {
        let told = RefusedError::Unrecorded.told_after("Read it.");

        assert!(told.starts_with("Read it.\n"), "{told}");
        assert!(told.contains("no record"), "{told}");
    }

    #[test]
    fn each_call_the_model_was_refused_is_named() {
        // As codex 0.172.0 records them.
        let item = |payload: Value| json!({"type": "response_item", "payload": payload});
        let lines = [
            json!({"type": "session_meta", "payload": {}}),
            item(
                json!({"type": "function_call", "call_id": "1", "name": "exec_command",
                "arguments": "{\"cmd\":\"ls\"}"}),
            ),
            item(json!({"type": "function_call_output", "call_id": "1", "output": "a.txt"})),
            item(
                json!({"type": "function_call", "call_id": "2", "name": "exec_command",
                "arguments": "{\"cmd\":\"rm a\"}"}),
            ),
            item(
                json!({"type": "function_call_output", "call_id": "2", "output":
                "approval policy is Never; reject command \u{2014} you cannot ask for escalated \
                 permissions if the approval policy is Never"}),
            ),
            item(
                json!({"type": "custom_tool_call", "call_id": "3", "name": "apply_patch",
                "input": "*** Begin Patch\n"}),
            ),
            item(
                json!({"type": "custom_tool_call_output", "call_id": "3", "output": [{
                "type": "input_text", "text": "patch rejected: writing is blocked by read-only \
                 sandbox; rejected by user approval settings"}]}),
            ),
        ];
        let file = tempfile::NamedTempFile::new().unwrap();
        let text: String = lines.iter().map(|line| line.to_string() + "\n").collect();
        std::fs::write(file.path(), text).unwrap();

        assert_eq!(
            Line::refused(file.path()).unwrap(),
            [
                "exec_command: {\"cmd\":\"rm a\"}",
                "apply_patch: *** Begin Patch"
            ]
        );
    }
}
