use serde::Deserialize;

use super::{Pass, Returned, SCHEMA, unreadable};
use crate::domain::{
    client::Effort,
    review::{
        Candidate, Findings,
        ports::{PassError, Passes},
    },
};

const PROGRAM: &str = "claude";
/// Settings and tools for both passes.
///
/// No settings load: not the developer's, so their plugins stay out, and not the checkout's,
/// since a pull request controls them and they can allow tools or start MCP servers. Hooks are
/// off and no transcript is kept.
const ISOLATION: [&str; 9] = [
    "--output-format",
    "json",
    "--no-session-persistence",
    "--setting-sources",
    "",
    "--settings",
    r#"{"disableAllHooks":true}"#,
    "--permission-mode",
    "dontAsk",
];
/// Claude reads files inside the checkout without a rule, and is refused outside it. These git
/// commands read only the repository, except with the options [`REFUSED`] names. `ls-files`
/// isn't one: its `-X<file>` reads a pattern file anywhere.
const READ_ONLY: &str = "Bash(git diff:*) Bash(git show:*) Bash(git log:*) \
                         Bash(git merge-base:*) Bash(git rev-parse:*)";
/// Options that read any file, write one, or run a configured program, as the shortest
/// prefixes git accepts for them, and paths outside the checkout, alone or attached to an
/// option, given which `git diff` compares any two files as `--no-index` would. A refusal
/// matches anywhere in the command.
const REFUSED: &str = "Bash(git *--outp*) Bash(git *--no-i*) Bash(git *--ext*) Bash(git *--text*) \
                       Bash(git *-O*) Bash(git *--ord*) Bash(git * /*) Bash(git *=/*) \
                       Bash(git *../*) Bash(git * ~*) Bash(git *=~*)";

/// Claude Code reviewing with one model at one effort.
#[derive(Debug, Clone)]
pub struct Claude {
    pass: Pass,
    model: String,
    effort: Effort,
}

impl Claude {
    /// Claude running `model`, as Claude names it, at `effort`.
    pub fn new(pass: Pass, model: String, effort: Effort) -> Self {
        Self {
            pass,
            model,
            effort,
        }
    }

    /// Run `prompt`, the arguments after `-p`, reading `input` from standard input, and return
    /// the JSON it printed once it reports success.
    fn ask(&self, prompt: &[&str], input: Option<&str>) -> Result<String, PassError> {
        let mut command = self.pass.command(PROGRAM);
        command
            .arg("-p")
            .args(prompt)
            .args(["--model", &self.model, "--effort", self.effort.as_str()])
            .args(["--allowedTools", READ_ONLY, "--disallowedTools", REFUSED])
            .args(ISOLATION);
        let output = self.pass.run(command, input).map_err(Outcome::explain)?;
        let result: Outcome = serde_json::from_str(&output).map_err(unreadable("result"))?;
        if result.subtype != "success" || result.is_error {
            return Err(PassError::Failed {
                program: PROGRAM.to_owned(),
                status: result.subtype,
                said: result.result.unwrap_or_default(),
            });
        }
        Ok(output)
    }
}

impl Passes for Claude {
    fn native(&self, candidate: &Candidate) -> Result<String, PassError> {
        let prompt = format!(
            "/code-review {} {}",
            self.effort.as_str(),
            candidate.range()
        );
        let output = self.ask(&[&prompt], None)?;
        let result: Outcome = serde_json::from_str(&output).map_err(unreadable("review"))?;
        result
            .result
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| unreadable("review")("the built-in review returned nothing"))
    }

    fn judge(&self, brief: &str) -> Result<Findings, PassError> {
        let output = self.ask(&["--json-schema", SCHEMA], Some(brief))?;
        let structured: Structured =
            serde_json::from_str(&output).map_err(unreadable("findings"))?;
        Findings::try_from(structured.structured_output).map_err(unreadable("findings"))
    }
}

/// How a pass ended, as `--output-format json` prints it.
#[derive(Deserialize)]
struct Outcome {
    subtype: String,
    is_error: bool,
    result: Option<String>,
}

impl Outcome {
    /// A failure whose last line is Claude's JSON result, saying the result's text instead.
    fn explain(error: PassError) -> PassError {
        let PassError::Failed {
            program,
            status,
            said,
        } = error
        else {
            return error;
        };
        let said = match serde_json::from_str::<Self>(&said) {
            Ok(outcome) => outcome
                .result
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(outcome.subtype),
            Err(_) => said,
        };
        PassError::Failed {
            program,
            status,
            said,
        }
    }
}

/// A second pass's findings, as `--json-schema` adds them to the result.
#[derive(Deserialize)]
struct Structured {
    structured_output: Returned,
}
