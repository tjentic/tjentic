use serde::Deserialize;
use serde_json::value::RawValue;
use thiserror::Error;

use super::{
    DIFF, Pass, SINCE_DIFF, WHOLE_DIFF,
    adapter::{Adapter, Confined, Unavailable},
    unreadable,
};
use crate::domain::{
    client::{Client, Effort, Family},
    lane::{Ladder, Lane},
    review::{
        Candidate, Model,
        ports::{Cause, PassError, Said},
    },
};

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
/// its thinking under `--model` and `--effort`, each model family's default among them, as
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
    "Claude's review takes no effort {:?}: set the Claude effort to low, medium, high, xhigh or max",
    .0.as_str()
)]
struct UnsupportedEffort(Effort);

/// Claude Code's built-in review and structured headless response.
#[derive(Debug, Clone, Copy)]
pub struct Claude;

impl Adapter for Claude {
    fn name(&self) -> &'static str {
        PROGRAM
    }

    fn default_model(&self, ladder: &Ladder, lane: Lane) -> Option<Model> {
        let setting = ladder.setting(lane, Client::Claude);
        Some(
            Model::new(setting.family().to_string(), setting.effort().clone())
                .expect("Claude's families have nonblank names"),
        )
    }

    fn model_provided(&self, ladder: &Ladder, lane: Lane) -> bool {
        ladder.explicit_model(lane, Client::Claude).is_some()
    }

    // Claude sessions keep their configured lane selection. Only Codex
    // currently supplies a verified turn model.
    fn current(
        &self,
        _: &Pass,
        _: &crate::domain::session::Caller,
    ) -> Result<Option<String>, Cause> {
        Ok(None)
    }

    fn readiness(&self, _pass: &Pass, model: &Model) -> Result<Model, Unavailable> {
        Family::parse(model.name(), Client::Claude).map_err(|_| Unavailable::UnsupportedModel)?;
        Ok(model.clone())
    }

    fn prepare(&self, pass: &Pass, model: &Model) -> Result<Box<dyn Confined>, Cause> {
        Family::parse(model.name(), Client::Claude)?;
        if !EFFORTS.contains(&model.effort().as_str()) {
            return Err(UnsupportedEffort(model.effort().clone()).into());
        }
        Ok(Box::new(Headless {
            pass: pass.clone(),
            model: model.clone(),
        }))
    }

    fn stand_ins(&self, model: &Model) -> Vec<Model> {
        let Ok(family) = Family::parse(model.name(), Client::Claude) else {
            return Vec::new();
        };
        family
            .stand_ins()
            .iter()
            .map(|family| {
                Model::new(family.to_string(), model.effort().clone())
                    .expect("Claude's families have nonblank names")
            })
            .collect()
    }
}

/// Both passes have the same model, effort, isolation settings and tool allow-list.
struct Headless {
    pass: Pass,
    model: Model,
}

impl Headless {
    /// Run `prompt`, the arguments after `-p`, reading `input` from standard input, and return
    /// the JSON it printed once it reports success.
    fn ask(&self, prompt: &[&str], input: Option<&str>) -> Result<String, PassError> {
        let mut command = self.pass.command(PROGRAM);
        command
            .arg("-p")
            .args(prompt)
            .args(["--model", self.model.name()])
            .args(["--effort", self.model.effort().as_str()])
            .args(["--tools", TOOLS])
            .args(ISOLATION);
        for variable in OVERRIDES {
            command.env_remove(variable);
        }
        let output = self.pass.run(command, input).map_err(Outcome::explain)?;
        let result: Outcome = super::JsonObject::parse(&output).map_err(unreadable("result"))?;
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

impl Confined for Headless {
    fn review(&self, candidate: &Candidate) -> Result<String, PassError> {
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
            self.model.effort().as_str(),
            candidate.reviewed_range()
        );
        let output = self.ask(&[&prompt], None)?;
        let result: Outcome = super::JsonObject::parse(&output).map_err(unreadable("review"))?;
        // A Claude that stopped running `/code-review` as its command would answer as an
        // ordinary prompt, which is no built-in review.
        if result.local_command.as_deref() != Some(CODE_REVIEW) {
            return Err(unreadable("review")(
                "Claude didn't run its built-in /code-review",
            ));
        }
        Ok(result.result.unwrap_or_default())
    }

    fn judge(&self, brief: &str, schema: &str) -> Result<String, PassError> {
        let output = self.ask(&["--json-schema", schema], Some(brief))?;
        let structured: Structured<'_> =
            serde_json::from_str(&output).map_err(unreadable("findings"))?;
        // Keep the original JSON, including any duplicate fields TJ must reject.
        Ok(structured.structured_output.get().to_owned())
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
        let (said, limited) = match super::JsonObject::parse::<Self>(said.as_str()) {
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
struct Structured<'a> {
    #[serde(borrow)]
    structured_output: &'a RawValue,
}
