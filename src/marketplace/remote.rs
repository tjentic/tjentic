use std::{
    collections::HashSet,
    io,
    panic::resume_unwind,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use thiserror::Error;
use ureq::{
    Agent,
    config::RedirectAuthHeaders,
    tls::{RootCerts, TlsConfig},
};
use url::{Url, form_urlencoded::byte_serialize};

use super::{Manifest, ManifestError};
use crate::{
    config::StrExt as _,
    domain::{
        forge::Oid,
        plugin::{
            Marketplace, Origin, Revision, Source,
            ports::{Pins, PinsError, Reading},
        },
    },
    sqlite::{ReadError, StorageError, Store, plugins::MarketplaceRead, worker::Worker},
};

/// How often a request waiting for GitHub checks whether it was stopped.
const STOP_POLL: Duration = Duration::from_millis(100);

/// A marketplace on GitHub, read through its REST API.
#[derive(Debug, Clone)]
pub struct Remote {
    api: Url,
    token: Option<String>,
    agent: Agent,
    /// Set when the process is asked to end, which stops a request waiting for GitHub.
    stop: Arc<AtomicBool>,
}

/// Why GitHub gave no marketplace.
#[derive(Debug, Error)]
pub enum GitHubError {
    /// The process was asked to end before GitHub answered.
    #[error("stopped before {url} answered")]
    Stopped {
        /// What was asked.
        url: String,
    },
    /// No thread could be started to ask.
    #[error("cannot start a thread to ask GitHub")]
    Thread(#[source] io::Error),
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
    /// The commit the marketplace is at isn't one.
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

/// What GitHub said about the commit a marketplace is at.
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
            // GitHub redirects a renamed or moved repository's address to its new one.
            .redirect_auth_headers(RedirectAuthHeaders::SameHost)
            .build();
        Self {
            api,
            token,
            agent: Agent::new_with_config(config),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// This remote, whose requests stop at once when `stop` is set, rather than at their own
    /// timeout.
    #[must_use]
    pub fn stopping_on(self, stop: Arc<AtomicBool>) -> Self {
        Self { stop, ..self }
    }

    /// Ask for `path` under the API, with `accept`, sending `etag` to be told nothing changed.
    /// The request runs on a thread of its own, which a stop leaves to end at its timeout: the
    /// answer, and the call, are given up at once.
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
        if self.stop.load(Ordering::SeqCst) {
            return Err(GitHubError::Stopped { url });
        }
        let (agent, token) = (self.agent.clone(), self.token.clone());
        let (accept, etag, asked) = (accept.to_owned(), etag.map(str::to_owned), url.clone());
        match self.until_stopped(move || {
            Self::ask(&agent, &asked, token.as_deref(), &accept, etag.as_deref())
        }) {
            Ok(Some(answer)) => answer,
            Ok(None) => Err(GitHubError::Stopped { url }),
            Err(source) => Err(GitHubError::Thread(source)),
        }
    }

    /// What `work` gives, run on a thread of its own, or `None` once this remote's stop is set.
    /// The thread is left to finish by itself.
    fn until_stopped<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<Option<T>> {
        let (sender, answer) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("github request".to_owned())
            .spawn(move || {
                // Nobody is left to read it once the request was given up.
                let _ = sender.send(work());
            })?;
        loop {
            match answer.recv_timeout(STOP_POLL) {
                Ok(value) => return Ok(Some(value)),
                Err(RecvTimeoutError::Timeout) if !self.stop.load(Ordering::SeqCst) => {}
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                // The work ended without an answer, as a panic does.
                Err(RecvTimeoutError::Disconnected) => match worker.join() {
                    Err(panic) => resume_unwind(panic),
                    Ok(()) => unreachable!("the thread sends its answer before it ends"),
                },
            }
        }
    }

    /// Ask `agent` for `url`, with `accept`, sending `token` and `etag` when given.
    fn ask(
        agent: &Agent,
        url: &str,
        token: Option<&str>,
        accept: &str,
        etag: Option<&str>,
    ) -> Result<(u16, Option<String>, String), GitHubError> {
        let mut request = agent
            .get(url)
            .header("Accept", accept)
            .header("User-Agent", "tjentic");
        if let Some(token) = token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        let mut response = request.call().map_err(|source| GitHubError::Request {
            url: url.to_owned(),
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
            return Err(GitHubError::Status {
                url: url.to_owned(),
                status,
            });
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|source| GitHubError::Body {
                url: url.to_owned(),
                source,
            })?;
        Ok((status, etag, body))
    }

    /// The commit `origin` is read at, or that it is unchanged since `last`.
    fn head(&self, origin: &Origin, last: Option<&MarketplaceRead>) -> Result<Head, GitHubError> {
        let (status, etag, body) = self.get(
            &origin.commit_path(),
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

    /// `origin`'s manifest at `commit`.
    fn manifest(&self, origin: &Origin, commit: &Oid) -> Result<String, GitHubError> {
        let (_, _, body) = self.get(
            &format!(
                "repos/{}/contents/.claude-plugin/marketplace.json?ref={}",
                origin.repository(),
                commit.as_str()
            ),
            "application/vnd.github.raw",
            None,
        )?;
        Ok(body)
    }

    /// The marketplace at its current commit, read as before when GitHub says it is
    /// unchanged, so that costs one 304. Only a new commit's manifest is fetched, and it is
    /// kept in `store` at `now`.
    fn fetch(
        &self,
        store: &mut Store,
        origin: &Origin,
        last: Option<MarketplaceRead>,
        now: DateTime<Utc>,
    ) -> Result<(MarketplaceRead, Marketplace), FetchError> {
        let current = match self.head(origin, last.as_ref())? {
            Head::Unchanged => last.ok_or(GitHubError::Unchanged)?,
            Head::At(commit, etag) => match last {
                Some(last) if last.commit == commit => {
                    let read = MarketplaceRead { etag, ..last };
                    store.record_marketplace(origin, &read, now)?;
                    read
                }
                _ => {
                    let manifest = self.manifest(origin, &commit)?;
                    parse(origin, &commit, &manifest)?;
                    let read = MarketplaceRead {
                        commit,
                        etag,
                        manifest,
                    };
                    store.record_marketplace(origin, &read, now)?;
                    read
                }
            },
        };
        let marketplace = parse(origin, &current.commit, &current.manifest)?;
        Ok((current, marketplace))
    }

    /// The marketplace at its current commit, or, when GitHub can't be asked or
    /// its answer can't be read, as `store` kept it last, saying why. A manifest TJ refuses is
    /// refused, naming why, and so is a store that can't keep what GitHub gave: the last read
    /// stands in only for GitHub. A read stopped by the process's ending gives
    /// [`PinsError::Stopped`], not the last read.
    pub fn read(
        &self,
        store: &mut Store,
        origin: &Origin,
        now: DateTime<Utc>,
    ) -> Result<Reading, PinsError> {
        let last = store
            .marketplace(origin)
            .map_err(|error| PinsError::Store(Box::new(error)))?;
        let error = match self.fetch(store, origin, last.clone(), now) {
            Ok((read, marketplace)) => {
                return Ok(Reading {
                    commit: read.commit,
                    marketplace,
                    stale: None,
                });
            }
            Err(FetchError::Store(error)) => return Err(PinsError::Store(Box::new(error))),
            // The process is ending, so the last read isn't used instead.
            Err(FetchError::GitHub(GitHubError::Stopped { .. })) => return Err(PinsError::Stopped),
            Err(FetchError::GitHub(
                error @ (GitHubError::Parse { .. } | GitHubError::Manifest { .. }),
            )) => return Err(PinsError::Refused(Box::new(error))),
            Err(FetchError::GitHub(error)) => error,
        };
        let Some(last) = last else {
            return Err(PinsError::Unavailable(Box::new(error)));
        };
        let marketplace = parse(origin, &last.commit, &last.manifest)
            .map_err(|error| PinsError::Unavailable(Box::new(error)))?;
        Ok(Reading {
            commit: last.commit,
            marketplace,
            stale: Some(error.display_full().to_string()),
        })
    }
}

impl Origin {
    /// Where the API says which commit this marketplace is at.
    fn commit_path(&self) -> String {
        let reference: String = byte_serialize(self.reference().as_bytes()).collect();
        format!("repos/{}/commits/{reference}", self.repository())
    }
}

/// The marketplace `text`, `origin`'s manifest at `commit`, lists.
fn parse(origin: &Origin, commit: &Oid, text: &str) -> Result<Marketplace, GitHubError> {
    let manifest: Manifest =
        serde_json::from_str(text.without_byte_order_mark()).map_err(|source| {
            GitHubError::Parse {
                commit: commit.as_str().to_owned(),
                source,
            }
        })?;
    manifest
        .into_marketplace(origin, commit)
        .map_err(|source| GitHubError::Manifest {
            commit: commit.as_str().to_owned(),
            source,
        })
}

impl Store {
    /// Every plugin revision a marketplace pinned when TJ last read it, and where each is
    /// published. A manifest this build can't read pins nothing.
    pub(crate) fn pinned(&mut self) -> Result<HashSet<(Revision, Source)>, ReadError> {
        let mut pinned = HashSet::new();
        for (repository, read) in self.marketplaces()? {
            let text = read.manifest.without_byte_order_mark();
            let Ok(manifest) = serde_json::from_str::<Manifest>(text) else {
                continue;
            };
            let origin = Origin::new(manifest.name.clone(), repository);
            if let Ok(marketplace) = manifest.into_marketplace(&origin, &read.commit) {
                pinned.extend(
                    marketplace
                        .pinned()
                        .map(|plugin| (plugin.revision(), plugin.source().clone())),
                );
            }
        }
        Ok(pinned)
    }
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
    async fn read(&self, origin: &Origin) -> Result<Reading, PinsError> {
        let (remote, origin) = (self.remote.clone(), origin.clone());
        self.worker
            .run(move |store| remote.read(store, &origin, Utc::now()))
            .await
            .map_err(|error| PinsError::Store(Box::new(error)))?
    }
}
