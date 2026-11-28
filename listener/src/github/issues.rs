//! GitHub Issues as an item tracker, through the authenticated GitHub CLI.

use std::{
    io::{self, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::json;
use thiserror::Error;

use crate::domain::{
    item::{
        Created, Destination, Draft,
        ports::{CheckError, FindError, LinkError, SendError, Tracker},
    },
    tracker::{Provider, Reference, Selection},
};

const TRACKER: &str = "GitHub";
const TITLE_LIMIT: usize = 256;
/// Longest a single GitHub request may run before its outcome is treated as unknown.
const TIMEOUT: Duration = Duration::from_mins(1);

/// The repository is not `owner/name`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a GitHub repository `owner/name`")]
pub struct RepositoryError(pub String);

/// Creates GitHub issues in one repository, as the GitHub CLI's authenticated identity.
#[derive(Debug, Clone)]
pub struct Issues {
    owner: String,
    name: String,
    destination: Destination,
}

fn repository_parts(repository: &str) -> Option<(&str, &str)> {
    let (owner, name) = repository.split_once('/')?;
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    };
    (valid(owner) && valid(name)).then_some((owner, name))
}

impl Issues {
    /// Create issues in `owner/name` on github.com.
    pub fn new(repository: &str) -> Result<Self, RepositoryError> {
        let invalid = || RepositoryError(repository.to_owned());
        let (owner, name) = repository_parts(repository).ok_or_else(invalid)?;
        let tracker = Selection::new(Provider::GITHUB, &format!("github.com/{owner}/{name}"))
            .map_err(|_| invalid())?;
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
            destination: Destination::new(tracker, ""),
        })
    }

    fn issues_path(&self) -> String {
        format!("repos/{}/{}/issues", self.owner, self.name)
    }
}

/// What the GitHub CLI returned for one request.
struct Response {
    status: u16,
    body: String,
}

/// The GitHub CLI produced no HTTP response.
enum Failure {
    /// The CLI could not start, so nothing was sent.
    Start(io::Error),
    /// The CLI ran but reported no response; the request may have been sent.
    NoResponse(String),
    /// The CLI is not signed in (exit status 4), so it sent nothing.
    SignedOut(String),
    /// The CLI did not finish in time and was stopped.
    Timeout,
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Self::Start(error) => format!("could not run the GitHub CLI: {error}"),
            Self::NoResponse(stderr) | Self::SignedOut(stderr) => stderr.clone(),
            Self::Timeout => format!("no reply within {} seconds", TIMEOUT.as_secs()),
        }
    }
}

fn collect(mut stream: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read error leaves what arrived; the exit status decides the outcome.
        let _ = stream.read_to_end(&mut bytes);
        bytes
    })
}

fn wait(child: &mut Child) -> Result<Option<ExitStatus>, io::Error> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Run `gh api -i` and split the HTTP status and body it printed.
fn api(args: &[&str], input: Option<&str>) -> Result<Response, Failure> {
    let mut child = Command::new("gh")
        .args(["api", "-i", "--hostname", "github.com"])
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Failure::Start)?;
    let mut unwritten = None;
    if let Some(input) = input {
        let mut stdin = child.stdin.take().expect("stdin is piped");
        // A CLI that stops reading early, such as a signed-out one, fails this write. Its exit
        // status then says whether it could have sent anything; dropping stdin closes it.
        unwritten = stdin.write_all(input.as_bytes()).err();
    }
    let stdout = collect(child.stdout.take().expect("stdout is piped"));
    let stderr = collect(child.stderr.take().expect("stderr is piped"));
    let finished = wait(&mut child).map_err(|e| Failure::NoResponse(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&stderr.join().unwrap_or_default())
        .trim()
        .to_owned();
    let Some(status) = finished else {
        return Err(Failure::Timeout);
    };
    let printed = parse_response(&stdout);
    let responded = printed.is_some();
    if unwritten.is_none()
        && let Some(response) = printed
    {
        return Ok(response);
    }
    if let Some(error) = unwritten
        && (status.code() != Some(4) || responded)
    {
        return Err(Failure::NoResponse(format!(
            "could not send the request to the GitHub CLI: {error}"
        )));
    }
    // The CLI exits with 4 when authentication is required, before it sends anything.
    if status.code() == Some(4) {
        return Err(Failure::SignedOut(if stderr.is_empty() {
            "the GitHub CLI is not signed in; run `gh auth login`".to_owned()
        } else {
            stderr
        }));
    }
    Err(Failure::NoResponse(if stderr.is_empty() {
        "the GitHub CLI printed no response".to_owned()
    } else {
        stderr
    }))
}

/// Split `HTTP/2.0 201 Created`, headers, a blank line and the body.
fn parse_response(stdout: &str) -> Option<Response> {
    let (status_line, rest) = stdout.split_once('\n')?;
    let mut words = status_line.split_whitespace();
    if !words.next()?.starts_with("HTTP/") {
        return None;
    }
    let status = words.next()?.parse().ok()?;
    let body = rest
        .split_once("\r\n\r\n")
        .or_else(|| rest.split_once("\n\n"))
        .map_or("", |(_, body)| body);
    Some(Response {
        status,
        body: body.to_owned(),
    })
}

#[derive(Deserialize)]
struct ErrorBody {
    message: Option<String>,
    errors: Option<Vec<serde_json::Value>>,
}

fn explain(response: &Response) -> String {
    let detail = serde_json::from_str::<ErrorBody>(&response.body)
        .ok()
        .map(|body| {
            let mut text = body.message.unwrap_or_default();
            for error in body.errors.unwrap_or_default() {
                let part = error
                    .get("message")
                    .and_then(|m| m.as_str())
                    .map_or_else(|| error.to_string(), str::to_owned);
                text.push_str("; ");
                text.push_str(&part);
            }
            text
        })
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| response.body.trim().chars().take(300).collect());
    format!("HTTP {}: {detail}", response.status)
}

#[derive(Deserialize)]
struct Issue {
    number: u64,
    id: u64,
    html_url: String,
    title: String,
    body: Option<String>,
    created_at: DateTime<Utc>,
    pull_request: Option<serde_json::Value>,
}

impl Issues {
    fn created(&self, issue: &Issue) -> Result<Created, String> {
        let reference = Reference::new(
            Provider::GITHUB,
            self.destination.tracker().scope().as_str(),
            &issue.number.to_string(),
        )
        .map_err(|e| e.to_string())?;
        let returned =
            Reference::parse(&issue.html_url, None).map_err(|error| error.to_string())?;
        if issue.pull_request.is_some() || returned != reference {
            return Err(format!(
                "GitHub returned a different issue than {reference}"
            ));
        }
        Ok(Created::new(reference, Some(issue.html_url.clone())))
    }
}

/// The owner, repository and number of a GitHub issue reference.
fn located(item: &Reference) -> Option<(&str, &str, &str)> {
    let scope = item.scope().as_str().strip_prefix("github.com/")?;
    let (owner, name) = repository_parts(scope)?;
    Some((owner, name, item.native_id().as_str()))
}

fn fetch_issue(item: &Reference) -> Result<Issue, String> {
    let (owner, name, number) =
        located(item).ok_or_else(|| format!("{item} is not a GitHub issue"))?;
    let response = api(&[&format!("repos/{owner}/{name}/issues/{number}")], None)
        .map_err(|failure| failure.message())?;
    if response.status != 200 {
        return Err(explain(&response));
    }
    serde_json::from_str(&response.body).map_err(|e| format!("invalid GitHub issue: {e}"))
}

/// The database ids of every sub-issue of `parent`.
fn sub_issue_ids(parent: &Reference) -> Result<Vec<u64>, String> {
    #[derive(Deserialize)]
    struct Sub {
        id: u64,
    }
    let (owner, name, number) =
        located(parent).ok_or_else(|| format!("{parent} is not a GitHub issue"))?;
    let mut ids = Vec::new();
    for page in 1.. {
        let response = api(
            &[
                "--method",
                "GET",
                &format!("repos/{owner}/{name}/issues/{number}/sub_issues"),
                "-f",
                "per_page=100",
                "-f",
                &format!("page={page}"),
            ],
            None,
        )
        .map_err(|failure| failure.message())?;
        if response.status != 200 {
            return Err(explain(&response));
        }
        let subs: Vec<Sub> = serde_json::from_str(&response.body)
            .map_err(|e| format!("invalid GitHub sub-issues: {e}"))?;
        let full = subs.len() == 100;
        ids.extend(subs.into_iter().map(|sub| sub.id));
        if !full {
            break;
        }
    }
    Ok(ids)
}

impl Tracker for Issues {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, draft: &Draft) -> Result<(), CheckError> {
        if !draft.fields().is_empty() {
            return Err(CheckError::Undeclared {
                tracker: TRACKER,
                names: draft
                    .fields()
                    .keys()
                    .map(|name| name.as_str().to_owned())
                    .collect(),
            });
        }
        if draft.title().as_str().chars().count() > TITLE_LIMIT {
            return Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: TITLE_LIMIT,
            });
        }
        let Some(parent) = draft.parent() else {
            return Ok(());
        };
        let refused = || CheckError::Parent {
            tracker: TRACKER,
            parent: parent.clone(),
        };
        let Some((owner, name, number)) = located(parent)
            .filter(|_| parent.provider().as_str() == Provider::GITHUB)
            .filter(|(owner, _, _)| self.owner.eq_ignore_ascii_case(owner))
        else {
            return Err(refused());
        };
        // A mistyped parent would otherwise surface only after the issue exists.
        let unconfirmed = |message| CheckError::Unconfirmed {
            tracker: TRACKER,
            message,
        };
        let response = api(&[&format!("repos/{owner}/{name}/issues/{number}")], None)
            .map_err(|failure| unconfirmed(failure.message()))?;
        match response.status {
            200 => {
                #[derive(Deserialize)]
                struct Found {
                    html_url: String,
                    pull_request: Option<serde_json::Value>,
                }
                let found: Found = serde_json::from_str(&response.body)
                    .map_err(|error| unconfirmed(format!("invalid GitHub issue: {error}")))?;
                if found.pull_request.is_some() {
                    return Err(refused());
                }
                // The CLI follows the redirect from a transferred issue or renamed repository, so
                // the issue found may not be the one named.
                let here = Reference::parse(&found.html_url, None).is_ok_and(|actual| {
                    actual.provider() == parent.provider()
                        && actual
                            .scope()
                            .as_str()
                            .eq_ignore_ascii_case(parent.scope().as_str())
                        && actual.native_id() == parent.native_id()
                });
                if !here {
                    return Err(unconfirmed(format!(
                        "{parent} has moved to {}; use its current reference",
                        found.html_url
                    )));
                }
                Ok(())
            }
            404 | 410 => Err(refused()),
            _ => Err(unconfirmed(explain(&response))),
        }
    }

    fn create(&self, draft: &Draft) -> Result<Created, SendError> {
        let body = json!({"title": draft.title().as_str(), "body": draft.description()});
        let response = api(
            &["--method", "POST", &self.issues_path(), "--input", "-"],
            Some(&body.to_string()),
        )
        .map_err(|failure| match failure {
            Failure::Start(_) | Failure::SignedOut(_) => SendError::Unsent {
                tracker: TRACKER,
                message: failure.message(),
            },
            Failure::NoResponse(_) | Failure::Timeout => SendError::Unknown {
                tracker: TRACKER,
                message: failure.message(),
            },
        })?;
        match response.status {
            201 => {
                let issue: Issue = serde_json::from_str(&response.body).map_err(|e| {
                    // The issue exists, but its number cannot be read from this reply.
                    SendError::Unknown {
                        tracker: TRACKER,
                        message: format!("unreadable reply: {e}"),
                    }
                })?;
                self.created(&issue).map_err(|message| SendError::Unknown {
                    tracker: TRACKER,
                    message,
                })
            }
            401 | 403 => Err(SendError::Denied {
                tracker: TRACKER,
                message: explain(&response),
            }),
            400..=499 if response.status != 408 => Err(SendError::Refused {
                tracker: TRACKER,
                message: explain(&response),
            }),
            _ => Err(SendError::Unknown {
                tracker: TRACKER,
                message: explain(&response),
            }),
        }
    }

    fn find(&self, draft: &Draft, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |message| FindError {
            tracker: TRACKER,
            message,
        };
        let since_text = since.to_rfc3339_opts(SecondsFormat::Secs, true);
        let expected_body = normalised(draft.description());
        let mut found = Vec::new();
        // Issues updated since the attempt, newest first; created ones are among them.
        for page in 1.. {
            let response = api(
                &[
                    "--method",
                    "GET",
                    &self.issues_path(),
                    "-f",
                    "state=all",
                    "-f",
                    &format!("since={since_text}"),
                    "-f",
                    "sort=created",
                    "-f",
                    "direction=desc",
                    "-f",
                    "per_page=100",
                    "-f",
                    &format!("page={page}"),
                ],
                None,
            )
            .map_err(|failure| failed(failure.message()))?;
            if response.status != 200 {
                return Err(failed(explain(&response)));
            }
            let issues: Vec<Issue> = serde_json::from_str(&response.body)
                .map_err(|e| failed(format!("invalid GitHub issues: {e}")))?;
            let full = issues.len() == 100;
            let older = issues.last().is_some_and(|issue| issue.created_at < since);
            for issue in issues {
                if issue.pull_request.is_none()
                    && issue.created_at >= since
                    && issue.title == draft.title().as_str()
                    && normalised(issue.body.as_deref().unwrap_or_default()) == expected_body
                {
                    found.push(self.created(&issue).map_err(failed)?);
                }
            }
            if !full || older {
                break;
            }
        }
        Ok(found)
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        let failed = |message| LinkError {
            tracker: TRACKER,
            message,
        };
        let child = fetch_issue(item).map_err(failed)?;
        if sub_issue_ids(parent).map_err(failed)?.contains(&child.id) {
            return Ok(());
        }
        let (owner, name, number) =
            located(parent).ok_or_else(|| failed("not a GitHub issue".to_owned()))?;
        let response = api(
            &[
                "--method",
                "POST",
                &format!("repos/{owner}/{name}/issues/{number}/sub_issues"),
                "--input",
                "-",
            ],
            Some(&json!({"sub_issue_id": child.id}).to_string()),
        )
        .map_err(|failure| failed(failure.message()))?;
        match response.status {
            200 | 201 => Ok(()),
            _ => Err(failed(explain(&response))),
        }
    }
}

/// GitHub may store line endings or trailing whitespace differently from what was sent.
fn normalised(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_are_owner_and_name() {
        let issues = Issues::new("Paper/Widget.rs").unwrap();
        assert_eq!(
            issues.destination().tracker().to_string(),
            "github:github.com/paper/widget.rs"
        );
        assert_eq!(
            issues.destination(),
            Issues::new("paper/widget.rs").unwrap().destination()
        );
        for bad in [
            "paper",
            "paper/",
            "/widget",
            "paper/widget/x",
            "pa per/w",
            "../w",
        ] {
            assert!(Issues::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_cli_response_is_split_into_status_and_body() {
        let response =
            parse_response("HTTP/2.0 201 Created\nContent-Type: json\n\n{\"number\":1}").unwrap();
        assert_eq!(response.status, 201);
        assert_eq!(response.body, "{\"number\":1}");
        let response = parse_response("HTTP/1.1 404 Not Found\r\nA: b\r\n\r\n{}").unwrap();
        assert_eq!(response.status, 404);
        assert_eq!(response.body, "{}");
        assert!(parse_response("gh: connection reset").is_none());
        assert!(parse_response("").is_none());
    }

    #[test]
    fn errors_name_the_status_and_github_message() {
        let response = Response {
            status: 422,
            body: r#"{"message":"Validation Failed","errors":[{"message":"title is too long"}]}"#
                .to_owned(),
        };
        assert_eq!(
            explain(&response),
            "HTTP 422: Validation Failed; title is too long"
        );
    }

    #[test]
    fn fields_and_foreign_parents_are_refused_before_any_request() {
        let issues = Issues::new("paper/widget").unwrap();
        let draft = |fields: Vec<(&str, &str)>, parent: Option<&str>| {
            Draft::new(
                crate::domain::item::Title::parse("t").unwrap(),
                "",
                fields.into_iter().map(|(n, v)| {
                    (
                        crate::domain::item::FieldName::parse(n).unwrap(),
                        v.to_owned(),
                    )
                }),
                parent.map(|p| Reference::parse(p, None).unwrap()),
            )
            .unwrap()
        };
        assert!(matches!(
            issues.check(&draft(vec![("area", "x")], None)),
            Err(CheckError::Undeclared { .. })
        ));
        assert!(matches!(
            issues.check(&draft(vec![], Some("azure-devops:dev.azure.com/c:1"))),
            Err(CheckError::Parent { .. })
        ));
        assert!(matches!(
            issues.check(&draft(vec![], Some("github:github.com/paper/bad?name:1"))),
            Err(CheckError::Parent { .. })
        ));
        assert!(matches!(
            issues.check(&draft(vec![], Some("github:github.com/another/other:1"))),
            Err(CheckError::Parent { .. })
        ));
        // A parent the owner holds is then confirmed through the CLI (tests/it/github.rs).
    }
}
