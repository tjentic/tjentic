//! The frames on the socket: one JSON object per line.

use std::{collections::BTreeSet, path::PathBuf};

use display_full_error::DisplayFullErrorExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::FrameError;
use crate::{
    domain::{
        forge::{Oid, Repository, RepositoryError},
        plugin::{
            FolderError, Name, NameError, Pin, PinError, Plugin, Revision, Source,
            ports::HoldError,
            replica::{Changes, Difference, Generation, GenerationError, Place, Replica},
        },
    },
    folders::{NotUnicodeError, PathExt as _},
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
        /// Whether it has nothing new for the runtime to poll.
        #[serde(default)]
        quiet: bool,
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
    /// Keep the computer awake a little longer, since this session's own hold is about to go.
    Linger,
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
        // All three are empty when the copy's folder is gone.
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
        /// The file name of the store it has open, which the builds before the ones that name the
        /// store for its schema don't say.
        store: Option<String>,
    },
    /// The runtime is exiting for a newer build; the session connects again.
    Retiring,
    /// A message to the session that has no receipt yet.
    Deliver { id: String, body: String },
    /// The plugins asked for are held at their pins, in these copies.
    Held { copies: Vec<Held> },
    /// The plugins asked for can't be held.
    Refused { refusal: Refusal },
    /// The runtime's hold on sleep is in place, where the computer has one.
    Lingering,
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
}

/// A frame's plugin at its pin names no plugin.
#[derive(Debug, Error)]
pub(super) enum PluginError {
    /// Its name isn't a plugin's.
    #[error("the frame's plugin name is invalid")]
    Name(#[source] NameError),
    /// Its pin isn't a commit.
    #[error("the frame's pin is invalid")]
    Pin(#[source] PinError),
    /// Its repository isn't one on GitHub.
    #[error("the frame's repository is invalid")]
    Repository(#[source] RepositoryError),
    /// Its folder isn't one inside the repository.
    #[error("the frame's plugin folder is invalid")]
    Folder(#[source] FolderError),
}

impl TryFrom<Pinned> for Plugin {
    type Error = PluginError;

    /// The plugin `pinned` names.
    fn try_from(pinned: Pinned) -> Result<Self, PluginError> {
        let name = Name::parse(&pinned.name).map_err(PluginError::Name)?;
        let pin = Pin::parse(&pinned.commit).map_err(PluginError::Pin)?;
        let repository = Repository::parse(&pinned.repository).map_err(PluginError::Repository)?;
        let source = match pinned.folder {
            None => Source::root(repository),
            Some(folder) => Source::folder(repository, &folder).map_err(PluginError::Folder)?,
        };
        Ok(Self::new(name, pin, source, BTreeSet::new()))
    }
}

impl TryFrom<&Replica> for Held {
    type Error = NotUnicodeError;

    /// The frame for `replica`.
    fn try_from(replica: &Replica) -> Result<Self, NotUnicodeError> {
        Ok(Self {
            generation: replica.generation().get(),
            plugin: replica.revision().plugin().to_string(),
            commit: replica.revision().pin().commit().as_str().to_owned(),
            folder: replica.folder().text()?.to_owned(),
            marketplace: replica.marketplace().map(str::to_owned),
        })
    }
}

/// A frame's copy names no copy.
#[derive(Debug, Error)]
pub(super) enum ReplicaError {
    /// Its generation is 0.
    #[error("the frame's generation is invalid")]
    Generation(#[source] GenerationError),
    /// Its plugin name isn't a plugin's.
    #[error("the frame's plugin name is invalid")]
    Name(#[source] NameError),
    /// Its pin isn't a commit.
    #[error("the frame's pin is invalid")]
    Pin(#[source] PinError),
}

impl Held {
    /// The copy this names, at `place`. Not a `TryFrom`, since the frame doesn't carry the place.
    pub(super) fn into_replica(self, place: &Place) -> Result<Replica, ReplicaError> {
        let generation = Generation::new(self.generation).map_err(ReplicaError::Generation)?;
        let name = Name::parse(&self.plugin).map_err(ReplicaError::Name)?;
        let pin = Pin::parse(&self.commit).map_err(ReplicaError::Pin)?;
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
            } => {
                let [changed, missing, added] = match found {
                    Difference::Gone => [&[][..]; 3],
                    Difference::Files(files) => [files.changed(), files.missing(), files.added()],
                };
                Self::Mismatch {
                    plugin: plugin.to_string(),
                    pinned: pinned.as_str().to_owned(),
                    changed: changed.to_vec(),
                    missing: missing.to_vec(),
                    added: added.to_vec(),
                }
            }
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
}

impl From<Refusal> for HoldError {
    /// The error `refusal` carries.
    fn from(refusal: Refusal) -> Self {
        let named = |plugin: &str, pinned: &str| {
            Name::parse(plugin)
                .ok()
                .zip(Oid::parse(pinned).ok())
                .ok_or_else(|| format!("the runtime refused {plugin} at {pinned}"))
        };
        match refusal {
            Refusal::Mismatch {
                plugin,
                pinned,
                changed,
                missing,
                added,
            } => match named(&plugin, &pinned) {
                Ok((plugin, pinned)) => Self::Mismatch {
                    plugin,
                    pinned,
                    found: Changes::new(changed, missing, added)
                        .map_or(Difference::Gone, Difference::Files),
                },
                Err(cause) => Self::Unavailable(cause.into()),
            },
            Refusal::Download {
                plugin,
                pinned,
                cause,
            } => match named(&plugin, &pinned) {
                Ok((plugin, pinned)) => Self::Download {
                    plugin,
                    pinned,
                    cause,
                },
                Err(named) => Self::Unavailable(format!("{named}: {cause}").into()),
            },
            Refusal::Unavailable { cause } => Self::Unavailable(cause.into()),
        }
    }
}
