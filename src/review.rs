//! The clients' headless modes, as a review runs them: one pass at a time, in the review's
//! checkout, apart from the developer's session and TJ state, stopped with everything it
//! started at its deadline or on Ctrl-C.

pub mod adapter;
mod brief;
pub mod selection;

/// Claude Code's two passes, with `claude -p`.
pub mod claude;
pub mod codex;

/// The file that keeps a finished review until GitHub has it.
pub mod unposted;

use std::{
    collections::BTreeMap,
    env, fmt,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use nix::{
    sys::wait::{Id, WaitPidFlag, WaitStatus, waitid},
    unistd::Pid,
};
#[cfg(windows)]
use process_wrap::std::JobObject;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
use process_wrap::std::{ChildWrapper, CommandWrap, KillOnDrop};
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::value::RawValue;
use serde_with::{DeserializeAs, MapPreventDuplicates, serde_as};
use thiserror::Error;

#[cfg(unix)]
use crate::terminal::tmux::ServerFolder;
use crate::{
    command::Reading,
    development::CommandExt as _,
    domain::part::{self, NameError, Parts},
    domain::review::{
        Blank, Change, Dismissal, Finding, Findings, Kind, Location, Scope, Severity,
        ports::{Cause, PassError, Said},
        record::{Action, FindingId, FindingIdError, Recommendation, Record, Verdict},
    },
    domain::session::Caller,
    domain::standards::Skills,
    terminal,
    worktree::CommandExt as _,
};

/// Where a checkout holds the change's diff, relative to its root, for a pass that has no
/// shell. It is inside `.git`, so it is never part of the checkout's status.
pub const DIFF: &str = ".git/tj-review.diff";
/// Where a checkout holds the diff of the change since an earlier review, relative to its root,
/// for a later review, which reads that change in full and the whole [`DIFF`] for context.
pub const SINCE_DIFF: &str = ".git/tj-review-since.diff";
/// How a pass reads [`DIFF`], which can be longer than one read returns.
const WHOLE_DIFF: &str = "Read all of it: when one read can't return the whole file, read it \
                          in parts with offset and limit until you reach its end.";

/// A client's process and turn identifiers, in addition to the session markers TJ reads.
const SESSION_VARIABLES: [&str; 4] = [
    "CLAUDE_PID",
    "CODEX_SESSION_ID",
    "CODEX_TOOL_CALL_ID",
    "TJ_HOST",
];
/// GitHub tokens and the Azure DevOps token TJ files with, which a reviewer the pull request
/// steers could print into a finding.
const TOKEN_VARIABLES: [&str; 5] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "AZURE_DEVOPS_EXT_PAT",
];
/// How often a running pass is checked for its deadline and for Ctrl-C.
const POLL: Duration = Duration::from_millis(100);
/// How long a finished or stopped pass gets to release its output.
const RELEASE: Duration = Duration::from_secs(10);

/// The shape of what the second pass returns, as a JSON schema, with no convention named, no
/// earlier finding to give a verdict on and none to reopen. Every property is required.
const SHAPE: &str = r#"{"type":"object","additionalProperties":false,"required":["verdicts","findings","dismissed","gaps","unread"],"properties":{"verdicts":{"type":"object","additionalProperties":false,"required":[],"properties":{}},"findings":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["file","line","kind","severity","convention","summary","consequence","native","scope","exposes","reopens","recommendation"],"properties":{"file":{"type":"string","minLength":1},"line":{"type":["integer","null"],"minimum":0,"maximum":4294967295},"kind":{"type":"string","enum":["defect","standards","preference"]},"severity":{"type":"string","enum":["CRITICAL","HIGH","MEDIUM","LOW"]},"convention":{"type":["string","null"],"enum":[null]},"summary":{"type":"string","minLength":1},"consequence":{"type":"string"},"native":{"type":["integer","null"],"minimum":0,"maximum":4294967295},"scope":{"type":"string","enum":["change","outside"]},"exposes":{"type":"boolean"},"reopens":{"type":["string","null"],"enum":[null]},"recommendation":{"type":"object","additionalProperties":false,"required":["action","reason"],"properties":{"action":{"type":"string","enum":["fix","waive","file"]},"reason":{"type":"string","minLength":1}}}}}},"dismissed":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["native","reason"],"properties":{"native":{"type":"integer","minimum":0,"maximum":4294967295},"reason":{"type":"string"}}}},"gaps":{"type":"array","items":{"type":"string"}},"unread":{"type":"array","items":{"type":"string","minLength":1}}}}"#;

/// What a finding's `part` holds, as the reviewer reads it.
const PART: &str =
    "The part of the repository the finding affects, one of those its base branch lists";

/// What the second pass must return: TJ's findings, as a JSON schema the client enforces. A
/// finding names a convention the review applies, by its tag's name, or none, so a later
/// review names it the same way, and the part it affects, from those the base branch lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Schema {
    text: String,
    conventions: Vec<String>,
    parts: Parts,
}

/// A finding names what the review's schema refuses.
#[derive(Debug, Error)]
pub(crate) enum Unlisted {
    /// A convention the review doesn't apply.
    #[error("a finding names {0:?}, a convention the review doesn't apply")]
    Convention(String),
    /// A part the base branch doesn't list.
    #[error("a finding names the part {0}, which the base branch doesn't list")]
    Part(part::Name),
    /// No part, where the base branch lists some.
    #[error("a finding names no part, though the base branch lists some")]
    NoPart,
}

impl Schema {
    /// The schema for a review that applies `conventions`, with a verdict required on each
    /// finding `record` holds open, any of its settled findings named as come back, and each
    /// finding naming one of `parts`, the base branch's, or none where it lists none.
    pub(crate) fn new(conventions: &Skills, record: &Record, parts: &Parts) -> Self {
        let mut schema: serde_json::Value =
            serde_json::from_str(SHAPE).expect("the shape is valid JSON");
        let conventions: Vec<String> = conventions.names().collect();
        let named: Vec<serde_json::Value> = conventions
            .iter()
            .map(|name| serde_json::Value::from(name.as_str()))
            .chain([serde_json::Value::Null])
            .collect();
        let finding = &mut schema["properties"]["findings"]["items"]["properties"];
        finding["convention"]["enum"] = serde_json::Value::Array(named);
        // Each finding names the part it affects, from those the base branch lists.
        finding["part"] = if parts.is_empty() {
            serde_json::json!({"type": "null", "description": PART})
        } else {
            serde_json::json!({
                "type": "string",
                "enum": parts.names(),
                "description": PART,
            })
        };
        if let Some(required) = schema["properties"]["findings"]["items"]["required"].as_array_mut()
        {
            required.push("part".into());
        }
        let finding = &mut schema["properties"]["findings"]["items"]["properties"];
        let settled: Vec<serde_json::Value> = record
            .tracked()
            .iter()
            .filter(|tracked| !tracked.is_open())
            .map(|tracked| serde_json::Value::from(tracked.id().to_string()))
            .chain([serde_json::Value::Null])
            .collect();
        finding["reopens"]["enum"] = serde_json::Value::Array(settled);
        let open: Vec<String> = record
            .tracked()
            .iter()
            .filter(|tracked| tracked.is_open())
            .map(|tracked| tracked.id().to_string())
            .collect();
        // A verdict that says not fixed recommends what to do, as a new finding does.
        let mut recommendation = finding["recommendation"].clone();
        recommendation["type"] = serde_json::json!(["object", "null"]);
        let verdict = serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["fixed", "evidence", "recommendation"],
            "properties": {
                "fixed": {"type": "boolean"},
                "evidence": {"type": "string", "minLength": 1},
                "recommendation": recommendation
            }
        });
        // Defined once and referred to by each open ID, so a record with many open findings
        // keeps the schema short enough for one command-line argument on Windows.
        schema["$defs"] = serde_json::json!({ "verdict": verdict });
        let verdicts = &mut schema["properties"]["verdicts"];
        verdicts["required"] = serde_json::Value::from(open.clone());
        verdicts["properties"] = open
            .into_iter()
            .map(|id| (id, serde_json::json!({ "$ref": "#/$defs/verdict" })))
            .collect::<serde_json::Map<_, _>>()
            .into();
        Self {
            text: schema.to_string(),
            conventions,
            parts: parts.clone(),
        }
    }

    /// Refuse `findings` when one names a convention or part this schema doesn't list, or no
    /// part where it lists some: a client that let it through didn't keep to the schema.
    pub(crate) fn check(&self, findings: &Findings) -> Result<(), Unlisted> {
        for finding in findings.blocking().chain(findings.others()) {
            if let Some(name) = finding.convention()
                && !self.conventions.iter().any(|known| known == name)
            {
                return Err(Unlisted::Convention(name.to_owned()));
            }
            match finding.part() {
                Some(part) if !self.parts.lists(part) => {
                    return Err(Unlisted::Part(part.clone()));
                }
                None if !self.parts.is_empty() => return Err(Unlisted::NoPart),
                _ => {}
            }
        }
        Ok(())
    }
}

impl fmt::Display for Schema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Where and how each pass of one review runs.
#[derive(Debug, Clone)]
pub struct Pass {
    change: Arc<Change>,
    checkout: PathBuf,
    scratch: PathBuf,
    deadline: Duration,
    interrupted: Arc<AtomicBool>,
    /// The parts the base branch lists, one of which each finding names.
    parts: Parts,
}

impl Pass {
    /// Passes that run in `checkout`, keep their files and TJ state in `scratch`, and are
    /// stopped after `deadline` each, or once `interrupted` is set.
    pub fn new(
        checkout: &Path,
        scratch: &Path,
        deadline: Duration,
        interrupted: Arc<AtomicBool>,
        change: &Change,
    ) -> Self {
        Self {
            change: Arc::new(change.clone()),
            checkout: checkout.to_owned(),
            scratch: scratch.to_owned(),
            deadline,
            interrupted,
            parts: Parts::default(),
        }
    }

    /// These passes, for a repository whose base branch lists `parts`.
    #[must_use]
    pub fn listing(self, parts: Parts) -> Self {
        Self { parts, ..self }
    }

    /// The checked manifest of paths, held files, renderings and unread files for both passes.
    pub fn change(&self) -> &Change {
        &self.change
    }

    /// The parts the base branch lists.
    fn parts(&self) -> &Parts {
        &self.parts
    }

    /// `program` in the checkout, without a session's identity, and with its own TJ state,
    /// so a `tj` the reviewer runs finds an empty state folder, never the developer's.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.checkout);
        // A relative entry would find the program, and anything it starts, among the pull
        // request's files, since the pass runs in its checkout.
        let path = env::var_os("PATH").unwrap_or_default();
        let absolute: Vec<PathBuf> = env::split_paths(&path)
            .filter(|entry| entry.is_absolute())
            .collect();
        if let Ok(path) = env::join_paths(absolute) {
            command.env("PATH", path);
        }
        command.on_own_profiles();
        // The parent needs its identity to select a reviewer. Each child starts without it.
        for variable in Caller::MARKERS
            .into_iter()
            .chain(SESSION_VARIABLES)
            .chain(crate::app::SESSION_VARIABLES)
            .chain(TOKEN_VARIABLES)
            .chain(terminal::ADDRESS)
        {
            command.env_remove(variable);
        }
        command.without_repository();
        let state = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_STATE_HOME"
        };
        command.env(state, self.scratch.join("state"));
        // Nor does a tmux it runs find the developer's server.
        #[cfg(unix)]
        command.env(ServerFolder::VARIABLE, &self.scratch);
        // Git in the checkout runs neither the pull request's hooks nor a file monitor.
        command
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "core.hooksPath")
            .env("GIT_CONFIG_VALUE_0", self.scratch.join("no-hooks"))
            .env("GIT_CONFIG_KEY_1", "core.fsmonitor")
            .env("GIT_CONFIG_VALUE_1", "false");
        command
    }

    /// Run `command` to its end, writing `input` to its standard input, and return what it
    /// printed on standard output.
    fn run(&self, mut command: Command, input: Option<&str>) -> Result<String, PassError> {
        let program = Path::new(command.get_program())
            .file_name()
            .unwrap_or(command.get_program())
            .to_string_lossy()
            .into_owned();
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut wrapped = CommandWrap::from(command);
        // Its own group or job, so stopping it stops everything it started, and the
        // terminal's Ctrl-C reaches TJ, which then stops it.
        #[cfg(unix)]
        wrapped.wrap(ProcessGroup::leader());
        #[cfg(windows)]
        wrapped.wrap(JobObject);
        wrapped.wrap(KillOnDrop);
        let mut child = wrapped.spawn().map_err(|source| PassError::Start {
            program: program.clone(),
            source: source.into(),
        })?;
        if let Some(input) = input {
            let mut stdin = child.stdin().take().expect("stdin is piped");
            let input = input.to_owned();
            // A client that exits early stops reading; its exit status reports why.
            thread::spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        let stdout = Reading::start(child.stdout().take().expect("stdout is piped"));
        let stderr = Reading::start(child.stderr().take().expect("stderr is piped"));
        let started = Instant::now();
        // Whether the client has exited. On Linux it is left unreaped, so its process
        // group's ID stays reserved until TJ has stopped the group; elsewhere it is reaped.
        let exited = |child: &mut dyn ChildWrapper| -> std::io::Result<bool> {
            #[cfg(target_os = "linux")]
            {
                let pid =
                    Pid::from_raw(i32::try_from(child.id()).expect("a process ID fits an i32"));
                let flags = WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT;
                match waitid(Id::Pid(pid), flags) {
                    Ok(WaitStatus::StillAlive) => Ok(false),
                    Ok(_) => Ok(true),
                    Err(errno) => Err(errno.into()),
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                child.try_wait().map(|status| status.is_some())
            }
        };
        let status = loop {
            let stopped = if self.interrupted.load(Ordering::SeqCst) {
                Some(PassError::Interrupted)
            } else if started.elapsed() >= self.deadline {
                Some(PassError::Timeout {
                    program: program.clone(),
                    limit: self.deadline,
                })
            } else {
                None
            };
            if let Some(error) = stopped {
                // Killing and reaping the group can fail only if it already ended.
                let _ = child.kill();
                return Err(error);
            }
            match exited(child.as_mut()) {
                Ok(true) => {
                    // Before the client is reaped, so its group's ID can't yet belong to
                    // another: a process it left behind could hold its output open.
                    let _ = child.start_kill();
                    match child.wait() {
                        Ok(status) => break status,
                        Err(source) => {
                            return Err(PassError::Lost {
                                program,
                                source: source.into(),
                            });
                        }
                    }
                }
                Ok(false) => thread::sleep(POLL),
                Err(source) => {
                    let _ = child.kill();
                    return Err(PassError::Lost {
                        program,
                        source: source.into(),
                    });
                }
            }
        };
        // On Windows the console's Ctrl-C reaches the client too, which may exit on it.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(PassError::Interrupted);
        }
        let release = Instant::now() + RELEASE;
        let stdout = stdout.finish_by(release);
        if status.success() {
            // Output that stayed open past the release is lost, not empty.
            let bytes = stdout.ok_or_else(|| PassError::Lost {
                program,
                source: "its output stayed open after it exited".into(),
            })?;
            return String::from_utf8(bytes).map_err(unreadable("result"));
        }
        let stdout = String::from_utf8_lossy(&stdout.unwrap_or_default()).into_owned();
        let stderr =
            String::from_utf8_lossy(&stderr.finish_by(release).unwrap_or_default()).into_owned();
        let last = |text: &str| -> Option<String> {
            text.lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .map(|line| line.trim().to_owned())
        };
        // A client's own result, a JSON object on standard output as Claude prints its error,
        // says more than a warning on standard error.
        let result = last(&stdout).filter(|line| {
            serde_json::from_str::<serde_json::Value>(line).is_ok_and(|value| value.is_object())
        });
        let said = result
            .or_else(|| last(&stderr))
            .or_else(|| last(&stdout))
            .unwrap_or_else(|| "no message".to_owned());
        Err(PassError::Failed {
            program,
            status: status.to_string(),
            said: Said::new(said),
            limited: false,
        })
    }
}

/// Serde also accepts a positional array for a struct. Review evidence must name
/// its fields. Decode the original JSON so duplicate fields remain visible.
struct JsonObject;

impl JsonObject {
    fn parse<'a, T: Deserialize<'a>>(text: &'a str) -> serde_json::Result<T> {
        if !text.trim_start().starts_with('{') {
            return Err(serde_json::Error::custom("expected a review object"));
        }
        serde_json::from_str(text)
    }
}

impl<'de, T: Deserialize<'de>> DeserializeAs<'de, T> for JsonObject {
    fn deserialize_as<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        let raw = <&RawValue>::deserialize(deserializer)?;
        Self::parse(raw.get()).map_err(D::Error::custom)
    }
}

/// The second pass's findings, as the client returns them in its [`Schema`].
#[serde_as]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Returned {
    #[serde_as(as = "MapPreventDuplicates<_, JsonObject>")]
    verdicts: BTreeMap<String, Judged>,
    #[serde_as(as = "Vec<JsonObject>")]
    findings: Vec<Reported>,
    #[serde_as(as = "Vec<JsonObject>")]
    dismissed: Vec<Dropped>,
    gaps: Vec<String>,
    unread: Vec<String>,
}

/// A verdict on an earlier finding, as the client reports it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Judged {
    fixed: bool,
    evidence: String,
    #[serde(deserialize_with = "serde_with::As::<Option<JsonObject>>::deserialize")]
    recommendation: Option<Recommended>,
}

/// A recommendation, as [`Schema`] names it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recommended {
    action: Advised,
    reason: String,
}

/// A recommended action, as [`Schema`] names it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Advised {
    Fix,
    Waive,
    File,
}

impl From<Recommended> for Recommendation {
    fn from(recommended: Recommended) -> Self {
        let action = match recommended.action {
            Advised::Fix => Action::Fix,
            Advised::Waive => Action::Waive,
            Advised::File => Action::File,
        };
        Recommendation::new(action, recommended.reason)
    }
}

/// The second pass returned findings TJ can't take, though they keep to the schema's shape.
#[derive(Debug, Error)]
pub(crate) enum FindingsError {
    /// A finding names no file, or says nothing.
    #[error(transparent)]
    Blank(Blank),
    /// A verdict or a reopened finding names no finding ID.
    #[error(transparent)]
    Id(FindingIdError),
    /// A finding names a part no repository could list.
    #[error("a finding names a part no repository could list")]
    Part(#[source] NameError),
}

/// One finding as the client reports it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reported {
    file: String,
    #[serde(deserialize_with = "present")]
    line: Option<u32>,
    kind: Rated,
    severity: Graded,
    #[serde(deserialize_with = "present")]
    convention: Option<String>,
    summary: String,
    consequence: String,
    #[serde(deserialize_with = "present")]
    native: Option<u32>,
    scope: Reached,
    exposes: bool,
    #[serde(deserialize_with = "present")]
    reopens: Option<String>,
    #[serde(deserialize_with = "JsonObject::deserialize_as")]
    recommendation: Recommended,
    #[serde(deserialize_with = "present")]
    part: Option<String>,
}

/// Whether the change brought a finding, as [`Schema`] names it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reached {
    Change,
    Outside,
}

impl From<Reached> for Scope {
    fn from(reached: Reached) -> Self {
        match reached {
            Reached::Change => Self::Change,
            Reached::Outside => Self::Outside,
        }
    }
}

/// A finding's kind, as [`Schema`] names it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Rated {
    Defect,
    Standards,
    Preference,
}

impl From<Rated> for Kind {
    fn from(rated: Rated) -> Self {
        match rated {
            Rated::Defect => Self::Defect,
            Rated::Standards => Self::Standards,
            Rated::Preference => Self::Preference,
        }
    }
}

/// A finding's severity, as [`Schema`] names it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Graded {
    Critical,
    High,
    Medium,
    Low,
}

impl From<Graded> for Severity {
    fn from(graded: Graded) -> Self {
        match graded {
            Graded::Critical => Self::Critical,
            Graded::High => Self::High,
            Graded::Medium => Self::Medium,
            Graded::Low => Self::Low,
        }
    }
}

/// One first-pass finding the client dropped.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dropped {
    native: u32,
    reason: String,
}

/// A field the schema requires, which may be `null`. serde would read a missing `Option` as
/// `None`; deserializing it explicitly makes a missing one an error.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

impl TryFrom<Reported> for Finding {
    type Error = FindingsError;

    fn try_from(reported: Reported) -> Result<Self, FindingsError> {
        let reopens = reported
            .reopens
            .as_deref()
            .map(FindingId::parse)
            .transpose()
            .map_err(FindingsError::Id)?;
        let part = reported
            .part
            .as_deref()
            .map(part::Name::parse)
            .transpose()
            .map_err(FindingsError::Part)?;
        let location = Location::new(reported.file, reported.line).map_err(FindingsError::Blank)?;
        Finding::new(
            location,
            reported.kind.into(),
            reported.severity.into(),
            reported.convention,
            reported.summary,
            reported.consequence,
            reported.native,
        )
        .map(|finding| {
            finding
                .reaching(reported.scope.into(), reported.exposes)
                .following(reopens, reported.recommendation.into())
                .affecting(part)
        })
        .map_err(FindingsError::Blank)
    }
}

impl TryFrom<Returned> for Findings {
    type Error = FindingsError;

    fn try_from(returned: Returned) -> Result<Self, FindingsError> {
        let verdicts = returned
            .verdicts
            .into_iter()
            .map(|(id, judged)| {
                FindingId::parse(&id).map(|id| {
                    let recommendation = judged.recommendation.map(Recommendation::from);
                    (
                        id,
                        Verdict::new(judged.fixed, judged.evidence, recommendation),
                    )
                })
            })
            .collect::<Result<_, _>>()
            .map_err(FindingsError::Id)?;
        let findings = returned
            .findings
            .into_iter()
            .map(Finding::try_from)
            .collect::<Result<_, _>>()?;
        let dismissed = returned
            .dismissed
            .into_iter()
            .map(|dropped| Dismissal::new(dropped.native, dropped.reason))
            .collect();
        Ok(Findings::new(findings, dismissed, returned.gaps)
            .with_unread(returned.unread)
            .with_verdicts(verdicts))
    }
}

/// A pass's output that isn't `what` the pass asked for.
fn unreadable<E: Into<Cause>>(what: &'static str) -> impl FnOnce(E) -> PassError {
    move |source| PassError::Unreadable {
        what,
        source: source.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde::Deserialize;

    use std::num::NonZeroU32;

    use super::*;
    use crate::domain::{
        forge::Oid,
        plugin::Name,
        review::{Candidate, Kind, Location, Severity, Status, record::Cap},
        standards::Skill,
    };

    fn parse(json: &str) -> serde_json::Result<Returned> {
        JsonObject::parse(json)
    }

    /// A first review's record.
    fn record() -> Record {
        let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
        Record::new(
            NonZeroU32::new(7).unwrap(),
            Cap::default(),
            &Candidate::new("main".to_owned(), oid('a'), oid('b')),
        )
    }

    /// The schema of a first review that applies no convention.
    fn schema() -> Schema {
        Schema::new(&Skills::new([]), &record(), &Parts::default())
    }

    impl Schema {
        /// The schema as JSON, to inspect.
        fn value(&self) -> serde_json::Value {
            serde_json::from_str(&self.text).unwrap()
        }
    }

    /// The parts of [`Schema`] the wire types must agree with.
    #[derive(Deserialize)]
    struct Required {
        required: Vec<String>,
        properties: Properties,
    }

    #[derive(Deserialize)]
    struct Properties {
        findings: Items,
        dismissed: Items,
    }

    #[derive(Deserialize)]
    struct Items {
        items: Object,
    }

    #[derive(Deserialize)]
    struct Object {
        required: Vec<String>,
    }

    /// A document with every field the schema requires, `finding` overriding the first
    /// finding's.
    fn document(finding: &str) -> String {
        format!(
            r#"{{"verdicts":{{}},"findings":[{{"file":"a.rs","line":3,"kind":"defect","severity":"HIGH","convention":null,"summary":"s","consequence":"c","native":0,"scope":"change","exposes":false,"reopens":null,"recommendation":{{"action":"file","reason":"r"}},"part":null{finding}}}],"dismissed":[{{"native":1,"reason":"r"}}],"gaps":["g"],"unread":[]}}"#
        )
    }

    #[test]
    fn conflicting_verdicts_cannot_clear_a_blocker() {
        let conflicting = document("").replace(
            r#""verdicts":{}"#,
            r#""verdicts":{"R1-1":{"fixed":false,"evidence":"Still here","recommendation":{"action":"fix","reason":"Fix it"}},"R1-1":{"fixed":true,"evidence":"Gone","recommendation":null}}"#,
        );
        assert!(parse(&conflicting).is_err());
    }

    #[test]
    fn review_objects_cannot_be_positional_arrays() {
        let valid = document("");
        for malformed in [
            "[{},[],[],[],[]]".to_owned(),
            valid.replace(r#"{"native":1,"reason":"r"}"#, r#"[1,"r"]"#),
            valid.replace(r#"{"action":"file","reason":"r"}"#, r#"["file","r"]"#),
            valid.replace(
                r#""verdicts":{}"#,
                r#""verdicts":{"R1-1":[true,"Gone",null]}"#,
            ),
        ] {
            assert!(parse(&malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn the_schema_requires_exactly_the_fields_the_wire_types_read() {
        let schema: Required = serde_json::from_str(&schema().to_string()).unwrap();
        let set = |names: &[String]| names.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(
            set(&schema.required),
            set(&["verdicts", "findings", "dismissed", "gaps", "unread"].map(str::to_owned))
        );
        let finding = set(&schema.properties.findings.items.required);
        let returned = parse(&document("")).unwrap();
        let findings = Findings::try_from(returned).unwrap();
        assert_eq!(findings.status(), Status::Failure);
        for field in &finding {
            // Each required field, removed, makes the document unreadable.
            let without = document("").replace(&format!(r#""{field}":"#), r#""removed":"#);
            assert!(parse(&without).is_err(), "{field}");
        }
        assert_eq!(finding.len(), 13);
        assert_eq!(
            set(&schema.properties.dismissed.items.required),
            set(&["native", "reason"].map(str::to_owned))
        );
    }

    #[test]
    fn the_schema_refuses_what_tj_cannot_read() {
        let schema = schema().value();
        let finding = &schema["properties"]["findings"]["items"]["properties"];
        let dropped = &schema["properties"]["dismissed"]["items"]["properties"];
        for text in [&finding["file"], &finding["summary"]] {
            assert_eq!(text["minLength"], 1);
        }
        for number in [&finding["line"], &finding["native"], &dropped["native"]] {
            assert_eq!(number["minimum"], 0);
            assert_eq!(number["maximum"], u64::from(u32::MAX));
        }
    }

    #[test]
    fn every_rating_the_schema_allows_is_one_tj_reads() {
        let schema = schema().value();
        let rating = |field: &str| {
            schema["properties"]["findings"]["items"]["properties"][field]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        for kind in rating("kind") {
            // A standards finding names the convention it breaks.
            let document = document("")
                .replacen(r#""defect""#, &format!("{kind:?}"), 1)
                .replacen(
                    r#""convention":null"#,
                    r#""convention":"example:naming""#,
                    1,
                );
            let findings = Findings::try_from(parse(&document).unwrap()).unwrap();
            let shown = findings.blocking().chain(findings.others()).next().unwrap();
            assert_eq!(shown.kind().to_string(), kind);
        }
        for severity in rating("severity") {
            let document = document("").replacen(r#""HIGH""#, &format!("{severity:?}"), 1);
            let findings = Findings::try_from(parse(&document).unwrap()).unwrap();
            let shown = findings.blocking().chain(findings.others()).next().unwrap();
            assert_eq!(shown.severity().to_string(), severity);
        }
        for scope in rating("scope") {
            let document = document("").replacen(r#""change""#, &format!("{scope:?}"), 1);
            assert!(parse(&document).is_ok(), "{scope}");
        }
    }

    #[test]
    fn unknown_fields_ratings_and_blank_findings_are_refused() {
        assert!(parse(&document(r#","extra":1"#)).is_err());
        for (from, to) in [(r#""defect""#, r#""bug""#), (r#""HIGH""#, r#""high""#)] {
            assert!(parse(&document("").replacen(from, to, 1)).is_err(), "{to}");
        }
        for (from, to) in [
            (r#""file":"a.rs""#, r#""file":" ""#),
            (r#""summary":"s""#, r#""summary":"""#),
        ] {
            let returned = parse(&document("").replacen(from, to, 1)).unwrap();
            assert!(Findings::try_from(returned).is_err(), "{to}");
        }
        for (from, to) in [
            (r#""line":3"#, r#""line":true"#),
            (r#""line":3"#, r#""line":-1"#),
        ] {
            assert!(parse(&document("").replacen(from, to, 1)).is_err(), "{to}");
        }
        let nulls = document("").replacen(r#""line":3"#, r#""line":null"#, 1);
        assert!(parse(&nulls).is_ok());
    }

    #[test]
    fn each_open_finding_refers_to_one_verdict_schema() {
        let mut record = record();
        let open: Vec<Finding> = (1..=100)
            .map(|line| {
                Finding::new(
                    Location::new("a.rs".to_owned(), Some(line)).unwrap(),
                    Kind::Defect,
                    Severity::High,
                    None,
                    format!("s{line}"),
                    "c".to_owned(),
                    None,
                )
                .unwrap()
            })
            .collect();
        let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
        record
            .merge(
                &Candidate::new("main".to_owned(), oid('a'), oid('b')),
                &mut Findings::new(open, Vec::new(), Vec::new()),
                &[],
            )
            .unwrap();

        let schema = Schema::new(&Skills::new([]), &record, &Parts::default());

        let value = schema.value();
        let verdicts = &value["properties"]["verdicts"];
        assert_eq!(verdicts["required"].as_array().unwrap().len(), 100);
        assert_eq!(
            verdicts["properties"]["R1-100"],
            serde_json::json!({ "$ref": "#/$defs/verdict" })
        );
        assert_eq!(
            value["$defs"]["verdict"]["required"],
            serde_json::json!(["fixed", "evidence", "recommendation"])
        );
        // Well inside Windows' 32,767-character command line, once every quote is escaped.
        assert!(
            schema.to_string().len() < 12_000,
            "{}",
            schema.to_string().len()
        );
    }

    #[test]
    fn a_finding_names_a_convention_the_review_applies_or_none() {
        let conventions = Skills::new([Skill::new(
            Name::parse("example").unwrap(),
            "naming".to_owned(),
            "N".to_owned(),
        )
        .unwrap()]);
        let applies = Schema::new(&conventions, &record(), &Parts::default());
        assert_eq!(
            applies.value()["properties"]["findings"]["items"]["properties"]["convention"]["enum"],
            serde_json::json!(["example:naming", null])
        );
        let named = |convention: &str| {
            Findings::try_from(
                parse(&document("").replacen(
                    r#""convention":null"#,
                    &format!(r#""convention":"{convention}""#),
                    1,
                ))
                .unwrap(),
            )
            .unwrap()
        };
        assert!(applies.check(&named("example:naming")).is_ok());
        assert!(applies.check(&named("example:errors")).is_err());
        let applies_none = schema().value();
        assert_eq!(
            applies_none["properties"]["findings"]["items"]["properties"]["convention"]["enum"],
            serde_json::json!([null])
        );
    }

    #[test]
    fn a_finding_names_a_part_the_base_branch_lists_or_none_where_it_lists_none() {
        let parts = crate::domain::item::tests::parts();
        let lists = Schema::new(&Skills::new([]), &record(), &parts);
        assert_eq!(
            lists.value()["properties"]["findings"]["items"]["properties"]["part"]["enum"],
            serde_json::json!(["ci", "items", "review"])
        );
        let naming = |part: &str| {
            Findings::try_from(
                parse(&document("").replacen(r#""part":null"#, &format!(r#""part":{part}"#), 1))
                    .unwrap(),
            )
        };
        assert!(lists.check(&naming(r#""review""#).unwrap()).is_ok());
        assert!(matches!(
            lists.check(&naming(r#""docs""#).unwrap()),
            Err(Unlisted::Part(_))
        ));
        assert!(matches!(
            lists.check(&naming("null").unwrap()),
            Err(Unlisted::NoPart)
        ));
        assert!(matches!(
            naming(r#""Not A Part""#),
            Err(FindingsError::Part(_))
        ));
        assert!(schema().check(&naming("null").unwrap()).is_ok());
        assert!(matches!(
            schema().check(&naming(r#""review""#).unwrap()),
            Err(Unlisted::Part(_))
        ));
    }
}
