use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use super::{Driver, STRICTEST, Seen, StartError};
use crate::domain::{
    session::{Handle, Screen, Start},
    subagent::{
        Finished,
        ports::{Output, Runner},
    },
};

/// What a run of Claude without a screen came back with couldn't be told.
#[derive(Debug, Error)]
pub enum FinishError {
    /// It printed no result.
    #[error("Claude printed no result{}{}", if .0.is_empty() { "" } else { ": " }, .0)]
    Nothing(String),
    /// Its result says it failed.
    #[error("Claude stopped with {status}: {said}")]
    Failed {
        /// What Claude calls the failure.
        status: String,
        /// What it said.
        said: String,
    },
}

/// The result `--output-format json` prints.
#[derive(Deserialize)]
struct Printed {
    subtype: String,
    is_error: bool,
    result: Option<String>,
    #[serde(default)]
    permission_denials: Vec<Denial>,
}

/// A call Claude refused, since nobody was there to allow it.
#[derive(Deserialize)]
struct Denial {
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
    /// Whether auto mode refused it unchecked, which alone makes the result an error, though
    /// Claude did the rest (2.1.358).
    auto_mode_unchecked: Option<Value>,
}

impl Denial {
    /// The call as a person would name it: the tool, and what it was for.
    fn call(&self) -> String {
        let named = ["command", "file_path", "url", "query", "pattern"]
            .into_iter()
            .find_map(|field| self.tool_input.get(field)?.as_str());
        match named {
            Some(named) => format!("{}: {named}", self.tool_name),
            None => self.tool_name.clone(),
        }
    }
}

impl Runner for Driver {
    type FinishError = FinishError;

    fn headless(
        &mut self,
        start: &Start,
        parent: Handle,
    ) -> impl Future<Output = Result<Screen, StartError>> {
        let last = self.history().last(parent.native_id()).ok().flatten();
        let mode = last.and_then(|last| last.permission_mode);
        let mode = mode.as_deref().unwrap_or(STRICTEST);
        std::future::ready(self.launch(start, Seen::Headless { mode }))
    }

    fn finished(
        &mut self,
        output: Output<'_>,
    ) -> impl Future<Output = Result<Finished, FinishError>> {
        std::future::ready(Printed::finished(output))
    }
}

impl Printed {
    fn finished(output: Output<'_>) -> Result<Finished, FinishError> {
        let printed = output.printed.trim_ascii();
        let last = printed.rsplit(|byte| *byte == b'\n').next();
        let result: Self = last
            .and_then(|line| serde_json::from_slice(line).ok())
            .ok_or_else(|| FinishError::Nothing(output.errors.trim().to_owned()))?;
        let unchecked = result
            .permission_denials
            .iter()
            .any(|denial| denial.auto_mode_unchecked.is_some());
        if result.subtype != "success" || (result.is_error && !unchecked) {
            let said = result.result.unwrap_or_default();
            let said = if said.trim().is_empty() {
                output.errors.trim().to_owned()
            } else {
                said
            };
            return Err(FinishError::Failed {
                // A result can report an error under the subtype `success`.
                status: if result.subtype == "success" {
                    "an error".to_owned()
                } else {
                    result.subtype
                },
                said,
            });
        }
        Ok(Finished {
            message: result.result.unwrap_or_default(),
            refused: result.permission_denials.iter().map(Denial::call).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    fn finished(printed: &str) -> Result<Finished, String> {
        Printed::finished(Output {
            printed: printed.as_bytes(),
            errors: "it said why\n",
            folder: Path::new("/work"),
        })
        .map_err(|error| error.to_string())
    }

    #[test]
    fn a_run_comes_back_with_its_last_message_and_each_call_it_was_refused() {
        // As Claude Code 2.1.332 and 2.1.358 print it.
        let refused = |unchecked: bool| {
            let mut bash = json!({"tool_name": "Bash", "tool_use_id": "t",
                "tool_input": {"command": "touch b", "description": "d"}});
            if unchecked {
                bash["auto_mode_unchecked"] = json!("no_check_in_session");
            }
            let other = json!({"tool_name": "mcp__x__send", "tool_input": {"to": "you"}});
            json!([bash, other])
        };
        let said = |message: &str, refused: &[&str]| {
            Ok(Finished {
                message: message.to_owned(),
                refused: refused.iter().map(|&call| call.to_owned()).collect(),
            })
        };
        let result = |subtype: &str, is_error: bool, denials| {
            json!({"type": "result", "subtype": subtype, "is_error": is_error, "result": "Done.",
                "permission_denials": denials})
            .to_string()
        };
        let both = ["Bash: touch b", "mcp__x__send"];

        for (printed, expected) in [
            (result("success", false, json!([])), said("Done.", &[])),
            (
                result("success", false, refused(false)),
                said("Done.", &both),
            ),
            // Only the unchecked calls failed.
            (result("success", true, refused(true)), said("Done.", &both)),
            (
                format!("a warning\n{}\n", result("success", false, json!([]))),
                said("Done.", &[]),
            ),
            (
                result("success", true, json!([])),
                Err("Claude stopped with an error: Done.".to_owned()),
            ),
            (
                json!({"subtype": "error_max_turns", "is_error": true}).to_string(),
                Err("Claude stopped with error_max_turns: it said why".to_owned()),
            ),
            (
                String::new(),
                Err("Claude printed no result: it said why".to_owned()),
            ),
        ] {
            assert_eq!(finished(&printed), expected, "{printed}");
        }
    }
}
