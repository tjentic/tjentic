use std::fs;

use super::{Pass, Returned, SCHEMA, unreadable};
use crate::domain::{
    client::Effort,
    review::{
        Candidate, Findings,
        ports::{PassError, Passes},
    },
};

/// The program a pass runs.
const PROGRAM: &str = "codex";
/// Read-only, and never asking: there is nobody to answer.
const SANDBOX: [&str; 5] = ["-s", "read-only", "-a", "never", "exec"];

/// Codex reviewing with one model at one effort.
#[derive(Debug, Clone)]
pub struct Codex {
    pass: Pass,
    model: String,
    effort: Effort,
}

impl Codex {
    /// Codex running `model`, a release Codex offers, at `effort`.
    pub fn new(pass: Pass, model: String, effort: Effort) -> Self {
        Self {
            pass,
            model,
            effort,
        }
    }

    /// Run `codex exec` with `arguments` before its options, reading `input` from standard
    /// input, and return the last message, which it writes to the scratch file `last`.
    fn exec(
        &self,
        arguments: &[&str],
        last: &str,
        input: Option<&str>,
    ) -> Result<String, PassError> {
        let last = self.pass.file(last);
        let mut command = self.pass.command(PROGRAM);
        command
            .args(SANDBOX)
            .args(arguments)
            .args(["--ephemeral", "--ignore-user-config", "-m", &self.model])
            .arg("-c")
            .arg(format!(
                "model_reasoning_effort=\"{}\"",
                self.effort.as_str()
            ))
            .arg("-o")
            .arg(&last);
        if input.is_some() {
            command.arg("-");
        }
        self.pass.run(command, input)?;
        let text = fs::read_to_string(&last).map_err(unreadable("last message"))?;
        if text.trim().is_empty() {
            return Err(unreadable("last message")("Codex wrote nothing"));
        }
        Ok(text)
    }
}

impl Passes for Codex {
    fn native(&self, candidate: &Candidate) -> Result<String, PassError> {
        self.exec(
            &["review", "--base", candidate.merge_base().as_str()],
            "native.txt",
            None,
        )
    }

    fn judge(&self, brief: &str) -> Result<Findings, PassError> {
        let schema = self.pass.file("schema.json");
        fs::write(&schema, SCHEMA).map_err(|source| PassError::Start {
            program: PROGRAM.to_owned(),
            source: source.into(),
        })?;
        let schema = schema.to_string_lossy();
        let text = self.exec(&["--output-schema", &schema], "findings.json", Some(brief))?;
        Returned::findings(&text)
    }
}
