//! GitHub Issues as an item tracker, through the authenticated GitHub CLI.

use std::{
    fmt,
    io::{self, Write},
    process::{Command, Stdio},
    time::Duration,
};

use chrono::{DateTime, SecondsFormat, Utc};
use http::StatusCode;
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use thiserror::Error;

use crate::{
    child::ChildExt,
    domain::{
        forge::Repository,
        item::{
            Created, Destination, Draft,
            ports::{CheckError, FindError, LinkError, NotCreated, SendError, Tracker},
        },
        tracker::{self, Provider, Reference, Selection},
    },
    excerpt::StrExt,
};

const TRACKER: &str = "GitHub";
const TITLE_LIMIT: usize = 256;
/// Longest a single GitHub request may run before its outcome is treated as unknown.
const TIMEOUT: Duration = Duration::from_mins(1);
/// The most entries GitHub returns on one page.
const PAGE: usize = 100;

/// Creates GitHub issues in one repository, as the GitHub CLI's authenticated identity.
#[derive(Debug, Clone)]
pub struct Issues {
    repository: Repository,
    destination: Destination,
}

impl Issues {
    /// Create issues in `repository` on github.com.
    pub fn new(repository: Repository) -> Self {
        let tracker = Selection::new(Provider::GITHUB, &format!("github.com/{repository}"))
            .expect("a GitHub repository's characters form a tracker scope");
        Self {
            repository,
            destination: Destination::new(tracker, ""),
        }
    }

    fn path(&self) -> String {
        format!("repos/{}/issues", self.repository)
    }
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
        let Some(issue) = Issue::from_reference(parent).filter(|issue| {
            issue
                .repository
                .owner()
                .eq_ignore_ascii_case(self.repository.owner())
        }) else {
            return Err(refused());
        };
        let unconfirmed = |source| CheckError::Unconfirmed {
            tracker: TRACKER,
            source,
        };
        // A mistyped parent would otherwise surface only after the issue exists.
        match issue.fetch() {
            Ok(found) if found.pull_request.is_some() => Err(refused()),
            Ok(found) if !found.is(parent) => Err(unconfirmed(
                Moved {
                    parent: parent.clone(),
                    url: found.html_url,
                }
                .into(),
            )),
            Ok(_) => Ok(()),
            Err(RequestError::Rejected(rejection)) if rejection.gone() => Err(refused()),
            Err(error) => Err(unconfirmed(error.into())),
        }
    }

    fn create(&self, draft: &Draft) -> Result<Created, SendError> {
        let body = NewIssue {
            title: draft.title().as_str(),
            body: draft.description(),
        };
        let response = api(
            &["--method", "POST", &self.path(), "--input", "-"],
            Some(&serde_json::to_string(&body).expect("an issue body serializes")),
        )
        .map_err(Failure::into_send)?;
        if response.status != StatusCode::CREATED {
            return Err(response.rejection().into_send());
        }
        // The issue exists, but this reply may not say which it is.
        let lost = |source| SendError::Unknown {
            tracker: TRACKER,
            source,
        };
        response
            .json::<Returned>()
            .map_err(|error| lost(error.into()))?
            .item(self.destination.tracker())
            .map_err(|error| lost(error.into()))
    }

    fn find(&self, draft: &Draft, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |source| FindError {
            tracker: TRACKER,
            source,
        };
        let path = self.path();
        let since_text = since.to_rfc3339_opts(SecondsFormat::Secs, true);
        let mut found = Vec::new();
        // Issues updated since the attempt, newest first; created ones are among them.
        for page in 1.. {
            let issues: Vec<Returned> = read(&[
                "--method",
                "GET",
                &path,
                "-f",
                "state=all",
                "-f",
                &format!("since={since_text}"),
                "-f",
                "sort=created",
                "-f",
                "direction=desc",
                "-f",
                &format!("per_page={PAGE}"),
                "-f",
                &format!("page={page}"),
            ])
            .map_err(|error| failed(error.into()))?;
            let full = issues.len() == PAGE;
            let older = issues.last().is_some_and(|issue| issue.created_at < since);
            for issue in issues.iter().filter(|issue| issue.matches(draft, since)) {
                found.push(
                    issue
                        .item(self.destination.tracker())
                        .map_err(|error| failed(error.into()))?,
                );
            }
            if !full || older {
                break;
            }
        }
        Ok(found)
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        let failed = |source| LinkError {
            tracker: TRACKER,
            source,
        };
        let issue = |reference: &Reference| {
            Issue::from_reference(reference)
                .ok_or_else(|| failed(Foreign(reference.clone()).into()))
        };
        let (child, parent) = (issue(item)?, issue(parent)?);
        let id = child.fetch().map_err(|error| failed(error.into()))?.id;
        if parent
            .sub_issue_ids()
            .map_err(|error| failed(error.into()))?
            .contains(&id)
        {
            return Ok(());
        }
        parent
            .add_sub_issue(id)
            .map_err(|error| failed(error.into()))
    }
}

/// One issue, addressed through the GitHub API.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Issue {
    repository: Repository,
    number: u64,
}

impl Issue {
    /// The GitHub issue `item` names, if it names one.
    fn from_reference(item: &Reference) -> Option<Self> {
        if item.provider().as_str() != Provider::GITHUB {
            return None;
        }
        let repository =
            Repository::parse(item.scope().as_str().strip_prefix("github.com/")?).ok()?;
        let number = item.native_id().as_str().parse().ok()?;
        Some(Self { repository, number })
    }

    fn path(&self) -> String {
        format!("repos/{}/issues/{}", self.repository, self.number)
    }

    /// The issue as GitHub returns it.
    fn fetch(&self) -> Result<Returned, RequestError> {
        read(&[&self.path()])
    }

    /// The database ids of every sub-issue.
    fn sub_issue_ids(&self) -> Result<Vec<u64>, RequestError> {
        #[derive(Deserialize)]
        struct Sub {
            id: u64,
        }
        let path = format!("{}/sub_issues", self.path());
        let mut ids = Vec::new();
        for page in 1.. {
            let subs: Vec<Sub> = read(&[
                "--method",
                "GET",
                &path,
                "-f",
                &format!("per_page={PAGE}"),
                "-f",
                &format!("page={page}"),
            ])?;
            let full = subs.len() == PAGE;
            ids.extend(subs.into_iter().map(|sub| sub.id));
            if !full {
                break;
            }
        }
        Ok(ids)
    }

    /// Make the issue with database id `id` a sub-issue of this one.
    fn add_sub_issue(&self, id: u64) -> Result<(), AddError> {
        let body = SubIssue { sub_issue_id: id };
        let response = api(
            &[
                "--method",
                "POST",
                &format!("{}/sub_issues", self.path()),
                "--input",
                "-",
            ],
            Some(&serde_json::to_string(&body).expect("a sub-issue body serializes")),
        )
        .map_err(AddError::Exchange)?;
        if response.status.is_success() {
            Ok(())
        } else {
            Err(AddError::Rejected(response.rejection()))
        }
    }
}

/// Run the GitHub API request `args` and parse its successful reply.
fn read<T: DeserializeOwned>(args: &[&str]) -> Result<T, RequestError> {
    let response = api(args, None).map_err(RequestError::Exchange)?;
    if !response.status.is_success() {
        return Err(RequestError::Rejected(response.rejection()));
    }
    response.json().map_err(RequestError::Malformed)
}

/// Run `gh api -i` with `args`, writing `input` to its stdin, and read the HTTP status and body
/// it printed.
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
    let output = child
        .output_within(TIMEOUT)
        .map_err(Failure::Wait)?
        .ok_or(Failure::Timeout)?;
    // The CLI exits with 4 when authentication is required, before it sends anything.
    let signed_out = output.status.code() == Some(4);
    match (
        unwritten,
        Response::parse(&String::from_utf8_lossy(&output.stdout)),
    ) {
        (None, Some(response)) => Ok(response),
        (_, None) if signed_out => {
            let said = String::from_utf8_lossy(&output.stderr).brief();
            Err(Failure::SignedOut((!said.is_empty()).then_some(said)))
        }
        (Some(error), _) => Err(Failure::Write(error)),
        (None, None) => {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(if said.is_empty() {
                Failure::Silent
            } else {
                Failure::Failed(said)
            })
        }
    }
}

/// The GitHub CLI brought back no HTTP response.
#[derive(Debug, Error)]
enum Failure {
    /// The CLI could not start, so nothing was sent.
    #[error("could not run the GitHub CLI")]
    Start(#[source] io::Error),
    /// The CLI's output could not be collected; the request may have been sent.
    #[error("could not read the GitHub CLI's output")]
    Wait(#[source] io::Error),
    /// The request could not be written to the CLI; it may have been sent.
    #[error("could not send the request to the GitHub CLI")]
    Write(#[source] io::Error),
    /// The CLI is not signed in, so it sent nothing; with its explanation, when it gave one.
    #[error(
        "the GitHub CLI is not signed in: {}",
        .0.as_deref().unwrap_or("run `gh auth login`")
    )]
    SignedOut(Option<String>),
    /// The CLI printed nothing; the request may have been sent.
    #[error("the GitHub CLI printed no response")]
    Silent,
    /// The CLI explained why it printed no response; the request may have been sent.
    #[error("the GitHub CLI failed: {0}")]
    Failed(String),
    /// The CLI did not finish in time and was stopped; the request may have been sent.
    #[error("the GitHub CLI did not reply within {} seconds", TIMEOUT.as_secs())]
    Timeout,
}

impl Failure {
    /// Whether the request may have reached GitHub.
    fn sent(&self) -> bool {
        !matches!(self, Self::Start(_) | Self::SignedOut(_))
    }

    fn into_send(self) -> SendError {
        if self.sent() {
            SendError::Unknown {
                tracker: TRACKER,
                source: self.into(),
            }
        } else {
            SendError::NotCreated(NotCreated::Unsent {
                tracker: TRACKER,
                source: self.into(),
            })
        }
    }
}

/// What the GitHub CLI printed for one request.
struct Response {
    status: StatusCode,
    body: String,
}

impl Response {
    /// Split `HTTP/2.0 201 Created`, headers, a blank line and the body.
    fn parse(stdout: &str) -> Option<Self> {
        let (status_line, rest) = stdout.split_once('\n')?;
        let mut words = status_line.split_whitespace();
        if !words.next()?.starts_with("HTTP/") {
            return None;
        }
        let status = StatusCode::from_bytes(words.next()?.as_bytes()).ok()?;
        let body = rest
            .split_once("\r\n\r\n")
            .or_else(|| rest.split_once("\n\n"))
            .map_or("", |(_, body)| body);
        Some(Self {
            status,
            body: body.to_owned(),
        })
    }

    fn json<T: DeserializeOwned>(&self) -> Result<T, Malformed> {
        serde_json::from_str(&self.body).map_err(Malformed)
    }

    /// What GitHub said went wrong.
    fn rejection(&self) -> Rejection {
        let said = serde_json::from_str::<Problem>(&self.body)
            .map(|problem| problem.to_string())
            .ok()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| self.body.brief());
        Rejection {
            status: self.status,
            said: (!said.is_empty()).then_some(said),
        }
    }
}

/// A GitHub API request did not return what was asked.
#[derive(Debug, Error)]
enum RequestError {
    /// No reply came back.
    #[error(transparent)]
    Exchange(Failure),
    /// GitHub refused the request.
    #[error(transparent)]
    Rejected(Rejection),
    /// The reply was not in the documented form.
    #[error(transparent)]
    Malformed(Malformed),
}

/// A sub-issue could not be added.
#[derive(Debug, Error)]
enum AddError {
    /// No reply came back.
    #[error(transparent)]
    Exchange(Failure),
    /// GitHub refused the request.
    #[error(transparent)]
    Rejected(Rejection),
}

/// A reply was not in the documented form.
#[derive(Debug, Error)]
#[error("the reply was not in the expected form")]
struct Malformed(#[source] serde_json::Error);

/// GitHub did not do what was asked.
#[derive(Debug, Error)]
struct Rejection {
    status: StatusCode,
    /// Its own explanation.
    said: Option<String>,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "HTTP {} {}",
            self.status.as_u16(),
            self.status
                .canonical_reason()
                .unwrap_or("unexpected status")
        )?;
        match &self.said {
            Some(text) => write!(f, ": {text}"),
            None => Ok(()),
        }
    }
}

impl Rejection {
    /// Whether the issue does not exist, or no longer does.
    fn gone(&self) -> bool {
        matches!(self.status, StatusCode::NOT_FOUND | StatusCode::GONE)
    }

    /// Classify a create reply that did not return the created issue.
    fn into_send(self) -> SendError {
        let tracker = TRACKER;
        match self.status.as_u16() {
            401 | 403 => SendError::NotCreated(NotCreated::Denied {
                tracker,
                source: self.into(),
            }),
            400..=499 if self.status != StatusCode::REQUEST_TIMEOUT => {
                SendError::NotCreated(NotCreated::Refused {
                    tracker,
                    source: self.into(),
                })
            }
            _ => SendError::Unknown {
                tracker,
                source: self.into(),
            },
        }
    }
}

/// GitHub returned something other than an issue in this repository.
#[derive(Debug, Error)]
enum ItemError {
    /// The reply named an issue number no reference can hold.
    #[error("GitHub returned an unusable issue number")]
    Number(#[source] tracker::ReferenceError),
    /// The reply's issue address names no work item.
    #[error("GitHub returned an unusable issue address")]
    Address(#[source] tracker::ParseError),
    /// The reply named another issue, or a pull request.
    #[error("GitHub returned a different issue than {0}")]
    Elsewhere(Reference),
}

/// The parent was moved, so the issue its reference reaches is another.
#[derive(Debug, Error)]
#[error("{parent} has moved to {url}; use its current reference")]
struct Moved {
    parent: Reference,
    url: String,
}

/// The reference does not name a GitHub issue.
#[derive(Debug, Error)]
#[error("{0} is not a GitHub issue")]
struct Foreign(Reference);

/// The body that opens an issue.
#[derive(Serialize)]
struct NewIssue<'a> {
    title: &'a str,
    body: &'a str,
}

/// The body that adds a sub-issue.
#[derive(Serialize)]
struct SubIssue {
    sub_issue_id: u64,
}

/// An issue as GitHub returns it.
#[derive(Deserialize)]
struct Returned {
    number: u64,
    id: u64,
    html_url: String,
    title: String,
    body: Option<String>,
    created_at: DateTime<Utc>,
    pull_request: Option<IgnoredAny>,
}

impl Returned {
    /// The created item, when this is an issue in `tracker`.
    fn item(&self, tracker: &Selection) -> Result<Created, ItemError> {
        let expected = Reference::new(
            Provider::GITHUB,
            tracker.scope().as_str(),
            &self.number.to_string(),
        )
        .map_err(ItemError::Number)?;
        let returned = Reference::parse(&self.html_url, None).map_err(ItemError::Address)?;
        if self.pull_request.is_some() || returned != expected {
            return Err(ItemError::Elsewhere(expected));
        }
        Ok(Created::new(expected, Some(self.html_url.clone())))
    }

    /// Whether this issue was created at or after `since` with `draft`'s title and description.
    fn matches(&self, draft: &Draft, since: DateTime<Utc>) -> bool {
        // GitHub may store line endings or trailing whitespace differently from what was sent.
        let normalised = |text: &str| text.replace("\r\n", "\n").trim_end().to_owned();
        self.pull_request.is_none()
            && self.created_at >= since
            && self.title == draft.title().as_str()
            && normalised(self.body.as_deref().unwrap_or_default())
                == normalised(draft.description())
    }

    /// Whether this is `item` itself. The CLI follows the redirect from a transferred issue or a
    /// renamed repository, so the issue a reference reaches may be another.
    fn is(&self, item: &Reference) -> bool {
        Reference::parse(&self.html_url, None).is_ok_and(|actual| {
            actual.provider() == item.provider()
                && actual
                    .scope()
                    .as_str()
                    .eq_ignore_ascii_case(item.scope().as_str())
                && actual.native_id() == item.native_id()
        })
    }
}

/// A GitHub error reply.
#[derive(Deserialize)]
struct Problem {
    message: Option<String>,
    errors: Option<Vec<Violation>>,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self
            .message
            .iter()
            .cloned()
            .chain(self.errors.iter().flatten().map(ToString::to_string))
            .filter(|part| !part.is_empty())
            .collect();
        f.write_str(&parts.join("; "))
    }
}

/// One entry of a GitHub error reply's `errors`: text, an object naming what was invalid, or
/// any other JSON, quoted as it came.
#[derive(Deserialize)]
#[serde(from = "serde_json::Value")]
enum Violation {
    Text(String),
    Described {
        message: Option<String>,
        resource: Option<String>,
        field: Option<String>,
        code: Option<String>,
    },
    Other(serde_json::Value),
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text)
            | Self::Described {
                message: Some(text),
                ..
            } => f.write_str(text),
            Self::Described {
                message: None,
                resource,
                field,
                code,
            } => {
                let parts: Vec<&str> = [resource, field, code]
                    .into_iter()
                    .filter_map(Option::as_deref)
                    .collect();
                f.write_str(&parts.join(" "))
            }
            Self::Other(value) => write!(f, "{value}"),
        }
    }
}

impl From<serde_json::Value> for Violation {
    fn from(value: serde_json::Value) -> Self {
        if let serde_json::Value::String(text) = value {
            return Self::Text(text);
        }
        let text = |key| {
            value
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let described = Self::Described {
            message: text("message"),
            resource: text("resource"),
            field: text("field"),
            code: text("code"),
        };
        match described {
            Self::Described {
                message: None,
                resource: None,
                field: None,
                code: None,
            } => Self::Other(value),
            described => described,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::item::{FieldName, Title};

    fn issues(repository: &str) -> Issues {
        Issues::new(Repository::parse(repository).unwrap())
    }

    fn draft(fields: &[(&str, &str)], parent: Option<&str>) -> Draft {
        Draft::new(
            Title::parse("Fix it").unwrap(),
            "Steps:\n1. Sign in",
            fields
                .iter()
                .map(|(n, v)| (FieldName::parse(n).unwrap(), (*v).to_owned())),
            parent.map(|p| Reference::parse(p, None).unwrap()),
        )
        .unwrap()
    }

    fn returned(number: u64, url: &str) -> Returned {
        Returned {
            number,
            id: 1000 + number,
            html_url: url.to_owned(),
            title: "Fix it".to_owned(),
            body: Some("Steps:\r\n1. Sign in\n".to_owned()),
            created_at: DateTime::from_timestamp(100, 0).unwrap(),
            pull_request: None,
        }
    }

    #[test]
    fn the_destination_is_the_repository_in_lowercase() {
        assert_eq!(
            issues("Paper/Widget.rs")
                .destination()
                .tracker()
                .to_string(),
            "github:github.com/paper/widget.rs"
        );
        assert_eq!(
            issues("Paper/Widget.rs").destination(),
            issues("paper/widget.rs").destination()
        );
    }

    #[test]
    fn the_cli_response_is_split_into_status_and_body() {
        let response =
            Response::parse("HTTP/2.0 201 Created\nContent-Type: json\n\n{\"number\":1}").unwrap();
        assert_eq!(response.status, StatusCode::CREATED);
        assert_eq!(response.body, "{\"number\":1}");
        let response = Response::parse("HTTP/1.1 404 Not Found\r\nA: b\r\n\r\n{}").unwrap();
        assert_eq!(response.status, StatusCode::NOT_FOUND);
        assert_eq!(response.body, "{}");
        assert!(Response::parse("gh: connection reset").is_none());
        assert!(Response::parse("HTTP/2.0 abc\n\n").is_none());
        assert!(Response::parse("").is_none());
    }

    #[test]
    fn errors_name_the_status_and_github_message() {
        let said = |status, body: &str| {
            Response {
                status,
                body: body.to_owned(),
            }
            .rejection()
            .to_string()
        };
        assert_eq!(
            said(
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"message":"Validation Failed","errors":[{"message":"title is too long"},{"resource":"Issue","field":"title","code":"missing_field"},"plain"]}"#
            ),
            "HTTP 422 Unprocessable Entity: Validation Failed; title is too long; Issue title missing_field; plain"
        );
        // A null or unexpected `errors` keeps the message; an entry of another shape is quoted.
        assert_eq!(
            said(
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"message":"Validation Failed","errors":null}"#
            ),
            "HTTP 422 Unprocessable Entity: Validation Failed"
        );
        assert_eq!(
            said(
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"message":"Validation Failed","errors":[{"code":7}]}"#
            ),
            r#"HTTP 422 Unprocessable Entity: Validation Failed; {"code":7}"#
        );
        assert_eq!(
            said(
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"message":"Validation Failed","errors":[{"value":"x"},["a"]]}"#
            ),
            r#"HTTP 422 Unprocessable Entity: Validation Failed; {"value":"x"}; ["a"]"#
        );
        // A body that is not an error document is quoted on one line.
        assert_eq!(
            said(StatusCode::BAD_GATEWAY, "<html>\n bad gateway\n</html>"),
            "HTTP 502 Bad Gateway: <html> bad gateway </html>"
        );
        assert_eq!(said(StatusCode::BAD_GATEWAY, " "), "HTTP 502 Bad Gateway");
    }

    #[test]
    fn statuses_classify_by_whether_an_issue_can_exist() {
        let class = |status| match (Rejection {
            status: StatusCode::from_u16(status).unwrap(),
            said: None,
        })
        .into_send()
        {
            SendError::NotCreated(NotCreated::Denied { .. }) => "denied",
            SendError::NotCreated(NotCreated::Refused { .. }) => "refused",
            SendError::NotCreated(NotCreated::Unsent { .. }) => "unsent",
            SendError::Unknown { .. } => "unknown",
        };
        for status in [401, 403] {
            assert_eq!(class(status), "denied", "{status}");
        }
        for status in [400, 404, 410, 422, 429] {
            assert_eq!(class(status), "refused", "{status}");
        }
        for status in [200, 202, 408, 500, 502] {
            assert_eq!(class(status), "unknown", "{status}");
        }
    }

    #[test]
    fn only_a_cli_that_never_ran_or_is_signed_out_sent_nothing() {
        assert!(!Failure::Start(io::ErrorKind::NotFound.into()).sent());
        assert!(!Failure::SignedOut(None).sent());
        assert!(!Failure::SignedOut(Some("gh auth login".to_owned())).sent());
        for failure in [
            Failure::Wait(io::ErrorKind::Interrupted.into()),
            Failure::Write(io::ErrorKind::BrokenPipe.into()),
            Failure::Silent,
            Failure::Failed("HTTP 502".to_owned()),
            Failure::Timeout,
        ] {
            assert!(failure.sent(), "{failure}");
        }
    }

    #[test]
    fn a_returned_issue_must_be_in_the_repository_and_not_a_pull_request() {
        let tracker = issues("paper/widget").destination().tracker().clone();
        let item = returned(7, "https://github.com/paper/widget/issues/7")
            .item(&tracker)
            .unwrap();
        assert_eq!(
            item.reference().to_string(),
            "github:github.com/paper/widget:7"
        );
        assert!(matches!(
            returned(7, "https://github.com/paper/other/issues/7").item(&tracker),
            Err(ItemError::Elsewhere(_))
        ));
        assert!(matches!(
            returned(7, "https://github.com/paper/widget/issues/8").item(&tracker),
            Err(ItemError::Elsewhere(_))
        ));
        let pull = Returned {
            pull_request: Some(IgnoredAny),
            ..returned(7, "https://github.com/paper/widget/issues/7")
        };
        assert!(matches!(pull.item(&tracker), Err(ItemError::Elsewhere(_))));
    }

    #[test]
    fn an_earlier_attempt_matches_by_content_and_time() {
        let draft = draft(&[], None);
        let since = DateTime::from_timestamp(100, 0).unwrap();
        let issue = || returned(7, "https://github.com/paper/widget/issues/7");
        assert!(issue().matches(&draft, since));
        assert!(!issue().matches(&draft, DateTime::from_timestamp(101, 0).unwrap()));
        assert!(
            !Returned {
                title: "Other".to_owned(),
                ..issue()
            }
            .matches(&draft, since)
        );
        assert!(
            !Returned {
                body: None,
                ..issue()
            }
            .matches(&draft, since)
        );
    }

    #[test]
    fn only_github_issue_references_are_addressable() {
        let of = |text: &str| Issue::from_reference(&Reference::parse(text, None).unwrap());
        assert_eq!(
            of("github:github.com/paper/widget:7").map(|issue| issue.path()),
            Some("repos/paper/widget/issues/7".to_owned())
        );
        assert!(of("github:github.com/paper/bad?name:1").is_none());
        assert!(of("azure-devops:dev.azure.com/c:1").is_none());
    }

    #[test]
    fn fields_and_foreign_parents_are_refused_before_any_request() {
        let issues = issues("paper/widget");
        assert!(matches!(
            issues.check(&draft(&[("area", "x")], None)),
            Err(CheckError::Undeclared { .. })
        ));
        for parent in [
            "azure-devops:dev.azure.com/c:1",
            "github:github.com/paper/bad?name:1",
            "github:github.com/another/other:1",
        ] {
            assert!(
                matches!(
                    issues.check(&draft(&[], Some(parent))),
                    Err(CheckError::Parent { .. })
                ),
                "{parent}"
            );
        }
        // A parent the owner holds is then confirmed through the CLI (tests/it/github.rs).
    }
}
