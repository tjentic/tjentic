//! GraphQL requests through the GitHub CLI, as few as GitHub's limits allow, per look: the pull
//! requests of each watched branch, each recorded pull request, each linked issue's state and
//! the pull requests that carry each commit not yet known merged.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    io::{self, Write as _},
    num::NonZeroU32,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    thread,
};

use chrono::{DateTime, Utc};
use easy_ext::ext;
use serde::Deserialize;
use serde_json::Value;

use crate::{
    child::Group,
    domain::forge::{
        Oid, Repository, RepositoryId, State,
        ports::{Answer, Hosted, Observed, Pulls, PullsError, Question},
    },
    worktree::{NETWORK_TIMEOUT, REPOSITORY_VARIABLES},
};

/// The fields read of every pull request.
const PULL: &str = "fragment pull on PullRequest{number state headRefName headRefOid \
                    headRepository{id} baseRepository{id} baseRefOid mergeCommit{oid} mergedAt}";

/// The most pull requests GitHub lists for one branch or one commit in one answer, newest first.
/// A list with more is cut short, and the answer says so.
const PAGE: &str = "first:100,orderBy:{field:CREATED_AT,direction:DESC}";

/// The most things one request asks about. Each list of up to 100 pull requests counts toward
/// GitHub's limit on the nodes one query may request, which this keeps well within.
const ALIASES: usize = 50;

/// The GitHub CLI, signed in as you. A call is killed with what it started once its stop flag
/// is set.
#[derive(Debug, Clone, Default)]
pub struct Forge {
    stop: Arc<AtomicBool>,
}

/// What `gh` printed, and whether it exited with success.
struct Printed {
    succeeded: bool,
    stdout: Vec<u8>,
    stderr: String,
}

impl Forge {
    /// The GitHub CLI, its calls killed once `stop` is set, as by Ctrl-C.
    pub fn stopped_by(stop: Arc<AtomicBool>) -> Self {
        Self { stop }
    }

    /// Run `gh` with `arguments` in `folder`, writing `input` to it, killed with what it
    /// started if it hasn't answered within [`NETWORK_TIMEOUT`] or once the stop flag is set.
    /// It runs without the variables that point Git, or the CLI, at another repository, so
    /// `folder` alone decides which repository it is.
    fn gh(
        &self,
        folder: Option<&Path>,
        arguments: &[String],
        input: &str,
    ) -> Result<Printed, PullsError> {
        let mut command = Command::new("gh");
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        for variable in REPOSITORY_VARIABLES.iter().chain(&["GH_REPO"]) {
            command.env_remove(variable);
        }
        command
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = Group::new(command)
            .spawn()
            .map_err(|e| PullsError::Run(e.into()))?;
        // Written apart, so a CLI that stops reading never holds the deadline off. One that
        // exits first, as when signed out, is told by its status.
        let writing = child.stdin().map(|mut stdin| {
            let input = input.as_bytes().to_vec();
            thread::spawn(move || stdin.write_all(&input))
        });
        let output = child
            .output_until(NETWORK_TIMEOUT, &self.stop)
            .map_err(|e| PullsError::Run(e.into()))?
            .ok_or(PullsError::Timeout {
                minutes: NETWORK_TIMEOUT.as_secs() / 60,
            })?;
        // The CLI exits with 4 when authentication is required.
        if output.status.code() == Some(4) {
            return Err(PullsError::SignedOut);
        }
        let written = writing.map_or(Ok(()), |writing| {
            writing
                .join()
                .unwrap_or_else(|_| Err(io::ErrorKind::BrokenPipe.into()))
        });
        if let Err(error) = written
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(PullsError::Run(error.into()));
        }
        Ok(Printed {
            succeeded: output.status.success(),
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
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
    base_repository: Option<Id>,
    base_ref_oid: String,
    merge_commit: Option<Commit>,
    merged_at: Option<DateTime<Utc>>,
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
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Nodes {
    page_info: PageInfo,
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

/// The default branch, as GitHub names it.
#[derive(Deserialize)]
struct DefaultRef {
    target: Option<Target>,
}

/// The object a branch names.
#[derive(Deserialize)]
struct Target {
    oid: String,
}

#[derive(Deserialize)]
struct Reply {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<Problem>,
}

/// One error GitHub reported, with the field it is about.
#[derive(Deserialize)]
struct Problem {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    path: Vec<Value>,
    message: String,
}

impl Problem {
    /// The alias of a pull request or issue asked by number that GitHub has no record of, as
    /// it reports one: `NOT_FOUND` at that field, beside the rest of the answer.
    fn absent(&self) -> Option<&str> {
        let [repository, alias] = self.path.as_slice() else {
            return None;
        };
        let alias = alias.as_str()?;
        (self.kind.as_deref() == Some("NOT_FOUND")
            && repository.as_str() == Some("repository")
            && (alias.starts_with('p') || alias.starts_with('i')))
        .then_some(alias)
    }
}

/// The query for the ID of each of `repositories`, as `r<n>`. GitHub resolves a name a
/// repository had before a rename to the repository.
fn identities(repositories: &[Repository]) -> String {
    let mut query = String::from("query{");
    for (n, repository) in repositories.iter().enumerate() {
        // Their parts are ASCII letters, digits, `-`, `_` and `.`, which need no escaping.
        let _ = write!(
            query,
            r#" r{n}:repository(owner:"{}",name:"{}"){{id}}"#,
            repository.owner(),
            repository.name()
        );
    }
    query.push('}');
    query
}

/// The ID GitHub gave each of `count` repositories [`identities`] asked about, `None` for one
/// it has no record of.
fn identified(count: usize, printed: &Printed) -> Result<Vec<Option<RepositoryId>>, PullsError> {
    #[derive(Deserialize)]
    struct Identities {
        data: Option<HashMap<String, Option<Id>>>,
        #[serde(default)]
        errors: Vec<Problem>,
    }
    let reply: Identities = match serde_json::from_slice(&printed.stdout) {
        Ok(reply) => reply,
        Err(_) if !printed.succeeded => {
            return Err(PullsError::Unavailable(printed.stderr.clone()));
        }
        Err(e) => return Err(malformed(&e)),
    };
    if !printed.succeeded && reply.errors.is_empty() {
        return Err(PullsError::Unavailable(printed.stderr.clone()));
    }
    // A name GitHub has no record of, or won't show, as for an organisation the sign-in isn't
    // authorised for, is an error at its own field, beside the rest: not this repository.
    // Only an error at no name's field fails the answer.
    if let Some(other) = reply.errors.iter().find(|e| {
        !matches!(e.path.as_slice(), [alias] if alias.as_str().is_some_and(|a| a.starts_with('r')))
    }) {
        return Err(malformed(&other.message));
    }
    let mut data = reply.data.ok_or_else(|| malformed(&"no data"))?;
    (0..count)
        .map(|n| {
            data.remove(&format!("r{n}"))
                .flatten()
                .map(|found| RepositoryId::parse(&found.id).map_err(|e| malformed(&e)))
                .transpose()
        })
        .collect()
}

#[derive(Deserialize)]
struct Data {
    repository: Option<HashMap<String, Value>>,
}

fn malformed(error: &dyn std::fmt::Display) -> PullsError {
    PullsError::Malformed(error.to_string())
}

impl Node {
    /// The pull request, if it would merge into `repository`.
    fn observed(self, repository: &RepositoryId) -> Result<Option<Observed>, PullsError> {
        let base = self
            .base_repository
            .map(|r| RepositoryId::parse(&r.id).map_err(|e| malformed(&e)))
            .transpose()?;
        if base.as_ref() != Some(repository) {
            return Ok(None);
        }
        let oid = |text: &str| Oid::parse(text).map_err(|e| malformed(&e));
        let state = match self.state {
            NodeState::Open => State::Open,
            NodeState::Closed => State::Closed,
            NodeState::Merged => State::Merged {
                commit: oid(&self
                    .merge_commit
                    .ok_or_else(|| malformed(&"a merged pull request has no merge commit"))?
                    .oid)?,
                at: self
                    .merged_at
                    .ok_or_else(|| malformed(&"a merged pull request has no merge time"))?,
            },
        };
        Ok(Some(Observed {
            repository: repository.clone(),
            number: NonZeroU32::new(self.number).ok_or_else(|| malformed(&"pull request 0"))?,
            state,
            head: oid(&self.head_ref_oid)?,
            branch: self.head_ref_name,
            origin: self
                .head_repository
                .map(|r| RepositoryId::parse(&r.id).map_err(|e| malformed(&e)))
                .transpose()?,
            base: oid(&self.base_ref_oid)?,
        }))
    }
}

impl Nodes {
    /// The pull requests listed into `repository`, and whether the list was cut short.
    fn listed(self, repository: &RepositoryId) -> Result<(Vec<Observed>, bool), PullsError> {
        let mut pulls = Vec::new();
        for node in self.nodes {
            pulls.extend(node.observed(repository)?);
        }
        Ok((pulls, self.page_info.has_next_page))
    }
}

/// Questions as GraphQL asks them.
#[ext(QuestionExt)]
impl Question {
    /// The GraphQL query for `question`, with an alias for each thing asked: `b<n>` for a branch,
    /// `p<n>` for a number, `i<n>` for an issue and `c<n>` for a commit. Branch names and commits
    /// are passed as variables, never written into the query. The pull request fragment is defined
    /// only when a field uses it, since GitHub refuses a query with a fragment it doesn't use.
    fn query(&self) -> String {
        let mut variables = String::from("$owner:String!,$name:String!");
        let mut fields = String::new();
        for n in 0..self.branches.len() {
            let _ = write!(variables, ",$b{n}:String!");
            let _ = write!(
                fields,
                " b{n}:pullRequests(headRefName:$b{n},{PAGE},states:[OPEN,CLOSED,MERGED])\
                 {{pageInfo{{hasNextPage}} nodes{{...pull}}}}"
            );
        }
        for (n, number) in self.numbers.iter().enumerate() {
            let _ = write!(fields, " p{n}:pullRequest(number:{number}){{...pull}}");
        }
        for (n, number) in self.issues.iter().enumerate() {
            let _ = write!(fields, " i{n}:issue(number:{number}){{state}}");
        }
        if self.default_head {
            fields.push_str(" d:defaultBranchRef{target{oid}}");
        }
        for n in 0..self.commits.len() {
            let _ = write!(variables, ",$c{n}:GitObjectID!");
            let _ = write!(
                fields,
                " c{n}:object(oid:$c{n}){{...on Commit{{associatedPullRequests({PAGE})\
                 {{pageInfo{{hasNextPage}} nodes{{...pull}}}}}}}}"
            );
        }
        let uses_pull =
            !(self.branches.is_empty() && self.numbers.is_empty() && self.commits.is_empty());
        let fragment = if uses_pull { PULL } else { "" };
        format!("query({variables}){{repository(owner:$owner,name:$name){{{fields}}}}} {fragment}")
    }

    /// Read GitHub's reply to the query for `question` about `repository`. A field GitHub reports
    /// `NOT_FOUND`, a pull request or issue it has no record of, is left out; any other error, or
    /// a failed command that printed no such answer, decides nothing.
    fn answer(&self, repository: &RepositoryId, printed: &Printed) -> Result<Answer, PullsError> {
        let reply: Reply = match serde_json::from_slice(&printed.stdout) {
            Ok(reply) => reply,
            Err(_) if !printed.succeeded => {
                return Err(PullsError::Unavailable(printed.stderr.clone()));
            }
            Err(e) => return Err(malformed(&e)),
        };
        if !printed.succeeded && reply.errors.is_empty() {
            return Err(PullsError::Unavailable(printed.stderr.clone()));
        }
        let mut absent = HashSet::new();
        for error in &reply.errors {
            match error.absent() {
                Some(alias) => absent.insert(alias.to_owned()),
                None => return Err(malformed(&error.message)),
            };
        }
        let mut fields = reply
            .data
            .and_then(|d| d.repository)
            .ok_or_else(|| malformed(&"no repository"))?;
        let mut take = |alias: String| fields.remove(&alias).unwrap_or(Value::Null);
        let mut answer = Answer::default();
        for (n, branch) in self.branches.iter().enumerate() {
            let nodes: Nodes =
                serde_json::from_value(take(format!("b{n}"))).map_err(|e| malformed(&e))?;
            let (pulls, cut) = nodes.listed(repository)?;
            if cut {
                answer.cut_branches.push(branch.clone());
            }
            answer.branches.insert(branch.clone(), pulls);
        }
        for (n, number) in self.numbers.iter().enumerate() {
            let node: Option<Node> =
                serde_json::from_value(take(format!("p{n}"))).map_err(|e| malformed(&e))?;
            if let Some(pull) = node
                .map(|node| node.observed(repository))
                .transpose()?
                .flatten()
            {
                answer.numbers.insert(*number, pull);
            }
        }
        for (n, number) in self.issues.iter().enumerate() {
            let issue: Option<Issue> =
                serde_json::from_value(take(format!("i{n}"))).map_err(|e| malformed(&e))?;
            if let Some(issue) = issue {
                answer.issues.insert(*number, issue.state == "OPEN");
            }
        }
        for (n, commit) in self.commits.iter().enumerate() {
            // A commit GitHub has never seen is null, and no merged pull request carries it.
            let found: Option<Associated> =
                serde_json::from_value(take(format!("c{n}"))).map_err(|e| malformed(&e))?;
            let pulls = match found {
                Some(found) => {
                    let (pulls, cut) = found.associated_pull_requests.listed(repository)?;
                    if cut {
                        answer.cut_commits.push(commit.clone());
                    }
                    pulls
                }
                None => Vec::new(),
            };
            answer.commits.insert(commit.clone(), pulls);
        }
        if self.default_head {
            let named: Option<DefaultRef> =
                serde_json::from_value(take("d".to_owned())).map_err(|e| malformed(&e))?;
            answer.default_head = named
                .and_then(|named| named.target)
                .map(|target| Oid::parse(&target.oid).map_err(|e| malformed(&e)))
                .transpose()?;
        }
        Ok(answer)
    }
}

impl Pulls for Forge {
    fn identify(&self, checkout: &Path) -> Result<Hosted, PullsError> {
        let printed = self.gh(
            Some(checkout),
            &[
                "repo".into(),
                "view".into(),
                "--json".into(),
                "id,nameWithOwner".into(),
            ],
            "",
        )?;
        if !printed.succeeded {
            return Err(PullsError::Unavailable(printed.stderr));
        }
        let view: View = serde_json::from_slice(&printed.stdout).map_err(|e| malformed(&e))?;
        Ok(Hosted {
            id: RepositoryId::parse(&view.id).map_err(|e| malformed(&e))?,
            name: Repository::parse(&view.name_with_owner).map_err(|e| malformed(&e))?,
        })
    }

    fn known_as(
        &self,
        repository: &Hosted,
        others: &[Repository],
    ) -> Result<Vec<Repository>, PullsError> {
        let mut known = Vec::new();
        for part in others.chunks(ALIASES) {
            let arguments: Vec<String> = vec![
                "api".into(),
                "--hostname".into(),
                "github.com".into(),
                "graphql".into(),
                "-F".into(),
                "query=@-".into(),
            ];
            let printed = self.gh(None, &arguments, &identities(part))?;
            let ids = identified(part.len(), &printed)?;
            known.extend(
                part.iter()
                    .zip(ids)
                    .filter(|(_, id)| id.as_ref() == Some(&repository.id))
                    .map(|(other, _)| other.clone()),
            );
        }
        Ok(known)
    }

    fn ask(&self, repository: &Hosted, question: &Question) -> Result<Answer, PullsError> {
        let mut whole = Answer::default();
        for part in question.parts(ALIASES) {
            // The query goes on standard input, so its size never meets a command-line limit.
            let mut arguments: Vec<String> = vec![
                "api".into(),
                "--hostname".into(),
                "github.com".into(),
                "graphql".into(),
                "-F".into(),
                "query=@-".into(),
                "-f".into(),
                format!("owner={}", repository.name.owner()),
                "-f".into(),
                format!("name={}", repository.name.name()),
            ];
            for (n, branch) in part.branches.iter().enumerate() {
                arguments.extend(["-f".into(), format!("b{n}={branch}")]);
            }
            for (n, commit) in part.commits.iter().enumerate() {
                arguments.extend(["-f".into(), format!("c{n}={commit}")]);
            }
            let printed = self.gh(None, &arguments, &part.query())?;
            whole.absorb(part.answer(&repository.id, &printed)?);
        }
        Ok(whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HERE: &str = "R_1";

    fn pull(number: u32, state: &str, base: &str) -> Value {
        json!({"number": number, "state": state, "headRefName": "feature/x",
            "headRefOid": "a".repeat(40), "headRepository": {"id": "R_1"},
            "baseRepository": {"id": base}, "baseRefOid": "b".repeat(40),
            "mergeCommit": (state == "MERGED").then(|| json!({"oid": "c".repeat(40)})),
            "mergedAt": (state == "MERGED").then_some("2026-12-03T12:00:00Z")})
    }

    fn page(nodes: &[Value], more: bool) -> Value {
        json!({"pageInfo": {"hasNextPage": more}, "nodes": nodes})
    }

    fn printed(reply: &Value, succeeded: bool) -> Printed {
        Printed {
            succeeded,
            stdout: reply.to_string().into_bytes(),
            stderr: "gh: failed".to_owned(),
        }
    }

    fn here() -> RepositoryId {
        RepositoryId::parse(HERE).unwrap()
    }

    #[test]
    fn a_name_github_resolves_to_a_repository_gives_its_id_and_one_it_cant_or_wont_gives_none() {
        let names = [
            Repository::parse("paper/old-widget").unwrap(),
            Repository::parse("paper/gone").unwrap(),
        ];
        assert_eq!(
            identities(&names),
            r#"query{ r0:repository(owner:"paper",name:"old-widget"){id} r1:repository(owner:"paper",name:"gone"){id}}"#
        );
        let reply = json!({
            "data": {"r0": {"id": HERE}, "r1": null},
            "errors": [{"type": "NOT_FOUND", "path": ["r1"], "message": "Could not resolve"}],
        });
        let ids = identified(2, &printed(&reply, false)).unwrap();
        assert_eq!(ids, [Some(here()), None]);
        let refused = json!({
            "data": {"r0": null, "r1": {"id": HERE}},
            "errors": [{"type": "FORBIDDEN", "path": ["r0"], "message": "SAML"}],
        });
        assert_eq!(
            identified(2, &printed(&refused, false)).unwrap(),
            [None, Some(here())]
        );
        let whole = json!({"errors": [{"type": "RATE_LIMITED", "message": "slow down"}]});
        assert!(identified(1, &printed(&whole, false)).is_err());
    }

    #[test]
    fn one_query_asks_every_branch_number_issue_and_commit_by_alias() {
        let question = Question {
            branches: vec!["feature/x".into()],
            numbers: vec![NonZeroU32::new(7).unwrap()],
            issues: vec![NonZeroU32::new(9).unwrap()],
            commits: vec![Oid::parse(&"d".repeat(40)).unwrap()],
            default_head: true,
        };
        let text = question.query();
        for alias in [
            "d:defaultBranchRef{target{oid}}",
            "b0:pullRequests(headRefName:$b0,first:100,orderBy:{field:CREATED_AT,direction:DESC}",
            "p0:pullRequest(number:7)",
            "i0:issue(number:9)",
            "c0:object(oid:$c0)",
            "associatedPullRequests(first:100,orderBy:{field:CREATED_AT,direction:DESC})",
            "fragment pull on PullRequest",
        ] {
            assert!(text.contains(alias), "{text}");
        }
        assert!(
            !text.contains("feature/x"),
            "branch names are variables: {text}"
        );
        let reply = json!({"data": {"repository": {
            "b0": page(&[pull(7, "MERGED", HERE)], false),
            "p0": pull(7, "MERGED", HERE),
            "i0": {"state": "CLOSED"},
            "c0": null,
            "d": {"target": {"oid": "e".repeat(40)}},
        }}});
        let answer = question.answer(&here(), &printed(&reply, true)).unwrap();
        assert_eq!(
            answer.default_head,
            Some(Oid::parse(&"e".repeat(40)).unwrap())
        );
        assert_eq!(answer.branches["feature/x"].len(), 1);
        assert!(matches!(
            answer.numbers[&question.numbers[0]].state,
            State::Merged { .. }
        ));
        assert!(!answer.issues[&question.issues[0]]);
        assert_eq!(answer.commits[&question.commits[0]], Vec::new());
        assert!(answer.cut_branches.is_empty() && answer.cut_commits.is_empty());
    }

    #[test]
    fn a_query_about_issues_alone_defines_no_fragment() {
        let question = Question {
            issues: vec![NonZeroU32::new(9).unwrap()],
            ..Question::default()
        };
        assert!(
            !question.query().contains("fragment"),
            "{}",
            question.query()
        );
    }

    #[test]
    fn an_answer_with_other_errors_decides_nothing() {
        let question = Question::default();
        let reply = json!({"data": {"repository": {}}, "errors": [{"message": "x"}]});
        assert!(matches!(
            question.answer(&here(), &printed(&reply, false)),
            Err(PullsError::Malformed(_))
        ));
        let refused = json!({"errors": [{"message": "Fragment pull was defined, but not used"}]});
        assert!(question.answer(&here(), &printed(&refused, false)).is_err());
    }

    #[test]
    fn a_number_github_has_no_record_of_is_absent_and_the_rest_is_read() {
        let question = Question {
            numbers: vec![NonZeroU32::new(7).unwrap()],
            issues: vec![NonZeroU32::new(8).unwrap(), NonZeroU32::new(9).unwrap()],
            ..Question::default()
        };
        let reply = json!({
            "data": {"repository": {"p0": null, "i0": null, "i1": {"state": "OPEN"}}},
            "errors": [
                {"type": "NOT_FOUND", "path": ["repository", "p0"], "message": "no pull request"},
                {"type": "NOT_FOUND", "path": ["repository", "i0"], "message": "no issue"},
            ],
        });
        let answer = question.answer(&here(), &printed(&reply, false)).unwrap();
        assert!(answer.numbers.is_empty());
        assert_eq!(answer.issues.len(), 1);
        assert!(answer.issues[&question.issues[1]]);
    }

    #[test]
    fn pull_requests_into_another_repository_are_left_out_and_cut_lists_are_named() {
        let commit = Oid::parse(&"d".repeat(40)).unwrap();
        let question = Question {
            branches: vec!["feature/x".into()],
            commits: vec![commit.clone()],
            ..Question::default()
        };
        let reply = json!({"data": {"repository": {
            "b0": page(&[pull(7, "OPEN", HERE), pull(812, "MERGED", "R_upstream")], true),
            "c0": {"associatedPullRequests": page(&[pull(812, "MERGED", "R_upstream")], true)},
        }}});
        let answer = question.answer(&here(), &printed(&reply, true)).unwrap();
        assert_eq!(answer.branches["feature/x"].len(), 1);
        assert_eq!(answer.commits[&commit], Vec::new());
        assert_eq!(answer.cut_branches, ["feature/x"]);
        assert_eq!(answer.cut_commits, [commit]);
    }
}
