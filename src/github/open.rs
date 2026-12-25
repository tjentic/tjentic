//! What is open in the GitHub repository a clone belongs to: its pull requests, with the files
//! each changes, and its issues, with their text.

use std::path::Path;

use serde::{Deserialize, de::DeserializeOwned};
use thiserror::Error;

use super::api::{Stop, read_in};
use crate::domain::{
    forge::{Oid, OidError},
    item::ports::Cause,
};

/// Each pull request with its first files. A page starts after a pull request, not at a page
/// number, so one closed while the pages are read moves no other off them.
const PULLS: &str = "query($owner:String!,$repo:String!,$after:String){repository(owner:$owner,name:$repo){page:pullRequests(states:OPEN,first:50,after:$after,orderBy:{field:CREATED_AT,direction:ASC}){nodes{number title body headRefName headRefOid baseRefName isCrossRepository files(first:100){nodes{path}pageInfo{hasNextPage endCursor}}}pageInfo{hasNextPage endCursor}}}}";

/// Each issue with its text, paged as [`PULLS`] is.
const ISSUES: &str = "query($owner:String!,$repo:String!,$after:String){repository(owner:$owner,name:$repo){page:issues(states:OPEN,first:100,after:$after,orderBy:{field:CREATED_AT,direction:ASC}){nodes{number title url body}pageInfo{hasNextPage endCursor}}}}";

/// The most files GitHub lists on one page.
const FILES: usize = 100;

/// An open pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pull {
    pub(crate) number: u32,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) branch: String,
    pub(crate) head: Oid,
    /// The branch it merges into.
    pub(crate) base: String,
    /// Whether its branch is in a fork, where no other pull request can be based on it.
    pub(crate) forked: bool,
    /// The path of every file it changes.
    pub(crate) files: Vec<String>,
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
    /// A request failed.
    #[error(transparent)]
    Request(Cause),
    /// It refused the query, or part of it.
    #[error("GitHub refused the query: {0}")]
    Refused(String),
    /// The repository isn't there, or this sign-in can't see it.
    #[error("GitHub shows no such repository")]
    Missing,
    /// It has more pages and doesn't say where the next starts.
    #[error("GitHub didn't say where its next page starts")]
    Unfinished,
    /// A pull request's head is no commit.
    #[error("GitHub gave a pull request's head in another form")]
    Head(#[source] OidError),
}

/// Every open pull request of the repository the clone at `clone` belongs to, oldest first.
pub(crate) fn pulls(clone: &Path) -> Result<Vec<Pull>, ListError> {
    all::<Returned>(clone, PULLS)?
        .into_iter()
        .map(|pull| {
            let files = if pull.files.page_info.has_next_page {
                files(clone, pull.number)?
            } else {
                let listed = pull.files.nodes.into_iter();
                listed.map(|file| file.path).collect()
            };
            Ok(Pull {
                number: pull.number,
                title: pull.title,
                description: pull.body,
                branch: pull.head_ref_name,
                head: Oid::parse(&pull.head_ref_oid).map_err(ListError::Head)?,
                base: pull.base_ref_name,
                forked: pull.is_cross_repository,
                files,
            })
        })
        .collect()
}

/// Every open issue of the repository the clone at `clone` belongs to, oldest first.
pub(crate) fn issues(clone: &Path) -> Result<Vec<Issue>, ListError> {
    all(clone, ISSUES)
}

/// Every file the pull request `number` changes.
fn files(clone: &Path, number: u32) -> Result<Vec<String>, ListError> {
    let path = format!("repos/{{owner}}/{{repo}}/pulls/{number}/files");
    let size = format!("per_page={FILES}");
    let mut files = Vec::new();
    for page in 1.. {
        let page = format!("page={page}");
        let args = ["--method", "GET", &path, "-f", &size, "-f", &page];
        let listed: Vec<File> = request(clone, &args)?;
        let last = listed.len() < FILES;
        files.extend(listed.into_iter().map(|file| file.path));
        if last {
            break;
        }
    }
    Ok(files)
}

/// Every entry of `query`'s pages.
fn all<T: DeserializeOwned>(clone: &Path, query: &str) -> Result<Vec<T>, ListError> {
    let query = format!("query={query}");
    let mut entries = Vec::new();
    let mut after: Option<String> = None;
    loop {
        // `gh` fills in the clone's own repository, only in an `-F` field.
        let mut args = vec!["graphql", "-f", &query];
        args.extend(["-F", "owner={owner}", "-F", "repo={repo}"]);
        if let Some(after) = &after {
            args.extend(["-f", after]);
        }
        let reply: Reply<T> = request(clone, &args)?;
        if !reply.errors.is_empty() {
            let said: Vec<String> = reply.errors.into_iter().map(|e| e.message).collect();
            return Err(ListError::Refused(said.join("; ")));
        }
        let Page { nodes, page_info } = reply
            .data
            .and_then(|data| data.repository)
            .ok_or(ListError::Missing)?
            .page;
        entries.extend(nodes);
        if !page_info.has_next_page {
            return Ok(entries);
        }
        let cursor = page_info.end_cursor.ok_or(ListError::Unfinished)?;
        after = Some(format!("after={cursor}"));
    }
}

fn request<T: DeserializeOwned>(clone: &Path, args: &[&str]) -> Result<T, ListError> {
    read_in(clone, args, Stop::WithTerminal).map_err(|error| ListError::Request(error.into()))
}

#[derive(Deserialize)]
struct Reply<T> {
    #[serde(default)]
    errors: Vec<Refusal>,
    data: Option<Data<T>>,
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
}

#[derive(Deserialize)]
struct Data<T> {
    repository: Option<Hosted<T>>,
}

#[derive(Deserialize)]
struct Hosted<T> {
    page: Page<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    nodes: Vec<T>,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Returned {
    number: u32,
    title: String,
    body: String,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    is_cross_repository: bool,
    files: Page<File>,
}

#[derive(Deserialize)]
struct File {
    #[serde(alias = "filename")]
    path: String,
}
