//! One request to GitHub's REST API through the authenticated GitHub CLI, and what came back.

use std::{
    fmt, io, iter,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use http::{Method, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;

use crate::{
    command::{Group, Writing},
    excerpt::StrExt,
    worktree::CommandExt as _,
};

/// Longest a single GitHub request may run before its outcome is treated as unknown.
pub(super) const TIMEOUT: Duration = Duration::from_mins(1);
/// The most entries GitHub returns on one page.
pub(super) const PAGE: usize = 100;
/// How long the write to an exited CLI's stdin gets to end.
const WRITE_RELEASE: Duration = Duration::from_secs(1);

/// Run the GitHub API request `args` and parse its successful reply. The request stops as
/// [`Stop`] says.
pub(super) fn read<T: DeserializeOwned>(args: &[&str], stop: Stop<'_>) -> Result<T, RequestError> {
    api(args, None, stop)
        .map_err(RequestError::Exchange)?
        .success()
}

/// Each page of the list at `path`, as `query`, such as `state=open`, filters and sorts it. A
/// page GitHub doesn't fill is the last, and so is a request that fails.
pub(super) fn pages<T: DeserializeOwned>(
    path: &str,
    query: &[&str],
    stop: Stop<'_>,
) -> impl Iterator<Item = Result<Vec<T>, RequestError>> {
    let mut next = Some(1);
    iter::from_fn(move || {
        let page = next.take()?;
        let (size, number) = (format!("per_page={PAGE}"), format!("page={page}"));
        let mut args = vec!["--method", "GET", path];
        for field in query.iter().copied().chain([size.as_str(), &number]) {
            args.extend(["-f", field]);
        }
        let entries: Result<Vec<T>, _> = read(&args, stop);
        if entries.as_ref().is_ok_and(|entries| entries.len() == PAGE) {
            next = Some(page + 1);
        }
        Some(entries)
    })
}

/// Run `gh api -i` with `args`, writing `input` to its stdin, and read the HTTP status and body
/// it printed. The request stops as [`Stop`] says.
pub(super) fn api(args: &[&str], input: Option<&str>, stop: Stop<'_>) -> Result<Response, Failure> {
    exchange(Command::new("gh"), args, input, stop, TIMEOUT)
}

/// Send `body` as JSON to `path` with `method`, and read what came back. The request stops as
/// [`Stop`] says.
pub(super) fn send(
    method: &Method,
    path: &str,
    body: &impl Serialize,
    stop: Stop<'_>,
) -> Result<Response, Failure> {
    let body = serde_json::to_string(body).expect("a request body serializes");
    let args = ["--method", method.as_str(), path, "--input", "-"];
    api(&args, Some(&body), stop)
}

/// Run the GitHub API request `args` in `clone`, so `{owner}` and `{repo}` in its path name the
/// repository the clone's remotes point to on github.com, never on another host, and parse its
/// successful reply. `GH_REPO` and Git's repository variables are ignored, since the clone is
/// what the request asks about. The request
/// stops as [`Stop`] says, and after `within`.
pub(super) fn read_in<T: DeserializeOwned>(
    clone: &Path,
    args: &[&str],
    stop: Stop<'_>,
    within: Duration,
) -> Result<T, RequestError> {
    let mut command = Command::new("gh");
    command
        .current_dir(clone)
        .env_remove("GH_REPO")
        .env("GH_HOST", "github.com")
        .without_repository();
    exchange(command, args, None, stop, within)
        .map_err(RequestError::Exchange)?
        .success()
}

/// How a request stops, besides at its deadline.
#[derive(Debug, Clone, Copy)]
pub(super) enum Stop<'a> {
    /// With TJ, when the terminal's Ctrl-C reaches both: for a command that doesn't handle
    /// Ctrl-C itself.
    WithTerminal,
    /// Once the flag is set, apart from the terminal, so its Ctrl-C doesn't reach the request:
    /// for a command whose Ctrl-C handler sets the flag, or a never-set flag for a request
    /// that must finish.
    Apart(&'a AtomicBool),
}

impl<'a> From<Option<&'a AtomicBool>> for Stop<'a> {
    /// [`Stop::Apart`] with a flag, and [`Stop::WithTerminal`] without one.
    fn from(flag: Option<&'a AtomicBool>) -> Self {
        flag.map_or(Self::WithTerminal, Self::Apart)
    }
}

/// Run `command` with `args`, stopped after `within` or as `stop` says. `input` goes to its
/// stdin from another thread, so a CLI that never reads it still meets the deadline.
fn exchange(
    mut command: Command,
    args: &[&str],
    input: Option<&str>,
    stop: Stop<'_>,
    within: Duration,
) -> Result<Response, Failure> {
    command
        .args(["api", "-i", "--hostname", "github.com"])
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let never = AtomicBool::new(false);
    let (group, flag) = match stop {
        Stop::WithTerminal => (Group::shared(command), &never),
        Stop::Apart(flag) => (Group::new(command), flag),
    };
    let mut child = group.spawn().map_err(Failure::Start)?;
    // A CLI that stops reading early, such as a signed-out one, fails this write. Its exit
    // status then says whether it could have sent anything; the write closes stdin.
    let writing = input.map(|input| {
        let stdin = child.stdin().expect("stdin is piped");
        Writing::start(stdin, input.as_bytes().to_vec())
    });
    let output = child
        .output_until(within, flag)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                Failure::Interrupted
            } else {
                Failure::Wait(error)
            }
        })?
        .ok_or(Failure::Timeout(within))?;
    // The CLI has exited, so its stdin is closed and the write has ended or soon fails.
    let unwritten =
        writing.and_then(|writing| writing.finish_by(Instant::now() + WRITE_RELEASE).err());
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
            Err(Failure::said(said))
        }
    }
}

/// The GitHub CLI brought back no HTTP response.
#[derive(Debug, Error)]
pub(super) enum Failure {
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
    /// The CLI couldn't connect to GitHub, as it explained, so it sent nothing.
    #[error("the GitHub CLI failed: {0}")]
    Unconnected(String),
    /// The connection failed before a response came, as the CLI explained; the request may have
    /// been sent.
    #[error("the GitHub CLI failed: {0}")]
    Dropped(String),
    /// The CLI explained why it printed no response; the request may have been sent.
    #[error("the GitHub CLI failed: {0}")]
    Failed(String),
    /// The CLI did not finish in time and was stopped; the request may have been sent.
    #[error("the GitHub CLI did not reply within {} seconds", .0.as_secs())]
    Timeout(Duration),
    /// Ctrl-C, `SIGTERM` or `SIGHUP` stopped the CLI; the request may have been sent.
    #[error("the request to GitHub was stopped")]
    Interrupted,
}

impl Failure {
    /// The failure of a CLI that printed no response and `said` why. It words an unknown host
    /// itself, and passes on any other connection failure as Go words one: the request's method
    /// and quoted address, then what failed, which starts with `dial` until it is connected.
    fn said(said: String) -> Self {
        if said.is_empty() {
            Self::Silent
        } else if said.starts_with("error connecting to ") || said.contains(": dial tcp") {
            Self::Unconnected(said)
        } else if said.contains(" \"https://api.github.com/") {
            Self::Dropped(said)
        } else {
            Self::Failed(said)
        }
    }

    /// Whether the request may have reached GitHub.
    pub(super) fn sent(&self) -> bool {
        !matches!(
            self,
            Self::Start(_) | Self::SignedOut(_) | Self::Unconnected(_)
        )
    }
}

/// What the GitHub CLI printed for one request.
pub(super) struct Response {
    pub(super) status: StatusCode,
    pub(super) body: String,
}

impl Response {
    /// Split `HTTP/2.0 201 Created`, headers, a blank line and the body.
    pub(super) fn parse(stdout: &str) -> Option<Self> {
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

    /// The body of a successful reply, or GitHub's refusal.
    pub(super) fn success<T: DeserializeOwned>(self) -> Result<T, RequestError> {
        if !self.status.is_success() {
            return Err(RequestError::Rejected(self.rejection()));
        }
        self.json().map_err(RequestError::Malformed)
    }

    /// Whether GitHub did what was asked, for a request whose reply has no body.
    pub(super) fn done(self) -> Result<(), RequestError> {
        if self.status.is_success() {
            Ok(())
        } else {
            Err(RequestError::Rejected(self.rejection()))
        }
    }

    pub(super) fn json<T: DeserializeOwned>(&self) -> Result<T, Malformed> {
        serde_json::from_str(&self.body).map_err(Malformed)
    }

    /// What GitHub said went wrong.
    pub(super) fn rejection(&self) -> Rejection {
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

/// Whether an issue or a pull request is open, as GitHub says it.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum State {
    Open,
    Closed,
}

/// A GitHub API request did not return what was asked.
#[derive(Debug, Error)]
pub(super) enum RequestError {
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

impl RequestError {
    /// Whether GitHub may have acted on the request: one it refused for the request's own
    /// fault did nothing, but a server error or a `408` leaves it unknown, and a reply in the
    /// wrong form came after it acted.
    pub(super) fn sent(&self) -> bool {
        match self {
            Self::Exchange(failure) => failure.sent(),
            Self::Rejected(rejection) => {
                rejection.status.is_server_error()
                    || rejection.status == StatusCode::REQUEST_TIMEOUT
            }
            Self::Malformed(_) => true,
        }
    }

    /// The status by which GitHub refused the request, when waiting or signing in again
    /// wouldn't change its answer.
    pub(super) fn refused(&self) -> Option<StatusCode> {
        let Self::Rejected(rejection) = self else {
            return None;
        };
        let lasting = matches!(
            rejection.status,
            StatusCode::BAD_REQUEST
                | StatusCode::FORBIDDEN
                | StatusCode::PAYLOAD_TOO_LARGE
                | StatusCode::UNPROCESSABLE_ENTITY
        );
        let hurried = rejection.said.as_ref().is_some_and(|said| {
            let said = said.to_lowercase();
            said.contains("rate limit") || said.contains("too quickly")
        });
        (lasting && !hurried).then_some(rejection.status)
    }

    /// Whether the connection to GitHub failed, so the same request may get through later.
    pub(super) fn dropped(&self) -> bool {
        matches!(
            self,
            Self::Exchange(Failure::Unconnected(_) | Failure::Dropped(_))
        )
    }
}

/// A reply was not in the documented form.
#[derive(Debug, Error)]
#[error("the reply was not in the expected form")]
pub(super) struct Malformed(#[source] serde_json::Error);

/// GitHub did not do what was asked.
#[derive(Debug, Error)]
pub(super) struct Rejection {
    pub(super) status: StatusCode,
    /// Its own explanation.
    pub(super) said: Option<String>,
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
    /// Whether what was asked for does not exist, or no longer does.
    pub(super) fn gone(&self) -> bool {
        matches!(self.status, StatusCode::NOT_FOUND | StatusCode::GONE)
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
#[serde(untagged)]
enum Violation {
    Text(String),
    Message {
        message: String,
    },
    Coded {
        resource: Option<String>,
        field: Option<String>,
        code: String,
    },
    Other(serde_json::Value),
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) | Self::Message { message: text } => f.write_str(text),
            Self::Coded {
                resource,
                field,
                code,
            } => {
                for part in [resource, field].into_iter().flatten() {
                    write!(f, "{part} ")?;
                }
                f.write_str(code)
            }
            Self::Other(value) => write!(f, "{value}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_for_the_request_s_own_fault_certainly_did_nothing() {
        for (status, sent) in [
            (403, false),
            (404, false),
            (422, false),
            (408, true),
            (500, true),
            (502, true),
        ] {
            let error = RequestError::Rejected(Rejection {
                status: StatusCode::from_u16(status).unwrap(),
                said: None,
            });
            assert_eq!(error.sent(), sent, "{status}");
        }
        let malformed = serde_json::from_str::<u8>("x").unwrap_err();
        assert!(RequestError::Malformed(Malformed(malformed)).sent());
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
    fn only_a_cli_that_never_ran_or_is_signed_out_sent_nothing() {
        assert!(!Failure::Start(io::ErrorKind::NotFound.into()).sent());
        assert!(!Failure::SignedOut(None).sent());
        assert!(!Failure::SignedOut(Some("gh auth login".to_owned())).sent());
        for failure in [
            Failure::Wait(io::ErrorKind::Interrupted.into()),
            Failure::Write(io::ErrorKind::BrokenPipe.into()),
            Failure::Silent,
            Failure::Failed("HTTP 502".to_owned()),
            Failure::Timeout(TIMEOUT),
            Failure::Interrupted,
        ] {
            assert!(failure.sent(), "{failure}");
        }
    }

    #[test]
    fn a_refusal_that_waiting_or_signing_in_lifts_is_not_a_lasting_one() {
        for (status, said, refused) in [
            (422, "Validation Failed", true),
            (403, "Must have admin rights", true),
            (422, "Validation Failed; was submitted too quickly", false),
            (403, "You have exceeded a secondary rate limit", false),
            (401, "Bad credentials", false),
            (429, "Too many requests", false),
            (502, "Server Error", false),
        ] {
            let error = RequestError::Rejected(Rejection {
                status: StatusCode::from_u16(status).unwrap(),
                said: Some(said.to_owned()),
            });
            assert_eq!(error.refused().is_some(), refused, "{status} {said}");
        }
    }

    #[test]
    fn a_dropped_connection_is_told_from_the_cli_s_other_failures() {
        for (said, dropped, sent) in [
            (
                "error connecting to api.github.com\ncheck your internet connection or \
                 https://githubstatus.com",
                true,
                false,
            ),
            (
                r#"Post "https://api.github.com/repos/o/r/issues/7/comments": dial tcp 140.82.121.6:443: connect: connection refused"#,
                true,
                false,
            ),
            (
                r#"Post "https://api.github.com/repos/o/r/issues/7/comments": read tcp 10.0.0.2:5->140.82.121.6:443: read: connection reset by peer"#,
                true,
                true,
            ),
            (r#"Get "https://api.github.com/repos/o/r": EOF"#, true, true),
            ("unable to determine base repository", false, true),
        ] {
            let error = RequestError::Exchange(Failure::said(said.to_owned()));
            assert_eq!((error.dropped(), error.sent()), (dropped, sent), "{said}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_cli_that_never_reads_its_input_is_still_stopped() {
        use std::{
            sync::{Arc, mpsc},
            thread,
        };

        // More than a pipe holds, to a CLI that never reads it.
        let input = "x".repeat(4 * 1024 * 1024);
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let asked = Arc::clone(&stop);
        thread::spawn(move || {
            let mut cli = Command::new("sh");
            cli.args(["-c", "sleep 30", "sh"]);
            let _ = sender.send(exchange(
                cli,
                &[],
                Some(&input),
                Stop::Apart(&asked),
                TIMEOUT,
            ));
        });
        thread::sleep(Duration::from_millis(300));
        stop.store(true, std::sync::atomic::Ordering::SeqCst);

        let outcome = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("the request ended once stopped");

        assert!(matches!(outcome, Err(Failure::Interrupted)));
    }
}
