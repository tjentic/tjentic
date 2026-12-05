use std::time::Duration;

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use thiserror::Error;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

use super::{Manifest, ManifestError};
use crate::{
    config::StrExt as _,
    domain::{
        forge::Oid,
        plugin::{
            Marketplace,
            ports::{Pins, PinsError, Reading},
        },
    },
    sqlite::{StorageError, Store, plugins::MarketplaceRead, worker::Worker},
};

/// The marketplace's repository on GitHub.
const REPOSITORY: &str = "repos/tjentic/marketplace";

/// `tjentic/marketplace` on GitHub, read through its REST API.
#[derive(Debug, Clone)]
pub struct Remote {
    api: Url,
    token: Option<String>,
    agent: Agent,
}

/// Why GitHub gave no marketplace.
#[derive(Debug, Error)]
pub enum GitHubError {
    /// The request failed before GitHub answered.
    #[error("cannot ask {url}")]
    Request {
        /// What was asked.
        url: String,
        /// Why.
        #[source]
        source: ureq::Error,
    },
    /// GitHub answered with an error.
    #[error("{url} answered {status}")]
    Status {
        /// What was asked.
        url: String,
        /// Its answer.
        status: u16,
    },
    /// The answer couldn't be read.
    #[error("cannot read the answer from {url}")]
    Body {
        /// What was asked.
        url: String,
        /// Why.
        #[source]
        source: ureq::Error,
    },
    /// The default branch's commit isn't one.
    #[error("GitHub named the marketplace's commit {0:?}")]
    Commit(String),
    /// GitHub said nothing changed, though TJ had read nothing to compare.
    #[error("GitHub said the marketplace was unchanged, but TJ had never read it")]
    Unchanged,
    /// The manifest at the commit isn't JSON in the expected shape.
    #[error("cannot parse the marketplace manifest at {commit}")]
    Parse {
        /// The commit.
        commit: String,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// The manifest lists something TJ refuses.
    #[error("invalid marketplace manifest at {commit}")]
    Manifest {
        /// The commit.
        commit: String,
        /// Why.
        #[source]
        source: ManifestError,
    },
}

/// Why a fresh read gave no marketplace.
#[derive(Debug, Error)]
enum FetchError {
    /// GitHub couldn't be asked, or its answer couldn't be used.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The store couldn't keep what GitHub gave.
    #[error(transparent)]
    Store(#[from] StorageError),
}

/// What GitHub said about the default branch.
enum Head {
    /// It is where it was.
    Unchanged,
    /// It is at this commit, with this `ETag`.
    At(Oid, Option<String>),
}

impl Remote {
    /// GitHub's API.
    pub const GITHUB: &str = "https://api.github.com/";

    /// The marketplace through the API at `api`, such as [`Self::GITHUB`], sending `token` when
    /// given.
    pub fn new(api: Url, token: Option<String>) -> Self {
        // The platform's roots, as `gh` uses, so a proxy's or a company's root is trusted too.
        let config = Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build();
        Self {
            api,
            token,
            agent: Agent::new_with_config(config),
        }
    }

    /// Ask for `path` under the API, with `accept`, sending `etag` to be told nothing changed.
    fn get(
        &self,
        path: &str,
        accept: &str,
        etag: Option<&str>,
    ) -> Result<(u16, Option<String>, String), GitHubError> {
        let url = self
            .api
            .join(path)
            .map_or_else(|_| path.to_owned(), String::from);
        let mut request = self
            .agent
            .get(&url)
            .header("Accept", accept)
            .header("User-Agent", "tjentic");
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        let mut response = request.call().map_err(|source| GitHubError::Request {
            url: url.clone(),
            source,
        })?;
        let status = response.status().as_u16();
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if status == 304 {
            return Ok((status, etag, String::new()));
        }
        if !response.status().is_success() {
            return Err(GitHubError::Status { url, status });
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|source| GitHubError::Body {
                url: url.clone(),
                source,
            })?;
        Ok((status, etag, body))
    }

    /// The default branch's commit, or that it is unchanged since `last`.
    fn head(&self, last: Option<&MarketplaceRead>) -> Result<Head, GitHubError> {
        let (status, etag, body) = self.get(
            &format!("{REPOSITORY}/commits/HEAD"),
            "application/vnd.github.sha",
            last.and_then(|last| last.etag.as_deref()),
        )?;
        if status == 304 {
            return Ok(Head::Unchanged);
        }
        let text = body.trim();
        let commit = Oid::parse(text).map_err(|_| GitHubError::Commit(text.to_owned()))?;
        Ok(Head::At(commit, etag))
    }

    /// The marketplace's manifest at `commit`.
    fn manifest(&self, commit: &Oid) -> Result<String, GitHubError> {
        let (_, _, body) = self.get(
            &format!(
                "{REPOSITORY}/contents/.claude-plugin/marketplace.json?ref={}",
                commit.as_str()
            ),
            "application/vnd.github.raw",
            None,
        )?;
        Ok(body)
    }

    /// The marketplace at its default branch's commit, read as before when GitHub says it is
    /// unchanged, so that costs one 304. Only a new commit's manifest is fetched, and it is
    /// kept in `store` at `now`.
    fn fetch(
        &self,
        store: &mut Store,
        last: Option<MarketplaceRead>,
        now: DateTime<Utc>,
    ) -> Result<(MarketplaceRead, Marketplace), FetchError> {
        let current = match self.head(last.as_ref())? {
            Head::Unchanged => last.ok_or(GitHubError::Unchanged)?,
            Head::At(commit, etag) => match last {
                Some(last) if last.commit == commit => {
                    let read = MarketplaceRead { etag, ..last };
                    store.record_marketplace(&read, now)?;
                    read
                }
                _ => {
                    let manifest = self.manifest(&commit)?;
                    parse(&commit, &manifest)?;
                    let read = MarketplaceRead {
                        commit,
                        etag,
                        manifest,
                    };
                    store.record_marketplace(&read, now)?;
                    read
                }
            },
        };
        let marketplace = parse(&current.commit, &current.manifest)?;
        Ok((current, marketplace))
    }

    /// The marketplace at its default branch's commit now, or, when GitHub can't be asked or
    /// its answer can't be read, as `store` kept it last, saying why. A manifest TJ refuses is
    /// refused, naming why, and so is a store that can't keep what GitHub gave: the last read
    /// stands in only for GitHub.
    pub fn read(&self, store: &mut Store, now: DateTime<Utc>) -> Result<Reading, PinsError> {
        let last = store
            .marketplace()
            .map_err(|error| PinsError::Store(Box::new(error)))?;
        let error = match self.fetch(store, last.clone(), now) {
            Ok((read, marketplace)) => {
                return Ok(Reading {
                    commit: read.commit,
                    marketplace,
                    stale: None,
                });
            }
            Err(FetchError::Store(error)) => return Err(PinsError::Store(Box::new(error))),
            Err(FetchError::GitHub(
                error @ (GitHubError::Parse { .. } | GitHubError::Manifest { .. }),
            )) => return Err(PinsError::Refused(Box::new(error))),
            Err(FetchError::GitHub(error)) => error,
        };
        let Some(last) = last else {
            return Err(PinsError::Unavailable(Box::new(error)));
        };
        let marketplace = parse(&last.commit, &last.manifest)
            .map_err(|error| PinsError::Unavailable(Box::new(error)))?;
        Ok(Reading {
            commit: last.commit,
            marketplace,
            stale: Some(error.display_full().to_string()),
        })
    }
}

/// The marketplace `text`, its manifest at `commit`, lists.
fn parse(commit: &Oid, text: &str) -> Result<Marketplace, GitHubError> {
    let manifest: Manifest =
        serde_json::from_str(text.without_byte_order_mark()).map_err(|source| {
            GitHubError::Parse {
                commit: commit.as_str().to_owned(),
                source,
            }
        })?;
    Marketplace::try_from(manifest).map_err(|source| GitHubError::Manifest {
        commit: commit.as_str().to_owned(),
        source,
    })
}

/// The marketplace's pins as a session reads them: from GitHub, kept in the store the worker
/// owns.
pub struct Followed<'a> {
    remote: Remote,
    worker: &'a Worker,
}

impl<'a> Followed<'a> {
    /// `remote`, kept in the store `worker` owns.
    pub fn new(remote: Remote, worker: &'a Worker) -> Self {
        Self { remote, worker }
    }
}

impl Pins for Followed<'_> {
    async fn read(&self) -> Result<Reading, PinsError> {
        let remote = self.remote.clone();
        self.worker
            .run(move |store| remote.read(store, Utc::now()))
            .await
            .map_err(|error| PinsError::Store(Box::new(error)))?
    }
}
