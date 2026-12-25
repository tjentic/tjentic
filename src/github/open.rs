//! What is open in the GitHub repository a clone belongs to: its pull requests, with the files
//! each changes, and its issues, with their text.

use std::{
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

/// The most files GitHub lists on one page.
const FILES: usize = 100;

/// How long one reader goes on sending requests.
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
    /// Whether that is every file: GitHub lists only the first few thousand.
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

    fn pull(&self, pull: Returned) -> Result<Pull, ListError> {
        let reference = PullRef::parse(&pull.url).map_err(ListError::Address)?;
        // GraphQL doesn't say where a moved file was.
        let moved = pull.files.nodes.iter().any(|f| f.change_type == "RENAMED");
        let (listed, files) = if moved || pull.files.page_info.has_next_page {
            let files = self.files(reference.number())?;
            let listed = files.len();
            let paths = files
                .into_iter()
                .flat_map(|file| [Some(file.filename), file.previous_filename]);
            (listed, paths.flatten().collect())
        } else {
            let files: Vec<String> = pull.files.nodes.into_iter().map(|f| f.path).collect();
            (files.len(), files)
        };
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
                .nodes
                .into_iter()
                .map(|issue| issue.url)
                .collect(),
            files,
            complete: listed >= pull.changed_files,
        })
    }

    /// Each file the pull request `number` changes that GitHub lists.
    fn files(&self, number: u32) -> Result<Vec<Changed>, ListError> {
        let path = format!("repos/{{owner}}/{{repo}}/pulls/{number}/files");
        let size = format!("per_page={FILES}");
        let mut files = Vec::new();
        for page in 1.. {
            let page = format!("page={page}");
            let args = ["--method", "GET", &path, "-f", &size, "-f", &page];
            let listed: Vec<Changed> = self.read(&args)?;
            let last = listed.len() < FILES;
            files.extend(listed);
            if last {
                break;
            }
        }
        Ok(files)
    }

    fn all<T: DeserializeOwned>(&self, query: &str) -> Result<Vec<T>, ListError> {
        // `gh` fills in the clone's own repository, only in an `-F` field.
        let repository = ["-F", "owner={owner}", "-F", "repo={repo}"];
        pages::all(query, repository, |args| self.read(args))
    }

    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, ListError> {
        if Instant::now() >= self.until {
            return Err(ListError::Slow);
        }
        read_in(self.clone, args, Stop::from(self.stop)).map_err(|error| match error {
            RequestError::Exchange(Failure::Failed(said)) if said.contains(ELSEWHERE) => {
                ListError::Elsewhere
            }
            error => ListError::Request(error.into()),
        })
    }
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
    closing_issues_references: Closed,
    files: Page<File>,
}

#[derive(Deserialize)]
struct Closed {
    nodes: Vec<Address>,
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
