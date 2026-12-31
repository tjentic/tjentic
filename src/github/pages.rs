//! The pages of a list that GitHub's GraphQL gives of a repository.

use serde::Deserialize;
use thiserror::Error;

/// GitHub's reply doesn't hold a page of the list.
#[derive(Debug, Error)]
pub(crate) enum PageError {
    /// It refused the query, or part of it.
    #[error("GitHub refused the query: {0}")]
    Refused(String),
    /// The repository isn't there, or this sign-in can't see it.
    #[error("GitHub shows no such repository")]
    Missing,
    /// It has more pages and doesn't say where the next starts.
    #[error("GitHub didn't say where its next page starts")]
    Unfinished,
}

/// GitHub's reply to a query that names its list `page`.
#[derive(Deserialize)]
pub(super) struct Reply<T> {
    #[serde(default)]
    errors: Vec<Refusal>,
    data: Option<Data<T>>,
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
    #[serde(default)]
    path: Vec<serde_json::Value>,
}

impl Refusal {
    /// Whether it is about a field inside one entry, which GitHub then leaves null, such as an
    /// issue this sign-in can't see.
    fn is_inside_an_entry(&self) -> bool {
        self.path
            .iter()
            .position(|part| part == "nodes")
            .is_some_and(|nodes| self.path.len() > nodes + 2)
    }
}

#[derive(Deserialize)]
struct Data<T> {
    repository: Option<Hosted<T>>,
}

#[derive(Deserialize)]
struct Hosted<T> {
    page: Page<T>,
}

/// One page of a list.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Page<T> {
    pub(super) nodes: Vec<T>,
    pub(super) page_info: PageInfo,
}

/// Where a page's list goes on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PageInfo {
    pub(super) has_next_page: bool,
    end_cursor: Option<String>,
}

/// Every entry of the list `query` names `page`, each page sent with `read`. The arguments
/// `variables` give the repository as `owner` and `repo`, and any others the query takes. The query
/// takes `after`, so a page starts after an entry, not at a page number, and one closed while the
/// pages are read moves no other off them.
pub(super) fn all<T, E: From<PageError>>(
    query: &str,
    variables: &[&str],
    read: impl Fn(&[&str]) -> Result<Reply<T>, E>,
) -> Result<Vec<T>, E> {
    let query = format!("query={query}");
    let mut entries = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let mut args = vec!["graphql", "-f", &query];
        args.extend(variables);
        if let Some(after) = &after {
            args.extend(["-f", after]);
        }
        let reply = read(&args)?;
        let whole = reply.errors.into_iter().filter(|e| !e.is_inside_an_entry());
        let said: Vec<String> = whole.map(|refusal| refusal.message).collect();
        if !said.is_empty() {
            return Err(PageError::Refused(said.join("; ")).into());
        }
        let Page { nodes, page_info } = reply
            .data
            .and_then(|data| data.repository)
            .ok_or(PageError::Missing)?
            .page;
        entries.extend(nodes);
        if !page_info.has_next_page {
            return Ok(entries);
        }
        let cursor = page_info.end_cursor.ok_or(PageError::Unfinished)?;
        after = Some(format!("after={cursor}"));
    }
}
