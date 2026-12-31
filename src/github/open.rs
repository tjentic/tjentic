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
    forge::{Oid, OidError, PullRef, ReferenceError, Repository},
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

/// What `gh` says of a clone with no remote on github.com.
const ELSEWHERE: &str = "none of the git remotes";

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
    /// How many files it changes.
    pub(crate) changed: usize,
    /// The path of each file it changes, and the old path of each it moves, as far as they are
    /// read: [`Reader::finish`] reads the rest.
    pub(crate) files: Vec<String>,
    /// Whether that is every path.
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

    /// Every open pull request, oldest first, with the files one request shows of each.
    pub(crate) fn pulls(&self) -> Result<Vec<Pull>, ListError> {
        let pulls = self.all::<Returned>(PULLS)?;
        pulls.into_iter().map(Returned::pull).collect()
    }

    /// Every open issue, oldest first.
    pub(crate) fn issues(&self) -> Result<Vec<Issue>, ListError> {
        self.all(ISSUES)
    }

    /// The issue `number` of `repository`, open or not.
    pub(crate) fn issue(&self, repository: &Repository, number: u32) -> Result<Issue, ListError> {
        let (owner, name) = (repository.owner(), repository.name());
        let path = format!("repos/{owner}/{name}/issues/{number}");
        let issue: Single = self.read(&["--method", "GET", &path])?;
        Ok(Issue {
            number: issue.number,
            title: issue.title,
            url: issue.html_url,
            description: issue.body.unwrap_or_default(),
        })
    }

    /// The branches a pull request releases rather than one that work is stacked on: the default
    /// one and each protected one. Protection that covers the branch of every one of `pulls`
    /// covers ordinary work too, and says nothing.
    pub(crate) fn lasting(&self, pulls: &[Pull]) -> Result<BTreeSet<String>, ListError> {
        let hosted: Hosted = self.read(&["--method", "GET", "repos/{owner}/{repo}"])?;
        let branches: Vec<Branch> =
            self.listed("repos/{owner}/{repo}/branches", &["protected=true"])?;
        let mut lasting: BTreeSet<String> = branches.into_iter().map(|b| b.name).collect();
        let mut own = pulls.iter().filter(|pull| !pull.forked);
        if own.all(|pull| lasting.contains(&pull.branch)) {
            lasting.clear();
        }
        lasting.insert(hosted.default_branch);
        Ok(lasting)
    }

    /// Read the paths of `pull` that the list left out. It stays incomplete when they can't be
    /// read, or when GitHub lists only the first few thousand.
    pub(crate) fn finish(&self, pull: &mut Pull) {
        if pull.complete {
            return;
        }
        if let Ok(files) = self.files(pull.reference.number()) {
            pull.complete = files.len() >= pull.changed;
            let paths = files
                .into_iter()
                .flat_map(|file| [Some(file.filename), file.previous_filename]);
            pull.files = paths.flatten().collect();
        }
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
        let repository = &["-F", "owner={owner}", "-F", "repo={repo}"];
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
    files: Option<Page<File>>,
}

impl Returned {
    fn pull(self) -> Result<Pull, ListError> {
        // GraphQL doesn't say where a moved file was, and gives no files at all when it can't.
        let complete = self.files.as_ref().is_some_and(|files| {
            let moved = files.nodes.iter().any(|f| f.change_type == "RENAMED");
            !moved && !files.page_info.has_next_page
        });
        let files = self.files.into_iter().flat_map(|files| files.nodes);
        let closed = self.closing_issues_references.into_iter();
        Ok(Pull {
            reference: PullRef::parse(&self.url).map_err(ListError::Address)?,
            title: self.title,
            description: self.body,
            branch: self.head_ref_name,
            head: Oid::parse(&self.head_ref_oid).map_err(ListError::Head)?,
            base: self.base_ref_name,
            forked: self.is_cross_repository,
            closes: closed
                .flat_map(|closed| closed.nodes)
                .flatten()
                .map(|issue| issue.url)
                .collect(),
            changed: self.changed_files,
            files: files.map(|file| file.path).collect(),
            complete,
        })
    }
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
