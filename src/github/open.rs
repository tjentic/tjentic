//! What is open in the GitHub repository a clone belongs to: its pull requests, with the files
//! each changes, and its issues, with their text.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};
use thiserror::Error;

use super::{
    api::{Failure, RequestError, Stop, read_in},
    pages::{self, Page, PageError},
};
use crate::domain::{
    forge::{Oid, OidError, PullRef, ReferenceError},
    item::ports::Cause,
};

/// Each pull request with its first files.
const PULLS: &str = "query($owner:String!,$repo:String!,$after:String){repository(owner:$owner,name:$repo){page:pullRequests(states:OPEN,first:50,after:$after,orderBy:{field:CREATED_AT,direction:ASC}){nodes{url title body headRefName headRefOid baseRefName isCrossRepository changedFiles closingIssuesReferences(first:20){nodes{url}}files(first:100){nodes{path changeType}pageInfo{hasNextPage endCursor}}}pageInfo{hasNextPage endCursor}}}}";

/// Each issue with its text.
const ISSUES: &str = "query($owner:String!,$repo:String!,$after:String){repository(owner:$owner,name:$repo){page:issues(states:OPEN,first:100,after:$after,orderBy:{field:CREATED_AT,direction:ASC}){nodes{number title url body}pageInfo{hasNextPage endCursor}}}}";

/// The most entries REST lists on one page.
const PAGE: usize = 100;

/// How long one reader's requests take at most, together.
const WITHIN: Duration = Duration::from_secs(30);

/// What `gh` says of a clone with no remote on a GitHub host it knows.
const ELSEWHERE: &str = "known GitHub host";

/// An open pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pull {
    pub(crate) reference: PullRef,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) branch: String,
    pub(crate) head: Oid,
    /// The branch it merges into.
    pub(crate) base: String,
    /// Whether its branch is in a fork, where no other pull request can be based on it.
    pub(crate) forked: bool,
    /// The address of each issue it closes.
    pub(crate) closes: Vec<String>,
    /// The path of each file it changes, and the old path of each it moves.
    pub(crate) files: Vec<String>,
    /// Whether that is every file: GitHub lists only the first few thousand, and reading them
    /// can fail or take too long.
    pub(crate) complete: bool,
}

/// An open issue.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Issue {
    pub(crate) number: u32,
    pub(crate) title: String,
    pub(crate) url: String,
    #[serde(rename = "body")]
    pub(crate) description: String,
}

/// GitHub didn't list everything that is open.
#[derive(Debug, Error)]
pub(crate) enum ListError {
    /// The clone belongs to no repository on GitHub.
    #[error("the clone has no remote on GitHub")]
    Elsewhere,
    /// The GitHub CLI isn't installed or signed in, so it can't say whether the clone is on
    /// GitHub.
    #[error(transparent)]
    Unavailable(Cause),
    /// The list took too long.
    #[error("GitHub took more than {} seconds", WITHIN.as_secs())]
    Slow,
    /// A request failed.
    #[error(transparent)]
    Request(Cause),
    /// A reply held no page of the list.
    #[error(transparent)]
    Page(#[from] PageError),
    /// A pull request's head is no commit.
    #[error("GitHub gave a pull request's head in another form")]
    Head(#[source] OidError),
    /// A pull request's address is none.
    #[error("GitHub gave a pull request's address in another form")]
    Address(#[source] ReferenceError),
}

/// Reads what is open in the repository of a clone, for a limited time.
pub(crate) struct Reader<'a> {
    clone: &'a Path,
    stop: Option<&'a AtomicBool>,
    until: Instant,
}

impl<'a> Reader<'a> {
    /// A reader for the clone at `clone`, whose requests end once `stop` is set, or without one
    /// with the terminal's Ctrl-C.
    pub(crate) fn new(clone: &'a Path, stop: Option<&'a AtomicBool>) -> Self {
        Self {
            clone,
            stop,
            until: Instant::now() + WITHIN,
        }
    }

    /// Every open pull request, oldest first.
    pub(crate) fn pulls(&self) -> Result<Vec<Pull>, ListError> {
        let pulls = self.all::<Returned>(PULLS)?;
        pulls.into_iter().map(|pull| self.pull(pull)).collect()
    }

    /// Every open issue, oldest first.
    pub(crate) fn issues(&self) -> Result<Vec<Issue>, ListError> {
        self.all(ISSUES)
    }

    /// The issue `number`, open or not.
    pub(crate) fn issue(&self, number: u32) -> Result<Issue, ListError> {
        let path = format!("repos/{{owner}}/{{repo}}/issues/{number}");
        let issue: Single = self.read(&["--method", "GET", &path])?;
        Ok(Issue {
            number: issue.number,
            title: issue.title,
            url: issue.html_url,
            description: issue.body.unwrap_or_default(),
        })
    }

    /// The default branch and each protected one: a pull request from one of these releases it,
    /// and nothing is stacked on it.
    pub(crate) fn lasting(&self) -> Result<BTreeSet<String>, ListError> {
        let hosted: Hosted = self.read(&["--method", "GET", "repos/{owner}/{repo}"])?;
        let branches: Vec<Branch> =
            self.listed("repos/{owner}/{repo}/branches", &["protected=true"])?;
        let protected = branches.into_iter().map(|branch| branch.name);
        Ok(protected.chain([hosted.default_branch]).collect())
    }

    fn pull(&self, pull: Returned) -> Result<Pull, ListError> {
        let reference = PullRef::parse(&pull.url).map_err(ListError::Address)?;
        // GraphQL doesn't say where a moved file was.
        let moved = pull.files.nodes.iter().any(|f| f.change_type == "RENAMED");
        let partial = moved || pull.files.page_info.has_next_page;
        let mut files: Vec<String> = pull.files.nodes.into_iter().map(|f| f.path).collect();
        let mut complete = !partial;
        // One pull request whose files can't all be read hides none of the others.
        if partial && let Ok(changed) = self.files(reference.number()) {
            complete = changed.len() >= pull.changed_files;
            let paths = changed
                .into_iter()
                .flat_map(|file| [Some(file.filename), file.previous_filename]);
            files = paths.flatten().collect();
        }
        Ok(Pull {
            reference,
            title: pull.title,
            description: pull.body,
            branch: pull.head_ref_name,
            head: Oid::parse(&pull.head_ref_oid).map_err(ListError::Head)?,
            base: pull.base_ref_name,
            forked: pull.is_cross_repository,
            closes: pull
                .closing_issues_references
                .into_iter()
                .flat_map(|closed| closed.nodes)
                .flatten()
                .map(|issue| issue.url)
                .collect(),
            files,
            complete,
        })
    }

    /// Each file the pull request `number` changes that GitHub lists.
    fn files(&self, number: u32) -> Result<Vec<Changed>, ListError> {
        self.listed(
            &format!("repos/{{owner}}/{{repo}}/pulls/{number}/files"),
            &[],
        )
    }

    /// Every entry of the REST list at `path`, filtered by the fields in `query`.
    fn listed<T: DeserializeOwned>(&self, path: &str, query: &[&str]) -> Result<Vec<T>, ListError> {
        let size = format!("per_page={PAGE}");
        let mut entries = Vec::new();
        for page in 1.. {
            let page = format!("page={page}");
            let mut args = vec!["--method", "GET", path];
            for field in query.iter().copied().chain([size.as_str(), &page]) {
                args.extend(["-f", field]);
            }
            let listed: Vec<T> = self.read(&args)?;
            let last = listed.len() < PAGE;
            entries.extend(listed);
            if last {
                break;
            }
        }
        Ok(entries)
    }

    fn all<T: DeserializeOwned>(&self, query: &str) -> Result<Vec<T>, ListError> {
        // `gh` fills in the clone's own repository, only in an `-F` field.
        let repository = ["-F", "owner={owner}", "-F", "repo={repo}"];
        pages::all(query, repository, |args| self.read(args))
    }

    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, ListError> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ListError::Slow);
        }
        read_in(self.clone, args, Stop::from(self.stop), left).map_err(|error| match error {
            RequestError::Exchange(Failure::Failed(said)) if said.contains(ELSEWHERE) => {
                ListError::Elsewhere
            }
            RequestError::Exchange(Failure::Timeout(_)) => ListError::Slow,
            RequestError::Exchange(Failure::Start(_) | Failure::SignedOut(_)) => {
                ListError::Unavailable(error.into())
            }
            error => ListError::Request(error.into()),
        })
    }
}

/// An issue, as REST gives it.
#[derive(Deserialize)]
struct Single {
    number: u32,
    title: String,
    html_url: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct Hosted {
    default_branch: String,
}

#[derive(Deserialize)]
struct Branch {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Returned {
    url: String,
    title: String,
    body: String,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    is_cross_repository: bool,
    changed_files: usize,
    closing_issues_references: Option<Closed>,
    files: Page<File>,
}

/// The issues a pull request closes, with null for one this sign-in can't see.
#[derive(Deserialize)]
struct Closed {
    nodes: Vec<Option<Address>>,
}

#[derive(Deserialize)]
struct Address {
    url: String,
}

/// A changed file, as GraphQL lists it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    change_type: String,
}

/// A changed file, as REST lists it.
#[derive(Deserialize)]
struct Changed {
    filename: String,
    previous_filename: Option<String>,
}
