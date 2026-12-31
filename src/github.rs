//! Read the closing pull requests of a GitHub issue through the authenticated GitHub CLI.

/// One request to GitHub's REST API through the GitHub CLI.
mod api;
/// GitHub Issues as an item tracker.
pub mod issues;
/// The open pull requests and issues of a clone's repository.
pub(crate) mod open;
/// The pages of a list, as GraphQL gives them.
mod pages;
/// Pull requests, as `tj review` reads them and reports on them.
pub mod pull;
/// The issues and pull requests that replace memory notes, in any repository.
pub mod replacements;

use std::{
    io,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use serde::Deserialize;
use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

use crate::{
    command::{ChildExt as _, Group},
    domain::forge::{IssueRef, Links, Oid, OidError, Pull, PullRef, ReferenceError, State},
};

/// GitHub's REST API.
pub const API: &str = "https://api.github.com/";

/// Longest the read of an issue's closing links may run, as long as a REST request may.
const TIMEOUT: Duration = Duration::from_mins(1);

/// Longest `gh auth token` may take to answer.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);

const QUERY: &str = "query($owner:String!,$repo:String!,$number:Int!){repository(owner:$owner,name:$repo){issue(number:$number){closedByPullRequestsReferences(first:2,includeClosedPrs:true){totalCount nodes{url headRefOid state mergeCommit{oid}}}}}}";

/// What asks GitHub's REST API without the CLI, for at most `limit` a request, handing back an
/// answer whatever its status.
pub(crate) fn rest_agent(limit: Duration) -> Agent {
    // The platform's roots, as `gh` uses, so a proxy's or a company's root is trusted too.
    let config = Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(limit))
        .http_status_as_error(false)
        .build();
    Agent::new_with_config(config)
}

/// GitHub could not provide an authoritative issue observation.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The native CLI could not start or its output could not be collected.
    #[error("could not run the GitHub CLI")]
    Run(#[source] io::Error),
    /// The native CLI didn't finish in time and was stopped.
    #[error("the GitHub CLI did not reply within {} seconds", TIMEOUT.as_secs())]
    Timeout,
    /// The native CLI reported a failing exit status.
    #[error("could not read the GitHub issue: {0}")]
    Rejected(String),
    /// GitHub reported a GraphQL error, potentially alongside partial data.
    #[error("incomplete GitHub issue lookup")]
    Incomplete,
    /// The CLI returned an invalid GraphQL response envelope.
    #[error("invalid GitHub issue response")]
    Response(#[source] serde_json::Error),
    /// The returned node count could not represent the first page of up to two results.
    #[error("inconsistent GitHub pull request count")]
    Count,
    /// A closing link did not identify a pull request.
    #[error("invalid linked GitHub pull request")]
    Pull(#[source] ReferenceError),
    /// The observed head did not identify a commit.
    #[error("invalid linked pull request revision")]
    Head(#[source] OidError),
    /// A reported merge commit was not a full Git object identifier.
    #[error("invalid pull request merge commit")]
    Merge(#[source] OidError),
    /// A merged response needs its merge commit before TJ can close the item.
    #[error("merged PR has no merge commit")]
    MissingMerge,
}

/// The token the GitHub CLI holds for github.com, which TJ sends with its own requests to
/// GitHub's REST API, as it reads the marketplace and downloads plugins. None when `gh` holds
/// none, can't be run or doesn't answer before its deadline or `stop`: GitHub then answers
/// public reads without one, within a lower rate limit.
pub fn token(stop: &AtomicBool) -> Option<String> {
    let mut command = Command::new("gh");
    command
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = Group::new(command)
        .spawn()
        .ok()?
        .output_until(TOKEN_TIMEOUT, stop)
        .ok()??;
    let token = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !token.is_empty()).then_some(token)
}

/// The GitHub CLI adapter used to observe exact closing relationships.
pub struct Client;

impl Client {
    /// Query the tracker issue and validate the complete first page of closing links. A CLI
    /// that hasn't answered within a minute is stopped, so a long-lived caller such as `tj mcp`
    /// or the runtime's poller isn't held by it.
    pub fn read(&self, issue: &IssueRef) -> Result<Links, ReadError> {
        let mut command = Command::new("gh");
        command
            .env("GH_REPO", format!("github.com/{}", issue.repository()))
            .args([
                "api",
                "--hostname",
                "github.com",
                "graphql",
                "-f",
                &format!("query={QUERY}"),
                "-f",
                &format!("owner={}", issue.repository().owner()),
                "-f",
                &format!("repo={}", issue.repository().name()),
                "-F",
                &format!("number={}", issue.number()),
            ]);
        observe(command, TIMEOUT)
    }
}

/// Run `command`, a closing-links query, for up to `timeout`, and validate what it printed.
fn observe(mut command: Command, timeout: Duration) -> Result<Links, ReadError> {
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(ReadError::Run)?
        .output_within(timeout)
        .map_err(ReadError::Run)?
        .ok_or(ReadError::Timeout)?;
    if !output.status.success() {
        return Err(ReadError::Rejected(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Reply::decode(&output.stdout)
}

#[derive(Deserialize)]
struct Reply {
    errors: Option<Vec<serde::de::IgnoredAny>>,
    data: Option<Data>,
}
#[derive(Deserialize)]
struct Data {
    repository: Option<Repository>,
}
#[derive(Deserialize)]
struct Repository {
    issue: Option<Issue>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    closed_by_pull_requests_references: Connection,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    total_count: usize,
    nodes: Vec<PullNode>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    url: String,
    head_ref_oid: String,
    state: PullState,
    merge_commit: Option<Commit>,
}
#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum PullState {
    Open,
    Closed,
    Merged,
}
#[derive(Deserialize)]
struct Commit {
    oid: String,
}

impl Reply {
    fn decode(bytes: &[u8]) -> Result<Links, ReadError> {
        let response: Self = serde_json::from_slice(bytes).map_err(ReadError::Response)?;
        if response.errors.is_some_and(|errors| !errors.is_empty()) {
            return Err(ReadError::Incomplete);
        }
        let issue = response
            .data
            .and_then(|data| data.repository)
            .and_then(|repo| repo.issue)
            .ok_or(ReadError::Incomplete)?;
        issue.closed_by_pull_requests_references.try_into()
    }
}

impl TryFrom<Connection> for Links {
    type Error = ReadError;
    fn try_from(page: Connection) -> Result<Self, Self::Error> {
        if page.nodes.len() != page.total_count.min(2) {
            return Err(ReadError::Count);
        }
        let mut pulls = page.nodes.into_iter().map(Pull::try_from);
        match (pulls.next().transpose()?, pulls.next().transpose()?) {
            (Some(pull), None) => Ok(Self::Single(pull)),
            _ => Ok(Self::NotSingle),
        }
    }
}

impl TryFrom<PullNode> for Pull {
    type Error = ReadError;
    fn try_from(node: PullNode) -> Result<Self, Self::Error> {
        let reference = PullRef::parse(&node.url).map_err(ReadError::Pull)?;
        let head = Oid::parse(&node.head_ref_oid).map_err(ReadError::Head)?;
        let merge = node
            .merge_commit
            .map(|commit| Oid::parse(&commit.oid))
            .transpose()
            .map_err(ReadError::Merge)?;
        let state = match node.state {
            PullState::Open => State::Open,
            PullState::Closed => State::Closed,
            PullState::Merged => State::Merged(merge.ok_or(ReadError::MissingMerge)?),
        };
        Ok(Self::new(reference, head, state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn reply(nodes: &[Value], total: usize) -> Value {
        json!({"data":{"repository":{"issue":{"closedByPullRequestsReferences":{
            "nodes": nodes, "totalCount": total
        }}}}})
    }

    #[cfg(unix)]
    #[test]
    fn a_cli_that_doesnt_answer_in_time_is_stopped() {
        let mut command = Command::new("sleep");
        command.arg("30");
        let started = std::time::Instant::now();

        let error = observe(command, Duration::from_millis(100)).unwrap_err();

        assert!(matches!(error, ReadError::Timeout), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_partial_graphql_response_never_becomes_an_actionable_link_change() {
        let node = json!({
            "url":"https://github.com/paper/widget/pull/2",
            "headRefOid":"b".repeat(40), "state":"OPEN", "mergeCommit":null
        });
        let mut partial = reply(std::slice::from_ref(&node), 1);
        partial["errors"] = json!([{"message":"partial data"}]);
        assert!(matches!(
            Reply::decode(partial.to_string().as_bytes()),
            Err(ReadError::Incomplete)
        ));
        assert!(matches!(
            Reply::decode(reply(&[], 1).to_string().as_bytes()),
            Err(ReadError::Count)
        ));
        assert!(matches!(
            Reply::decode(reply(&[node.clone(), node], 9).to_string().as_bytes()),
            Ok(Links::NotSingle)
        ));
    }

    #[test]
    fn a_merged_observation_requires_the_exact_merge_oid() {
        let node = json!({
            "url":"https://github.com/paper/widget/pull/2",
            "headRefOid":"a".repeat(40), "state":"MERGED", "mergeCommit":null
        });
        assert!(matches!(
            Reply::decode(reply(&[node], 1).to_string().as_bytes()),
            Err(ReadError::MissingMerge)
        ));
    }
}
