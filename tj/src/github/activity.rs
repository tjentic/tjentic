//! Each tracked item's state and its linked pull requests, read in one GraphQL query per
//! repository through the GitHub CLI.

use std::{collections::HashMap, fmt::Write as _, io, process::Command};

use serde::Deserialize;
use thiserror::Error;

use crate::domain::status::{Checks, Item, Pull, Review, Stage};

/// GitHub could not report the items.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The GitHub CLI could not start.
    #[error("could not run the GitHub CLI")]
    Run(#[source] io::Error),
    /// The GitHub CLI failed, as when it is signed out or offline.
    #[error("GitHub: {0}")]
    Rejected(String),
    /// The answer was not the JSON TJ expects.
    #[error("unreadable answer from GitHub")]
    Response(#[source] serde_json::Error),
}

const PULL: &str = "fragment P on PullRequest { url state isDraft body headRefName \
    commits(last: 1) { nodes { commit { status { context(name: \"review\") { state description } } \
    statusCheckRollup { contexts(first: 100) { nodes { __typename \
    ... on CheckRun { status conclusion } ... on StatusContext { context state } } } } } } } }";

/// The query for these numbers in one repository, each under the alias `n<number>`.
fn query(numbers: &[u64]) -> String {
    let mut query = String::from(
        "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) {",
    );
    for number in numbers {
        let _ = write!(
            query,
            " n{number}: issueOrPullRequest(number: {number}) {{ __typename \
            ... on Issue {{ url state timelineItems(last: 50, itemTypes: [CROSS_REFERENCED_EVENT, CONNECTED_EVENT]) \
            {{ nodes {{ __typename ... on CrossReferencedEvent {{ source {{ __typename ...P }} }} \
            ... on ConnectedEvent {{ subject {{ __typename ...P }} }} }} }} }} \
            ... on PullRequest {{ ...P }} }}"
        );
    }
    query.push_str(" } } ");
    query.push_str(PULL);
    query
}

#[derive(Deserialize)]
struct Envelope {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<GraphError>,
}

#[derive(Deserialize)]
struct GraphError {
    message: String,
}

#[derive(Deserialize)]
struct Data {
    repository: Option<HashMap<String, Option<Node>>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Node {
    Issue {
        url: String,
        state: String,
        #[serde(rename = "timelineItems")]
        timeline: Timeline,
    },
    PullRequest(PullNode),
}

#[derive(Deserialize)]
struct Timeline {
    nodes: Vec<Option<Event>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Event {
    #[serde(rename = "CrossReferencedEvent")]
    CrossReferenced { source: Linked },
    #[serde(rename = "ConnectedEvent")]
    Connected { subject: Linked },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Linked {
    PullRequest(PullNode),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    url: String,
    head_ref_name: String,
    state: String,
    is_draft: bool,
    body: String,
    commits: Commits,
}

#[derive(Deserialize)]
struct Commits {
    nodes: Vec<CommitNode>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status: Option<Status>,
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Status {
    context: Option<StatusContext>,
}

#[derive(Deserialize)]
struct StatusContext {
    state: String,
    description: Option<String>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Contexts,
}

#[derive(Deserialize)]
struct Contexts {
    nodes: Vec<Option<CheckNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum CheckNode {
    CheckRun {
        status: String,
        conclusion: Option<String>,
    },
    StatusContext {
        context: String,
        state: String,
    },
}

impl PullNode {
    /// The pull request, or nothing if it was closed without merging.
    fn into_pull(self) -> Option<Pull> {
        let stage = match self.state.as_str() {
            "MERGED" => Stage::Merged,
            "OPEN" if self.is_draft => Stage::Draft,
            "OPEN" => Stage::Ready,
            _ => return None,
        };
        let commit = self.commits.nodes.into_iter().next().map(|n| n.commit);
        let (review, checks) = commit.map_or((Review::Missing, Checks::None), |commit| {
            (
                commit
                    .status
                    .and_then(|s| s.context)
                    .map_or(Review::Missing, StatusContext::into_review),
                commit
                    .status_check_rollup
                    .map_or(Checks::None, Rollup::into_checks),
            )
        });
        Some(Pull {
            decisions: Pull::decisions_in(&self.body),
            url: self.url,
            stage,
            checks,
            review,
        })
    }
}

impl StatusContext {
    fn into_review(self) -> Review {
        let text = self.description.unwrap_or_default();
        match self.state.as_str() {
            "SUCCESS" => Review::Passed(text),
            "FAILURE" => Review::Blocked(text),
            "PENDING" | "EXPECTED" => Review::Running,
            _ => Review::Failed(text),
        }
    }
}

impl Rollup {
    /// Every check but TJ's own `review` status, combined.
    fn into_checks(self) -> Checks {
        let mut checks = Checks::None;
        for node in self.contexts.nodes.into_iter().flatten() {
            let this = match node {
                CheckNode::StatusContext { context, .. } if context == "review" => continue,
                CheckNode::StatusContext { state, .. } => match state.as_str() {
                    "SUCCESS" => Checks::Passed,
                    "PENDING" | "EXPECTED" => Checks::Running,
                    _ => Checks::Failed,
                },
                CheckNode::CheckRun { status, conclusion } => match conclusion.as_deref() {
                    _ if status != "COMPLETED" => Checks::Running,
                    Some("SUCCESS" | "SKIPPED" | "NEUTRAL") => Checks::Passed,
                    _ => Checks::Failed,
                },
            };
            checks = match (checks, this) {
                (Checks::Failed, _) | (_, Checks::Failed) => Checks::Failed,
                (Checks::Running, _) | (_, Checks::Running) => Checks::Running,
                _ => Checks::Passed,
            };
        }
        checks
    }
}

/// The issue a work branch is for: the number its last segment starts with, as in
/// `design/319-dashboard`. A pull request that only mentions an issue is not its work.
fn branch_item(branch: &str) -> Option<u64> {
    let name = branch.rsplit('/').next()?;
    let digits = name.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

impl Node {
    fn into_item(self) -> Item {
        match self {
            Node::Issue {
                url,
                state,
                timeline,
            } => {
                let number = url.rsplit('/').next().and_then(|n| n.parse().ok());
                let mut pulls: Vec<Pull> = Vec::new();
                for event in timeline.nodes.into_iter().flatten().rev() {
                    let (Event::CrossReferenced { source: linked }
                    | Event::Connected { subject: linked }) = event
                    else {
                        continue;
                    };
                    if let Linked::PullRequest(node) = linked
                        && number.is_some()
                        && branch_item(&node.head_ref_name) == number
                        && let Some(pull) = node.into_pull()
                        && !pulls.iter().any(|p| p.url == pull.url)
                    {
                        pulls.push(pull);
                    }
                }
                Item {
                    url,
                    closed: state == "CLOSED",
                    pulls,
                }
            }
            Node::PullRequest(node) => {
                let url = node.url.clone();
                let closed = node.state != "OPEN";
                Item {
                    url,
                    closed,
                    pulls: node.into_pull().into_iter().collect(),
                }
            }
        }
    }
}

/// Read these issues or pull requests of `owner/name`, by number. A number GitHub doesn't know
/// is left out.
pub fn items(owner: &str, name: &str, numbers: &[u64]) -> Result<HashMap<u64, Item>, ReadError> {
    if numbers.is_empty() {
        return Ok(HashMap::new());
    }
    let output = Command::new("gh")
        .args(["api", "graphql", "-f"])
        .arg(format!("query={}", query(numbers)))
        .args([
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
        ])
        .output()
        .map_err(ReadError::Run)?;
    // GraphQL reports a number it doesn't know as an error beside the others' data, with a
    // failing exit status, so the data is read whatever the status.
    let envelope: Envelope = match serde_json::from_slice(&output.stdout) {
        Ok(envelope) => envelope,
        Err(_) if !output.status.success() => {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(ReadError::Rejected(message));
        }
        Err(error) => return Err(ReadError::Response(error)),
    };
    // With no data at all, GitHub rejected the whole query rather than one number in it.
    let Some(data) = envelope.data else {
        let messages: Vec<String> = envelope.errors.into_iter().map(|e| e.message).collect();
        return Err(ReadError::Rejected(messages.join("; ")));
    };
    let nodes = data.repository.unwrap_or_default();
    Ok(nodes
        .into_iter()
        .filter_map(|(alias, node)| {
            let number = alias.strip_prefix('n')?.parse().ok()?;
            Some((number, node?.into_item()))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_lists_the_open_and_merged_pulls_from_its_branches_newest_first_once_each() {
        let answer = serde_json::json!({"data": {"repository": {"n7": {
            "__typename": "Issue", "url": "https://github.com/o/r/issues/7", "state": "OPEN",
            "timelineItems": {"nodes": [
                {"__typename": "CrossReferencedEvent", "source": {"__typename": "PullRequest",
                    "url": "https://github.com/o/r/pull/8", "headRefName": "fix/7-a", "state": "MERGED", "isDraft": false,
                    "body": "", "commits": {"nodes": []}}},
                {"__typename": "CrossReferencedEvent", "source": {"__typename": "Issue"}},
                {"__typename": "CrossReferencedEvent", "source": {"__typename": "PullRequest",
                    "url": "https://github.com/o/r/pull/11", "headRefName": "design/70-other",
                    "state": "OPEN", "isDraft": true, "body": "", "commits": {"nodes": []}}},
                {"__typename": "CrossReferencedEvent", "source": {"__typename": "PullRequest",
                    "url": "https://github.com/o/r/pull/9", "headRefName": "design/7-b", "state": "OPEN", "isDraft": true,
                    "body": "## For Tommy to decide\n- a\n",
                    "commits": {"nodes": [{"commit": {
                        "status": {"context": {"state": "FAILURE", "description": "1 blocking"}},
                        "statusCheckRollup": {"contexts": {"nodes": [
                            {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "SUCCESS"},
                            {"__typename": "StatusContext", "context": "review", "state": "FAILURE"},
                            {"__typename": "CheckRun", "status": "IN_PROGRESS", "conclusion": null}
                        ]}}}}]}}},
                {"__typename": "CrossReferencedEvent", "source": {"__typename": "PullRequest",
                    "url": "https://github.com/o/r/pull/10", "headRefName": "fix/7-c", "state": "CLOSED", "isDraft": false,
                    "body": "", "commits": {"nodes": []}}},
                {"__typename": "ConnectedEvent", "subject": {"__typename": "PullRequest",
                    "url": "https://github.com/o/r/pull/8", "headRefName": "fix/7-a", "state": "MERGED", "isDraft": false,
                    "body": "", "commits": {"nodes": []}}}
            ]}}, "n99": null}}});
        let envelope: Envelope = serde_json::from_value(answer).unwrap();
        let mut nodes = envelope.data.unwrap().repository.unwrap();
        assert!(nodes.remove("n99").unwrap().is_none());
        let item = nodes.remove("n7").unwrap().unwrap().into_item();
        assert!(!item.closed);
        let urls: Vec<&str> = item.pulls.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/o/r/pull/8",
                "https://github.com/o/r/pull/9"
            ]
        );
        let open = &item.pulls[1];
        assert_eq!(open.stage, Stage::Draft);
        assert_eq!(open.checks, Checks::Running);
        assert_eq!(open.review, Review::Blocked("1 blocking".to_owned()));
        assert_eq!(open.decisions, 1);
    }
}
