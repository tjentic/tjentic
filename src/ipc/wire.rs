//! The frames on the socket: one JSON object per line.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use display_full_error::DisplayFullErrorExt;
use serde::{Deserialize, Serialize};

use super::FrameError;
use crate::domain::{
    forge::{Oid, Repository},
    plugin::{
        Name, Pin, Plugin, Revision, Source,
        ports::HoldError,
        replica::{Difference, Generation, Place, Replica},
    },
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};

/// What a session sends. Fields a newer build adds are ignored, so `Hello` always reads and the
/// protocol numbers decide.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Up {
    /// The session's first frame. `session` is `host:uuid`, absent before a client gives one.
    Hello {
        protocol: u32,
        build: String,
        session: Option<String>,
    },
    /// The session's driver has the message, so the runtime records its receipt.
    Received { id: String },
    /// Hold each plugin at its pin for `process`, in TJ's own folder or, with `codex_home`, in
    /// that Codex profile's cache, downloading through `api` with `token`.
    Hold {
        process: u32,
        codex_home: Option<String>,
        api: String,
        token: Option<String>,
        plugins: Vec<Pinned>,
    },
}

/// A plugin at its pin, and where it is published.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Pinned {
    pub(super) name: String,
    pub(super) commit: String,
    /// `owner/name` on GitHub.
    pub(super) repository: String,
    pub(super) folder: Option<String>,
}

/// A copy the runtime holds.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Held {
    pub(super) generation: u64,
    pub(super) plugin: String,
    pub(super) commit: String,
    pub(super) folder: String,
    pub(super) marketplace: Option<String>,
}

/// Why the runtime couldn't hold the plugins.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Refusal {
    Mismatch {
        plugin: String,
        pinned: String,
        changed: Vec<String>,
        missing: Vec<String>,
        added: Vec<String>,
    },
    Download {
        plugin: String,
        pinned: String,
        cause: String,
    },
    Unavailable {
        cause: String,
    },
}

/// What the runtime sends.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Down {
    /// The runtime's answer to a session's `Hello`, with its process ID.
    Hello {
        protocol: u32,
        build: String,
        process: u32,
    },
    /// The runtime is exiting for a newer build; the session connects again.
    Retiring,
    /// A message to the session that has no receipt yet.
    Deliver { id: String, body: String },
    /// The plugins asked for are held at their pins, in these copies.
    Held { copies: Vec<Held> },
    /// The plugins asked for can't be held.
    Refused { refusal: Refusal },
}

/// One side's reading half: whole lines, decoded.
pub(super) struct Frames<R>(Lines<BufReader<R>>);

impl<R: AsyncRead + Unpin> Frames<R> {
    pub(super) fn new(reader: R) -> Self {
        Self(BufReader::new(reader).lines())
    }

    /// The next frame, or `None` once the other side has closed. Cancel-safe: dropping the future
    /// before it finishes loses no line.
    pub(super) async fn next<T: for<'a> Deserialize<'a>>(
        &mut self,
    ) -> Option<Result<T, FrameError>> {
        match self.0.next_line().await {
            Ok(Some(line)) => Some(serde_json::from_str(&line).map_err(FrameError::Decode)),
            Ok(None) => None,
            Err(error) => Some(Err(FrameError::Read(error))),
        }
    }
}

/// The frames one side writes.
pub(super) struct Sink<W>(W);

impl<W: AsyncWrite + Unpin> Sink<W> {
    pub(super) fn new(writer: W) -> Self {
        Self(writer)
    }

    /// Write one frame as a line and flush it.
    pub(super) async fn send<T: Serialize>(&mut self, frame: &T) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(frame).map_err(std::io::Error::other)?;
        line.push(b'\n');
        self.0.write_all(&line).await?;
        self.0.flush().await
    }
}

impl Pinned {
    /// `plugin` at its pin.
    pub(super) fn new(plugin: &Plugin) -> Self {
        let source = plugin.source();
        Self {
            name: plugin.name().to_string(),
            commit: plugin.pin().commit().as_str().to_owned(),
            repository: format!(
                "{}/{}",
                source.repository().owner(),
                source.repository().name()
            ),
            folder: source.subfolder().map(str::to_owned),
        }
    }

    /// The plugin this names, or why it names none.
    pub(super) fn into_plugin(self) -> Result<Plugin, String> {
        let name = Name::parse(&self.name).map_err(|error| error.to_string())?;
        let pin = Pin::parse(&self.commit).map_err(|error| error.to_string())?;
        let repository = Repository::parse(&self.repository).map_err(|error| error.to_string())?;
        let source = match self.folder {
            None => Source::root(repository),
            Some(folder) => {
                Source::folder(repository, &folder).map_err(|error| error.to_string())?
            }
        };
        Ok(Plugin::new(name, pin, source, BTreeSet::new()))
    }
}

/// A path as a frame carries it, which must be Unicode.
pub(super) fn path_text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} isn't Unicode", path.display()))
}

impl Held {
    /// The frame for `replica`.
    pub(super) fn new(replica: &Replica) -> Result<Self, String> {
        Ok(Self {
            generation: replica.generation().get(),
            plugin: replica.revision().plugin().to_string(),
            commit: replica.revision().pin().commit().as_str().to_owned(),
            folder: path_text(replica.folder())?,
            marketplace: replica.marketplace().map(str::to_owned),
        })
    }

    /// The copy this names, at `place`, or why it names none.
    pub(super) fn into_replica(self, place: &Place) -> Result<Replica, String> {
        let generation = Generation::new(self.generation).map_err(|error| error.to_string())?;
        let name = Name::parse(&self.plugin).map_err(|error| error.to_string())?;
        let pin = Pin::parse(&self.commit).map_err(|error| error.to_string())?;
        Ok(Replica::new(
            generation,
            Revision::new(name, pin),
            place.clone(),
            PathBuf::from(self.folder),
            self.marketplace,
        ))
    }
}

impl Refusal {
    /// The frame for `error`.
    pub(super) fn new(error: &HoldError) -> Self {
        match error {
            HoldError::Mismatch {
                plugin,
                pinned,
                found,
            } => Self::Mismatch {
                plugin: plugin.to_string(),
                pinned: pinned.as_str().to_owned(),
                changed: found.changed().to_vec(),
                missing: found.missing().to_vec(),
                added: found.added().to_vec(),
            },
            HoldError::Download {
                plugin,
                pinned,
                cause,
            } => Self::Download {
                plugin: plugin.to_string(),
                pinned: pinned.as_str().to_owned(),
                cause: cause.clone(),
            },
            HoldError::Unavailable(source) => Self::Unavailable {
                cause: source.display_full().to_string(),
            },
        }
    }

    /// The error this frame carries.
    pub(super) fn into_error(self) -> HoldError {
        let named = |plugin: &str, pinned: &str| {
            Name::parse(plugin)
                .ok()
                .zip(Oid::parse(pinned).ok())
                .ok_or_else(|| format!("the runtime refused {plugin} at {pinned}"))
        };
        match self {
            Self::Mismatch {
                plugin,
                pinned,
                changed,
                missing,
                added,
            } => match named(&plugin, &pinned) {
                Ok((plugin, pinned)) => HoldError::Mismatch {
                    plugin,
                    pinned,
                    found: Difference::new(changed, missing, added),
                },
                Err(cause) => HoldError::Unavailable(cause.into()),
            },
            Self::Download {
                plugin,
                pinned,
                cause,
            } => match named(&plugin, &pinned) {
                Ok((plugin, pinned)) => HoldError::Download {
                    plugin,
                    pinned,
                    cause,
                },
                Err(named) => HoldError::Unavailable(format!("{named}: {cause}").into()),
            },
            Self::Unavailable { cause } => HoldError::Unavailable(cause.into()),
        }
    }
}
