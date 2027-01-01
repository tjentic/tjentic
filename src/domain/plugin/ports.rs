use std::error::Error;

use thiserror::Error;

use super::{
    Marketplace, Name, Origin, Plugin,
    replica::{Difference, Place, Replica},
};
use crate::domain::forge::Oid;

/// The marketplace as a session reads it at launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The marketplace commit it was read at.
    pub commit: Oid,
    /// Its plugins and their pins at that commit.
    pub marketplace: Marketplace,
    /// Why the commit read before was used, when GitHub couldn't be asked for the current one.
    pub stale: Option<String>,
}

/// No marketplace TJ can use: none could be read and none was read before, the one GitHub gave
/// is refused, or the store can't keep it.
#[derive(Debug, Error)]
pub enum PinsError {
    /// Neither GitHub nor the store gave a marketplace.
    #[error("cannot read the {marketplace} marketplace, and TJ has never read it")]
    Unavailable {
        /// The marketplace's name.
        marketplace: String,
        /// Why.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// GitHub gave a manifest TJ refuses, such as another marketplace's. The last
    /// read isn't used instead, so a refused pin is never passed over in silence.
    #[error("TJ refuses the {marketplace} marketplace's manifest")]
    Refused {
        /// The marketplace's name.
        marketplace: String,
        /// Why.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// TJ's store couldn't read or keep the marketplace. The last read isn't used instead, so
    /// pins GitHub has moved are never passed over in silence.
    #[error("cannot keep the marketplace in TJ's store")]
    Store(#[source] Box<dyn Error + Send + Sync>),
    /// The process was asked to end before the marketplace was read. The last read isn't used
    /// instead, and nothing is recorded: the process is ending, not failing.
    #[error("stopped before the marketplace was read")]
    Stopped,
}

/// A marketplace's pins: those of its current commit, or of the one last read.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Pins {
    /// The marketplace at `origin` as it is now, or as last read when that can't be had.
    async fn read(&self, origin: &Origin) -> Result<Reading, PinsError>;
}

/// The plugins couldn't be held at their pins.
#[derive(Debug, Error)]
pub enum HoldError {
    /// A copy differs from its pin, and so did the copy written to replace it.
    #[error("{plugin}'s copy isn't its pin {}: {found}", .pinned.as_str())]
    Mismatch {
        /// The plugin.
        plugin: Name,
        /// The commit it is pinned to.
        pinned: Oid,
        /// How the copy differs.
        found: Difference,
    },
    /// The revision couldn't be downloaded or unpacked.
    #[error("cannot download {plugin} at its pin {}: {cause}", .pinned.as_str())]
    Download {
        /// The plugin.
        plugin: Name,
        /// The commit it is pinned to.
        pinned: Oid,
        /// What failed.
        cause: String,
    },
    /// The copies or their records couldn't be read or written, or the runtime couldn't be
    /// asked.
    #[error("cannot hold the plugins at their pins")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The plugins' copies, which only the runtime writes, held for one process while it uses them.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Revisions {
    /// A copy at `place` of each of `plugins` at its pin, each holding exactly its pin's files,
    /// recorded as this process's before it returns, so none is deleted while it runs.
    async fn hold(&self, place: &Place, plugins: &[Plugin]) -> Result<Vec<Replica>, HoldError>;
}

/// A revision couldn't be fetched into a new copy.
#[derive(Debug, Error)]
pub enum FetchError {
    /// It couldn't be downloaded or unpacked.
    #[error("{0}")]
    Download(String),
    /// The copy or its record couldn't be written.
    #[error(transparent)]
    Unavailable(Box<dyn Error + Send + Sync>),
}

/// The copies on disk and their records, as the runtime alone sees them. It holds them for one
/// process.
pub trait Shelf {
    /// The newest copy at `place` of `plugin` at its pin, from its source, if any.
    fn newest(
        &mut self,
        place: &Place,
        plugin: &Plugin,
    ) -> Result<Option<Replica>, Box<dyn Error + Send + Sync>>;

    /// How `replica`'s folder differs from what it should hold, or `None` when it holds
    /// exactly that.
    fn check(
        &mut self,
        replica: &Replica,
    ) -> Result<Option<Difference>, Box<dyn Error + Send + Sync>>;

    /// A new copy in TJ's own folder of `plugin` at its pin, downloaded from its source.
    fn fetch(&mut self, plugin: &Plugin) -> Result<Replica, FetchError>;

    /// A new copy at `place` of `from`'s files, which were checked and are `plugin`'s.
    fn copy(
        &mut self,
        plugin: &Plugin,
        from: &Replica,
        place: &Place,
    ) -> Result<Replica, Box<dyn Error + Send + Sync>>;

    /// Record each of `replicas` as the process's, all at once.
    fn hold(&mut self, replicas: &[Replica]) -> Result<(), Box<dyn Error + Send + Sync>>;
}
