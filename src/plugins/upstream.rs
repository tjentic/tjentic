//! The marketplace's pins and the plugin copies, as a command reaches them: GitHub, the store
//! and the state folder's runtime.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use newtype_uuid::TypedUuid;
use thiserror::Error;
use url::Url;

use super::{
    marketplace::remote::{Followed, Remote},
    revisions::copies::Archives,
};
use crate::{
    domain::plugin::{
        Selection,
        ports::{Pins as _, PinsError, Reading},
        replica::Place,
        service::{self, Ports, Prepared},
    },
    github,
    ipc::{
        BUILD,
        link::Copies,
        runtime::{ConnectorError, Runtime, TokioError, tokio},
    },
    processes::signals::AtomicBoolExt as _,
    sqlite::{
        OpenError, Store,
        worker::{SpawnError, Worker},
    },
};

/// GitHub, as a command reads the marketplace and downloads plugins: its REST API and the
/// token the GitHub CLI holds, if any.
pub struct Upstream {
    api: Url,
    token: Option<String>,
    /// Set when the process is asked to end, which stops the marketplace read.
    stop: Arc<AtomicBool>,
}

/// GitHub can't be read at the address a command was given.
#[derive(Debug, Error)]
pub enum AddressError {
    /// GitHub's own address isn't a URL.
    #[error("cannot read GitHub's address")]
    Parse(#[source] url::ParseError),
    /// An installed `tj` was given another address.
    #[error("only a development build of tj takes --github-api")]
    Development,
}

/// The marketplace's pins couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The store couldn't be opened.
    #[error(transparent)]
    Store(#[from] OpenError),
    /// The store's thread couldn't be started.
    #[error(transparent)]
    Worker(#[from] SpawnError),
    /// This process can't wait for GitHub.
    #[error(transparent)]
    Tokio(#[from] TokioError),
    /// Neither GitHub nor the store gave them.
    #[error(transparent)]
    Pins(#[from] PinsError),
}

/// A selection's plugins couldn't be held at their pins.
#[derive(Debug, Error)]
pub enum PrepareError {
    /// The store couldn't be opened, or another process was still building or resetting it.
    #[error(transparent)]
    Store(OpenError),
    /// The store's thread couldn't be started.
    #[error(transparent)]
    Worker(#[from] SpawnError),
    /// The runtime, which holds the copies, can't be reached.
    #[error(transparent)]
    Connector(#[from] ConnectorError),
    /// This process can't wait for the runtime.
    #[error(transparent)]
    Tokio(#[from] TokioError),
    /// The pins couldn't be read, or a copy isn't its pin.
    #[error(transparent)]
    Prepare(#[from] service::PrepareError),
    /// It was asked to stop first.
    #[error("stopped before the plugins were held at their pins")]
    Stopped,
}

impl Upstream {
    /// GitHub's API, as `selection` is read through it: with the token `gh` holds, asked until
    /// `stop` is set, when it names a plugin to pin. A selection that names none reads nothing
    /// from GitHub, so `gh` isn't asked, since it may take long to answer. Only a development
    /// build takes another `api` than GitHub's own, for its tests, so an installed `tj` can't be
    /// pointed at other pins.
    pub fn new(
        api: Option<&Url>,
        selection: &Selection,
        stop: &Arc<AtomicBool>,
    ) -> Result<Self, AddressError> {
        let api = match api {
            None => Url::parse(Remote::GITHUB).map_err(AddressError::Parse)?,
            Some(api) if cfg!(debug_assertions) => api.clone(),
            Some(_) => return Err(AddressError::Development),
        };
        Ok(Self {
            api,
            token: (!selection.is_empty())
                .then(|| github::token(stop))
                .flatten(),
            stop: Arc::clone(stop),
        })
    }

    /// The marketplace's pins, as GitHub holds them.
    pub fn remote(&self) -> Remote {
        Remote::new(self.api.clone(), self.token.clone()).stopping_on(Arc::clone(&self.stop))
    }

    /// The publishers' tarballs, as GitHub serves them.
    pub fn archives(&self) -> Archives {
        Archives::new(self.api.clone(), self.token.clone())
    }
}

/// The marketplace's pins now, or as the store under `state` kept them last when GitHub can't
/// be asked, saying why.
pub fn pins(state: &Path, upstream: &Upstream) -> Result<Reading, ReadError> {
    Runtime::of(state).reach_running();
    let worker = Worker::spawn(Store::open(state)?)?;
    let pins = Followed::new(upstream.remote(), &worker);
    Ok(tokio()?.block_on(pins.read())?)
}

/// `selection` and everything each plugin needs, each held at its pin in TJ's own copies under
/// `state` for as long as this process runs, so none is deleted while it reads them. A copy
/// that doesn't hold exactly its pin's files is replaced once, then refused. Stops once `stop`
/// is set.
pub fn prepare(
    selection: Selection,
    state: &Path,
    upstream: &Upstream,
    stop: &AtomicBool,
) -> Result<Prepared, PrepareError> {
    Runtime::of(state).reach_running();
    let worker = Worker::spawn(Store::open(state).map_err(PrepareError::Store)?)?;
    let connector = Runtime::of(state).connector()?;
    let copies = Copies::new(
        connector,
        upstream.archives(),
        // No conversation uses them, only this process.
        (std::process::id(), TypedUuid::new_v4()),
    )
    .map_err(PrepareError::Store)?;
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
                    return Err(PrepareError::Stopped);
                }
                Ok(prepared?)
            }
            () = stop.until_set() => Err(PrepareError::Stopped),
        }
    })
}
