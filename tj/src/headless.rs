//! The clients' headless modes, as a review runs them: one pass at a time, in the review's
//! checkout, apart from the developer's session and TJ state, stopped with everything it
//! started at its deadline or on Ctrl-C.

/// Claude Code's two passes, with `claude -p`.
pub mod claude;
/// Codex's two passes, with `codex exec`.
pub mod codex;

use std::{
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

#[cfg(windows)]
use process_wrap::std::JobObject;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
use process_wrap::std::{CommandWrap, KillOnDrop};
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::{
    child::Reading,
    domain::review::{
        Blank, Dismissal, Finding, Findings, Kind, Location, Severity,
        ports::{Cause, PassError},
    },
};

/// The variables by which TJ and the clients recognise a session. A reviewer started with
/// them would act as the developer's session.
const SESSION_VARIABLES: [&str; 4] = [
    "CLAUDE_CODE_SESSION_ID",
    "CODEX_THREAD_ID",
    "CLAUDECODE",
    "TJ_HOST",
];
/// GitHub tokens, which a reviewer the pull request steers could print into a finding.
const TOKEN_VARIABLES: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];
/// How often a running pass is checked for its deadline and for Ctrl-C.
const POLL: Duration = Duration::from_millis(100);
/// How long a finished or stopped pass gets to release its output.
const RELEASE: Duration = Duration::from_secs(10);

/// What the second pass must return: TJ's findings, as a JSON schema both clients enforce.
/// Codex's structured output needs every property listed as required.
pub(crate) const SCHEMA: &str = r#"{"type":"object","additionalProperties":false,"required":["findings","dismissed","gaps"],"properties":{"findings":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["file","line","kind","severity","convention","summary","consequence","native"],"properties":{"file":{"type":"string"},"line":{"type":["integer","null"]},"kind":{"type":"string","enum":["defect","standards","preference"]},"severity":{"type":"string","enum":["CRITICAL","HIGH","MEDIUM","LOW"]},"convention":{"type":["string","null"]},"summary":{"type":"string"},"consequence":{"type":"string"},"native":{"type":["integer","null"]}}}},"dismissed":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["native","reason"],"properties":{"native":{"type":"integer"},"reason":{"type":"string"}}}},"gaps":{"type":"array","items":{"type":"string"}}}}"#;

/// Where and how each pass of one review runs.
#[derive(Debug, Clone)]
pub struct Pass {
    checkout: PathBuf,
    scratch: PathBuf,
    deadline: Duration,
    interrupted: Arc<AtomicBool>,
}

impl Pass {
    /// Passes that run in `checkout`, keep their files and TJ state in `scratch`, and are
    /// stopped after `deadline` each, or once `interrupted` is set.
    pub fn new(
        checkout: &Path,
        scratch: &Path,
        deadline: Duration,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            checkout: checkout.to_owned(),
            scratch: scratch.to_owned(),
            deadline,
            interrupted,
        }
    }

    /// `program` in the checkout, without a session's identity, and with its own TJ state,
    /// so a `tj` the reviewer runs finds an empty state folder, never the developer's.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.checkout);
        for variable in SESSION_VARIABLES.into_iter().chain(TOKEN_VARIABLES) {
            command.env_remove(variable);
        }
        let state = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_STATE_HOME"
        };
        command.env(state, self.scratch.join("state"));
        // Git in the checkout runs neither the pull request's hooks nor a file monitor.
        command
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "core.hooksPath")
            .env("GIT_CONFIG_VALUE_0", self.scratch.join("no-hooks"))
            .env("GIT_CONFIG_KEY_1", "core.fsmonitor")
            .env("GIT_CONFIG_VALUE_1", "false");
        command
    }

    fn file(&self, name: &str) -> PathBuf {
        self.scratch.join(name)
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
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(POLL),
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
        // A process the client left behind could hold its output open.
        let _ = child.kill();
        let release = Instant::now() + RELEASE;
        let stdout =
            String::from_utf8_lossy(&stdout.finish_by(release).unwrap_or_default()).into_owned();
        if status.success() {
            return Ok(stdout);
        }
        let stderr =
            String::from_utf8_lossy(&stderr.finish_by(release).unwrap_or_default()).into_owned();
        // Claude prints its error on standard output, leaving standard error empty.
        let said = [&stderr, &stdout]
            .into_iter()
            .find_map(|text| text.lines().rev().find(|line| !line.trim().is_empty()))
            .unwrap_or("no message")
            .trim()
            .to_owned();
        Err(PassError::Failed {
            program,
            status: status.to_string(),
            said,
        })
    }
}

/// The second pass's output isn't findings TJ can report.
#[derive(Debug, Error)]
pub(crate) enum FindingsError {
    /// It isn't JSON in [`SCHEMA`].
    #[error("the findings are not in TJ's schema")]
    Schema(#[source] serde_json::Error),
    /// A finding names no file, or says nothing.
    #[error("the findings are not complete")]
    Blank(#[source] Blank),
}

/// The second pass's findings, as the client returns them in [`SCHEMA`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Returned {
    findings: Vec<Reported>,
    dismissed: Vec<Dropped>,
    gaps: Vec<String>,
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
}

/// A finding's kind, as [`SCHEMA`] names it.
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

/// A finding's severity, as [`SCHEMA`] names it.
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

/// One built-in finding the client dropped.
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

impl Returned {
    /// Read the second pass's JSON.
    pub(crate) fn parse(json: &str) -> Result<Self, FindingsError> {
        serde_json::from_str(json).map_err(FindingsError::Schema)
    }

    /// The findings in the second pass's JSON.
    fn findings(json: &str) -> Result<Findings, PassError> {
        Self::parse(json)
            .and_then(Findings::try_from)
            .map_err(unreadable("findings"))
    }
}

impl TryFrom<Reported> for Finding {
    type Error = FindingsError;

    fn try_from(reported: Reported) -> Result<Self, FindingsError> {
        Finding::new(
            Location::new(reported.file, reported.line).map_err(FindingsError::Blank)?,
            reported.kind.into(),
            reported.severity.into(),
            reported.convention,
            reported.summary,
            reported.consequence,
            reported.native,
        )
        .map_err(FindingsError::Blank)
    }
}

impl TryFrom<Returned> for Findings {
    type Error = FindingsError;

    fn try_from(returned: Returned) -> Result<Self, FindingsError> {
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
        Ok(Findings::new(findings, dismissed, returned.gaps))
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

    use super::*;
    use crate::domain::review::Status;

    /// The parts of [`SCHEMA`] the wire types must agree with.
    #[derive(Deserialize)]
    struct Schema {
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
            r#"{{"findings":[{{"file":"a.rs","line":3,"kind":"defect","severity":"HIGH","convention":null,"summary":"s","consequence":"c","native":0{finding}}}],"dismissed":[{{"native":1,"reason":"r"}}],"gaps":["g"]}}"#
        )
    }

    #[test]
    fn the_schema_requires_exactly_the_fields_the_wire_types_read() {
        let schema: Schema = serde_json::from_str(SCHEMA).unwrap();
        let set = |names: &[String]| names.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(
            set(&schema.required),
            set(&["findings", "dismissed", "gaps"].map(str::to_owned))
        );
        let finding = set(&schema.properties.findings.items.required);
        let returned = Returned::parse(&document("")).unwrap();
        let findings = Findings::try_from(returned).unwrap();
        assert_eq!(findings.status(), Status::Failure);
        for field in &finding {
            // Each required field, removed, makes the document unreadable.
            let without = document("").replace(&format!(r#""{field}":"#), r#""removed":"#);
            assert!(Returned::parse(&without).is_err(), "{field}");
        }
        assert_eq!(finding.len(), 8);
        assert_eq!(
            set(&schema.properties.dismissed.items.required),
            set(&["native", "reason"].map(str::to_owned))
        );
    }

    #[test]
    fn every_rating_the_schema_allows_is_one_tj_reads() {
        let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
        let rating = |field: &str| {
            schema["properties"]["findings"]["items"]["properties"][field]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        for kind in rating("kind") {
            let document = document("").replacen(r#""defect""#, &format!("{kind:?}"), 1);
            let findings = Findings::try_from(Returned::parse(&document).unwrap()).unwrap();
            let shown = findings.blocking().chain(findings.others()).next().unwrap();
            assert_eq!(shown.kind().to_string(), kind);
        }
        for severity in rating("severity") {
            let document = document("").replacen(r#""HIGH""#, &format!("{severity:?}"), 1);
            let findings = Findings::try_from(Returned::parse(&document).unwrap()).unwrap();
            let shown = findings.blocking().next().unwrap();
            assert_eq!(shown.severity().to_string(), severity);
        }
    }

    #[test]
    fn unknown_fields_ratings_and_blank_findings_are_refused() {
        assert!(Returned::parse(&document(r#","extra":1"#)).is_err());
        for (from, to) in [(r#""defect""#, r#""bug""#), (r#""HIGH""#, r#""high""#)] {
            assert!(
                Returned::parse(&document("").replacen(from, to, 1)).is_err(),
                "{to}"
            );
        }
        for (from, to) in [
            (r#""file":"a.rs""#, r#""file":" ""#),
            (r#""summary":"s""#, r#""summary":"""#),
        ] {
            let returned = Returned::parse(&document("").replacen(from, to, 1)).unwrap();
            assert!(Findings::try_from(returned).is_err(), "{to}");
        }
        for (from, to) in [
            (r#""line":3"#, r#""line":true"#),
            (r#""line":3"#, r#""line":-1"#),
        ] {
            assert!(
                Returned::parse(&document("").replacen(from, to, 1)).is_err(),
                "{to}"
            );
        }
        let nulls = document("").replacen(r#""line":3"#, r#""line":null"#, 1);
        assert!(Returned::parse(&nulls).is_ok());
    }
}
