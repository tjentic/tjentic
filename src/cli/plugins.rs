//! The marketplace's pins and the plugin copies, as a command reaches them: GitHub, the store
//! and the state folder's runtime.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use easy_ext::ext;
use tj::{
    domain::plugin::{
        Selection,
        ports::{Pins as _, Reading},
        replica::Place,
        service::{self, Ports, Prepared},
    },
    ipc::{BUILD, link::Copies},
    plugins::{
        marketplace::remote::{Followed, Remote},
        revisions::copies::Archives,
    },
    sqlite::{Store, worker::Worker},
};
use url::Url;

use super::{Service, tokio};

/// How often a wait for the plugins checks whether it was stopped.
const STOP_POLL: Duration = Duration::from_millis(100);

/// Where a command reads GitHub's REST API: GitHub's own. Only a development build takes
/// another, for its tests, so an installed `tj` can't be pointed at other pins.
#[derive(Args)]
pub(super) struct GitHubApi {
    #[arg(long = "github-api", hide = true, value_name = "URL")]
    github_api: Option<Url>,
}

/// GitHub, as a command reads the marketplace and downloads plugins: its REST API and the
/// token the GitHub CLI holds, if any.
pub(super) struct Upstream {
    api: Url,
    token: Option<String>,
    /// Set when the process is asked to end, which stops the marketplace read.
    stop: Arc<AtomicBool>,
}

impl GitHubApi {
    /// GitHub's API, as `selection` reads it: with the token `gh` holds, asked until `stop` is
    /// set, when it names a plugin to pin. A selection that names none reads nothing from
    /// GitHub, so `gh` isn't asked, since it may take long to answer.
    pub(super) fn upstream(
        &self,
        selection: &Selection,
        stop: &Arc<AtomicBool>,
    ) -> Result<Upstream> {
        let api = match &self.github_api {
            None => Url::parse(Remote::GITHUB).context("cannot read GitHub's address")?,
            Some(api) if cfg!(debug_assertions) => api.clone(),
            Some(_) => bail!("only a development build of tj takes --github-api"),
        };
        Ok(Upstream {
            api,
            token: (!selection.is_empty())
                .then(|| tj::github::token(stop))
                .flatten(),
            stop: Arc::clone(stop),
        })
    }
}

impl Upstream {
    /// The marketplace's pins, as GitHub holds them.
    pub(super) fn remote(&self) -> Remote {
        Remote::new(self.api.clone(), self.token.clone()).stopping_on(Arc::clone(&self.stop))
    }

    /// The publishers' tarballs, as GitHub serves them.
    pub(super) fn archives(&self) -> Archives {
        Archives::new(self.api.clone(), self.token.clone())
    }
}

/// The marketplace's pins now, or as the store under `state` kept them last when GitHub can't
/// be asked, saying why.
pub(super) fn pins(state: &Path, upstream: &Upstream) -> Result<Reading> {
    Service::at(state).reach_running();
    let worker = Worker::spawn(Store::open(state)?)?;
    let pins = Followed::new(upstream.remote(), &worker);
    Ok(tokio()?.block_on(pins.read())?)
}

/// `selection` and everything each plugin needs, each held at its pin in TJ's own copies under
/// `state` for as long as this process runs, so none is deleted while it reads them. A copy
/// that doesn't hold exactly its pin's files is replaced once, then refused. Stops once `stop`
/// is set.
pub(super) fn prepare(
    selection: Selection,
    state: &Path,
    upstream: &Upstream,
    stop: &AtomicBool,
) -> Result<Prepared> {
    Service::at(state).reach_running();
    let worker = Worker::spawn(Store::open(state)?)?;
    let connector = Service {
        state: state.to_path_buf(),
        github: tj::github::Client,
    }
    .connector()?;
    let copies = Copies::new(connector, upstream.archives())?;
    let pins = Followed::new(upstream.remote(), &worker);
    let ports = Ports {
        pins: &pins,
        revisions: &copies,
        reports: &worker,
    };
    let prepared = service::prepare(selection, &Place::Own, ports, chrono::Utc::now, BUILD);
    tokio()?.block_on(async {
        tokio::select! {
            prepared = prepared => {
                // A stop that ended the marketplace read resolves this branch first.
                if stop.load(Ordering::SeqCst) {
                    bail!("stopped before the plugins were held at their pins");
                }
                Ok(prepared?)
            }
            () = stop.until_set() => bail!("stopped before the plugins were held at their pins"),
        }
    })
}

#[ext(AtomicBoolExt)]
pub(super) impl AtomicBool {
    /// Waits until this flag is set, for a `select!` that gives up on slow work then.
    async fn until_set(&self) {
        while !self.load(Ordering::SeqCst) {
            tokio::time::sleep(STOP_POLL).await;
        }
    }
}
