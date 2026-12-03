//! One GraphQL request through the GitHub CLI per look: the pull requests of each watched branch,
//! each recorded pull request, each linked issue's state and the pull requests that carry each
//! commit not yet known merged.

use std::{collections::HashMap, fmt::Write as _, num::NonZeroU32, path::Path, process::Command};

use serde::Deserialize;
use serde_json::Value;

use crate::domain::forge::{
    Oid, Repository, RepositoryId,
    ports::{Answer, Hosted, Observed, PullState, Pulls, PullsError, Question},
};

/// The fields read of every pull request.
const PULL: &str = "fragment pull on PullRequest{number state headRefName headRefOid \
                    headRepository{id} baseRefOid mergeCommit{oid}}";

/// The most pull requests read for one branch or one commit.
const PAGE: u32 = 20;

/// The GitHub CLI, signed in as you.
#[derive(Debug, Clone, Copy, Default)]
pub struct Forge;

/// Run `gh` with `arguments` in `folder`, and read what it printed.
fn gh(folder: Option<&Path>, arguments: &[String]) -> Result<Vec<u8>, PullsError> {
    let mut command = Command::new("gh");
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let output = command
        .args(arguments)
        .env_remove("GH_REPO")
        .output()
        .map_err(|e| PullsError::Unavailable(format!("could not run the GitHub CLI: {e}")))?;
    match output.status.code() {
        Some(0) => Ok(output.stdout),
        // The CLI exits with 4 when authentication is required.
        Some(4) => Err(PullsError::SignedOut),
        _ => Err(PullsError::Unavailable(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    id: String,
    name_with_owner: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u32,
    state: NodeState,
    head_ref_name: String,
    head_ref_oid: String,
    head_repository: Option<Id>,
    base_ref_oid: String,
    merge_commit: Option<Commit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum NodeState {
    Open,
    Closed,
    Merged,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Commit {
    oid: String,
}

#[derive(Deserialize)]
struct Nodes {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Associated {
    associated_pull_requests: Nodes,
}

#[derive(Deserialize)]
struct Issue {
    state: String,
}

#[derive(Deserialize)]
struct Reply {
    data: Option<Data>,
    errors: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Deserialize)]
struct Data {
    repository: Option<HashMap<String, Value>>,
}

fn malformed(error: &dyn std::fmt::Display) -> PullsError {
    PullsError::Malformed(error.to_string())
}

impl TryFrom<Node> for Observed {
    type Error = PullsError;

    fn try_from(node: Node) -> Result<Self, Self::Error> {
        let oid = |text: &str| Oid::parse(text).map_err(|e| malformed(&e));
        let state = match node.state {
            NodeState::Open => PullState::Open,
            NodeState::Closed => PullState::Closed,
            NodeState::Merged => PullState::Merged(oid(&node
                .merge_commit
                .ok_or_else(|| malformed(&"a merged pull request has no merge commit"))?
                .oid)?),
        };
        Ok(Self {
            number: NonZeroU32::new(node.number).ok_or_else(|| malformed(&"pull request 0"))?,
            state,
            head: oid(&node.head_ref_oid)?,
            branch: node.head_ref_name,
            origin: node
                .head_repository
                .map(|r| RepositoryId::parse(&r.id).map_err(|e| malformed(&e)))
                .transpose()?,
            base: oid(&node.base_ref_oid)?,
        })
    }
}

/// The GraphQL query for `question`, with an alias for each thing asked: `b<n>` for a branch,
/// `p<n>` for a number, `i<n>` for an issue and `c<n>` for a commit. Branch names and commits
/// are passed as variables, never written into the query.
fn query(question: &Question) -> String {
    let mut variables = String::from("$owner:String!,$name:String!");
    let mut fields = String::new();
    for n in 0..question.branches.len() {
        let _ = write!(variables, ",$b{n}:String!");
        let _ = write!(
            fields,
            " b{n}:pullRequests(headRefName:$b{n},first:{PAGE},states:[OPEN,CLOSED,MERGED]){{nodes{{...pull}}}}"
        );
    }
    for (n, number) in question.numbers.iter().enumerate() {
        let _ = write!(fields, " p{n}:pullRequest(number:{number}){{...pull}}");
    }
    for (n, number) in question.issues.iter().enumerate() {
        let _ = write!(fields, " i{n}:issue(number:{number}){{state}}");
    }
    for n in 0..question.commits.len() {
        let _ = write!(variables, ",$c{n}:GitObjectID!");
        let _ = write!(
            fields,
            " c{n}:object(oid:$c{n}){{...on Commit{{associatedPullRequests(first:{PAGE}){{nodes{{...pull}}}}}}}}"
        );
    }
    format!("query({variables}){{repository(owner:$owner,name:$name){{{fields}}}}} {PULL}")
}

/// Read GitHub's reply to the query for `question`.
fn answer(question: &Question, printed: &[u8]) -> Result<Answer, PullsError> {
    let reply: Reply = serde_json::from_slice(printed).map_err(|e| malformed(&e))?;
    if reply.errors.is_some_and(|errors| !errors.is_empty()) {
        return Err(malformed(&"GitHub reported errors"));
    }
    let mut fields = reply
        .data
        .and_then(|d| d.repository)
        .ok_or_else(|| malformed(&"no repository"))?;
    let mut take = |alias: String| fields.remove(&alias).unwrap_or(Value::Null);
    let mut answer = Answer::default();
    for (n, branch) in question.branches.iter().enumerate() {
        let nodes: Nodes =
            serde_json::from_value(take(format!("b{n}"))).map_err(|e| malformed(&e))?;
        let pulls = nodes
            .nodes
            .into_iter()
            .map(Observed::try_from)
            .collect::<Result<_, _>>()?;
        answer.branches.insert(branch.clone(), pulls);
    }
    for (n, number) in question.numbers.iter().enumerate() {
        let node: Option<Node> =
            serde_json::from_value(take(format!("p{n}"))).map_err(|e| malformed(&e))?;
        if let Some(node) = node {
            answer.numbers.insert(*number, node.try_into()?);
        }
    }
    for (n, number) in question.issues.iter().enumerate() {
        let issue: Option<Issue> =
            serde_json::from_value(take(format!("i{n}"))).map_err(|e| malformed(&e))?;
        if let Some(issue) = issue {
            answer.issues.insert(*number, issue.state == "OPEN");
        }
    }
    for (n, commit) in question.commits.iter().enumerate() {
        // A commit GitHub has never seen is null, and no merged pull request carries it.
        let found: Option<Associated> =
            serde_json::from_value(take(format!("c{n}"))).map_err(|e| malformed(&e))?;
        let pulls = match found {
            Some(found) => found
                .associated_pull_requests
                .nodes
                .into_iter()
                .map(Observed::try_from)
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        answer.commits.insert(commit.clone(), pulls);
    }
    Ok(answer)
}

impl Pulls for Forge {
    fn identify(&self, checkout: &Path) -> Result<Hosted, PullsError> {
        let printed = gh(
            Some(checkout),
            &[
                "repo".into(),
                "view".into(),
                "--json".into(),
                "id,nameWithOwner".into(),
            ],
        )?;
        let view: View = serde_json::from_slice(&printed).map_err(|e| malformed(&e))?;
        Ok(Hosted {
            id: RepositoryId::parse(&view.id).map_err(|e| malformed(&e))?,
            name: Repository::parse(&view.name_with_owner).map_err(|e| malformed(&e))?,
        })
    }

    fn ask(&self, repository: &Repository, question: &Question) -> Result<Answer, PullsError> {
        let mut arguments: Vec<String> = vec![
            "api".into(),
            "--hostname".into(),
            "github.com".into(),
            "graphql".into(),
            "-f".into(),
            format!("query={}", query(question)),
            "-f".into(),
            format!("owner={}", repository.owner()),
            "-f".into(),
            format!("name={}", repository.name()),
        ];
        for (n, branch) in question.branches.iter().enumerate() {
            arguments.extend(["-f".into(), format!("b{n}={branch}")]);
        }
        for (n, commit) in question.commits.iter().enumerate() {
            arguments.extend(["-f".into(), format!("c{n}={commit}")]);
        }
        answer(question, &gh(None, &arguments)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pull(number: u32, state: &str) -> Value {
        json!({"number": number, "state": state, "headRefName": "feature/x",
            "headRefOid": "a".repeat(40), "headRepository": {"id": "R_1"},
            "baseRefOid": "b".repeat(40),
            "mergeCommit": (state == "MERGED").then(|| json!({"oid": "c".repeat(40)}))})
    }

    #[test]
    fn one_query_asks_every_branch_number_issue_and_commit_by_alias() {
        let question = Question {
            branches: vec!["feature/x".into()],
            numbers: vec![NonZeroU32::new(7).unwrap()],
            issues: vec![NonZeroU32::new(9).unwrap()],
            commits: vec![Oid::parse(&"d".repeat(40)).unwrap()],
        };
        let text = query(&question);
        for alias in [
            "b0:pullRequests(headRefName:$b0",
            "p0:pullRequest(number:7)",
            "i0:issue(number:9)",
            "c0:object(oid:$c0)",
        ] {
            assert!(text.contains(alias), "{text}");
        }
        assert!(
            !text.contains("feature/x"),
            "branch names are variables: {text}"
        );
        let reply = json!({"data": {"repository": {
            "b0": {"nodes": [pull(7, "MERGED")]},
            "p0": pull(7, "MERGED"),
            "i0": {"state": "CLOSED"},
            "c0": null,
        }}});
        let answer = answer(&question, reply.to_string().as_bytes()).unwrap();
        assert_eq!(answer.branches["feature/x"].len(), 1);
        assert!(matches!(
            answer.numbers[&question.numbers[0]].state,
            PullState::Merged(_)
        ));
        assert!(!answer.issues[&question.issues[0]]);
        assert_eq!(answer.commits[&question.commits[0]], Vec::new());
    }

    #[test]
    fn an_answer_with_errors_decides_nothing() {
        let question = Question::default();
        let reply = json!({"data": {"repository": {}}, "errors": [{"message": "x"}]});
        assert!(matches!(
            answer(&question, reply.to_string().as_bytes()),
            Err(PullsError::Malformed(_))
        ));
    }
}
