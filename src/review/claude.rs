mod brief;

use serde::Deserialize;
use thiserror::Error;

use self::brief::Brief;
use super::{DIFF, Pass, Returned, SINCE_DIFF, Schema, unreadable};
use crate::agents::claude::AGENT;
use crate::domain::{
    agent::{Effort, Model},
    lane::Lane,
    review::{
        Candidate, Change, Findings, Reviewer, Standards,
        ports::{PassError, Passes, Said},
        record::Record,
    },
};

/// How a pass reads [`DIFF`], which can be longer than one read returns.
const WHOLE_DIFF: &str = "Read all of it: when one Read can't return the whole file, read it \
                          in parts with offset and limit until you reach its end.";
const PROGRAM: &str = "claude";
/// What Claude's result names as its command when `/code-review` ran (Claude Code 2.1.335).
const CODE_REVIEW: &str = "code_review";
/// What Claude's result gives as `api_error` when the account's plan or spend limit refused the
/// model, whichever limit it was. A passing rate limit or an overload has none (Claude Code
/// 2.1.332 and 2.1.358).
const LIMIT_REACHED: &str = "usage_limit_reached";
/// Settings and tools for both passes.
///
/// No settings load: not the developer's, so their plugins stay out, and not the checkout's,
/// since a pull request controls them and they can allow tools or start MCP servers. No MCP
/// server starts, not even the developer's own. Hooks and auto-memory are off, so no memory
/// folder under the developer's profile is named, and no transcript is kept.
const ISOLATION: [&str; 10] = [
    "--output-format",
    "json",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--setting-sources",
    "",
    "--settings",
    r#"{"disableAllHooks":true,"autoMemoryEnabled":false}"#,
    "--permission-mode",
    "dontAsk",
];
/// The only tools Claude has: it reads, greps and globs inside the checkout, which holds only
/// the pull request's commits, and is refused outside it, a symlink's target included (tested
/// 2 Dec 2026). A list of what it may use, not of what it may not, so no shell, web tool or
/// tool a later Claude adds can reach past the checkout.
const TOOLS: &str = "Read,Grep,Glob";
/// The efforts `/code-review` takes as its level and `--effort` accepts. `ultra` is a review
/// in the cloud, which a pass confined to the checkout can't run.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The variables by which a developer or a parent session can change the model, its effort or
/// its thinking under `--model` and `--effort`, each model's default among them, as
/// Claude Code 2.1.335 reads them. A pass runs without them, so it runs at the lane's setting
/// and the comment names what ran.
const OVERRIDES: [&str; 10] = [
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_CODE_EFFORT_LEVEL",
    "MAX_THINKING_TOKENS",
];

/// An effort Claude's built-in review doesn't take.
#[derive(Debug, Error)]
#[error(
    "Claude's review takes no effort {:?}: set lane {lane}'s Claude effort to low, medium, \
     high, xhigh or max",
    effort.as_str()
)]
pub struct UnsupportedEffort {
    lane: Lane,
    effort: Effort,
}

/// The models that do `model`'s work while it is at a usage or spend limit, in the order to try
/// them. Only Opus and Sonnet stand in: Haiku would weaken the work most, and Fable is kept for the
/// most critical work.
fn stand_ins(model: &Model) -> &'static [Model] {
    static OPUS_FIRST: [Model; 2] = [Model::named("opus"), Model::named("sonnet")];
    static SONNET_FIRST: [Model; 2] = [Model::named("sonnet"), Model::named("opus")];
    match model.as_str() {
        "fable" => &OPUS_FIRST,
        "opus" => &SONNET_FIRST[..1],
        "sonnet" => &OPUS_FIRST[..1],
        "haiku" => &SONNET_FIRST,
        _ => &[],
    }
}

/// Claude Code reviewing with one model at one effort.
#[derive(Debug, Clone)]
pub struct Claude {
    pass: Pass,
    reviewer: Reviewer,
}

impl Claude {
    /// Claude running `model`'s newest release at `effort`, the setting of `lane`.
    ///
    /// # Errors
    ///
    /// [`UnsupportedEffort`] when `/code-review` doesn't take `effort`.
    pub fn new(
        pass: Pass,
        model: Model,
        effort: Effort,
        lane: Lane,
    ) -> Result<Self, UnsupportedEffort> {
        if !EFFORTS.contains(&effort.as_str()) {
            return Err(UnsupportedEffort { lane, effort });
        }
        Ok(Self {
            pass,
            reviewer: Reviewer::new(AGENT, lane, model, effort),
        })
    }

    /// Run `prompt`, the arguments after `-p`, reading `input` from standard input, and return
    /// the JSON it printed once it reports success.
    fn ask(&self, prompt: &[&str], input: Option<&str>) -> Result<String, PassError> {
        let mut command = self.pass.command(PROGRAM);
        command
            .arg("-p")
            .args(prompt)
            .args(["--model", self.reviewer.model().as_str()])
            .args(["--effort", self.reviewer.effort().as_str()])
            .args(["--tools", TOOLS])
            .args(ISOLATION);
        for variable in OVERRIDES {
            command.env_remove(variable);
        }
        let output = self.pass.run(command, input).map_err(Outcome::explain)?;
        let result: Outcome = serde_json::from_str(&output).map_err(unreadable("result"))?;
        if result.subtype != "success" || result.is_error {
            let limited = result.is_limited();
            // A result can report an error under the subtype `success`.
            let status = if result.subtype == "success" {
                "is_error".to_owned()
            } else {
                result.subtype
            };
            return Err(PassError::Failed {
                program: PROGRAM.to_owned(),
                status,
                said: Said::new(result.result.unwrap_or_default()),
                limited,
            });
        }
        Ok(output)
    }
}

impl Passes for Claude {
    fn reviewer(&self) -> &Reviewer {
        &self.reviewer
    }

    fn stand_in(&self) -> Option<Box<dyn Passes>> {
        Some(Box::new(Self {
            pass: self.pass.clone(),
            reviewer: self.reviewer.stand_in(stand_ins)?,
        }))
    }

    fn native(&self, candidate: &Candidate) -> Result<String, PassError> {
        // A later review reads the change since an earlier one, from that head moved onto
        // today's base, which is a tree: the range names it, and the diff holds it.
        let (diff, context) = match candidate.since() {
            Some(since) => (
                SINCE_DIFF,
                format!(
                    " It is the change since round {}'s review; the whole pull request's diff, \
                     {}, is in {DIFF}, which you may read for context.",
                    since.round(),
                    candidate.range()
                ),
            ),
            None => (DIFF, String::new()),
        };
        let prompt = format!(
            "/code-review {} {}\n\nYou have no shell. The change's diff is in {diff}; read it \
             with the Read tool. {WHOLE_DIFF}{context}",
            self.reviewer.effort().as_str(),
            candidate.reviewed_range()
        );
        let output = self.ask(&[&prompt], None)?;
        let result: Outcome = serde_json::from_str(&output).map_err(unreadable("review"))?;
        // A Claude that stopped running `/code-review` as its command would answer as an
        // ordinary prompt, which is no built-in review.
        if result.local_command.as_deref() != Some(CODE_REVIEW) {
            return Err(unreadable("review")(
                "Claude didn't run its built-in /code-review",
            ));
        }
        result
            .result
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| unreadable("review")("the built-in review returned nothing"))
    }

    fn judge(
        &self,
        candidate: &Candidate,
        change: &Change,
        native: &str,
        standards: &Standards,
        record: &Record,
    ) -> Result<Findings, PassError> {
        let brief = Brief::new(candidate, change, native, standards, record);
        let schema = Schema::new(standards.conventions(), record, self.pass.parts());
        let output = self.ask(
            &["--json-schema", &schema.to_string()],
            Some(&brief.to_string()),
        )?;
        let structured: Structured =
            serde_json::from_str(&output).map_err(unreadable("findings"))?;
        let findings =
            Findings::try_from(structured.structured_output).map_err(unreadable("findings"))?;
        schema.check(&findings).map_err(unreadable("findings"))?;
        // A reviewer names a path as the brief spells it.
        Ok(findings.spelled_as(|entry| brief.path(entry)))
    }
}

/// How a pass ended, as `--output-format json` prints it.
#[derive(Deserialize)]
struct Outcome {
    subtype: String,
    is_error: bool,
    result: Option<String>,
    /// The built-in command the prompt ran, such as [`CODE_REVIEW`].
    local_command: Option<String>,
    /// Claude's name for the API error that ended the pass, such as [`LIMIT_REACHED`].
    api_error: Option<String>,
}

impl Outcome {
    /// Whether the model reached a usage or spend limit.
    fn is_limited(&self) -> bool {
        self.api_error.as_deref() == Some(LIMIT_REACHED)
    }

    /// A failure whose last line is Claude's JSON result, saying the result's text instead, and
    /// whether a limit caused it.
    fn explain(error: PassError) -> PassError {
        let PassError::Failed {
            program,
            status,
            said,
            limited,
        } = error
        else {
            return error;
        };
        let (said, limited) = match serde_json::from_str::<Self>(said.as_str()) {
            Ok(outcome) => {
                let limited = outcome.is_limited();
                let text = outcome
                    .result
                    .filter(|text| !text.trim().is_empty())
                    .unwrap_or(outcome.subtype);
                (Said::new(text), limited)
            }
            Err(_) => (said, limited),
        };
        PassError::Failed {
            program,
            status,
            said,
            limited,
        }
    }
}

/// A second pass's findings, as `--json-schema` adds them to the result.
#[derive(Deserialize)]
struct Structured {
    structured_output: Returned,
}
