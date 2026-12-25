use std::error::Error;

use chrono::{DateTime, Utc};
use thiserror::Error;

use newtype_uuid::TypedUuid;

use super::{Created, Destination, Item, Kind, Placement, Request, Revision, Saved};
use crate::domain::{part::Parts, tracker::Reference};

/// What a tracker adapter met, kept as an error's source so its own explanation survives.
pub type Cause = Box<dyn Error + Send + Sync>;

/// The draft cannot be sent: it breaks the destination's rules, its parent is missing or
/// unconfirmed, or no credential is available. Nothing was sent.
#[derive(Debug, Error)]
pub enum CheckError {
    /// Declared fields are missing or have values the destination does not accept.
    #[error("{tracker} requires {}", .usage.join(" "))]
    Missing {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// How to supply each missing or invalid field, such as `area=<a|b>`.
        usage: Vec<String>,
    },
    /// Fields the destination does not declare.
    #[error("{tracker} declares no field {}", .names.join(", "))]
    Undeclared {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The undeclared names.
        names: Vec<String>,
    },
    /// The title is longer than the tracker accepts.
    #[error("{tracker} titles are at most {limit} characters")]
    TitleLength {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The most characters a title may have.
        limit: usize,
    },
    /// The description, as TJ writes it, is longer than the tracker accepts.
    #[error("{tracker} descriptions are at most {limit} characters")]
    DescriptionLength {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The most characters a description may have.
        limit: usize,
    },
    /// The parent is not an item this destination can link, or does not exist.
    #[error("{parent} cannot be the parent of a new {tracker} item in this destination")]
    Parent {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The rejected parent.
        parent: Reference,
    },
    /// The tracker could not be asked whether the parent exists; nothing was recorded or sent.
    #[error("could not confirm the parent in {tracker}")]
    Unconfirmed {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// Why.
        #[source]
        source: Cause,
    },
    /// What the check needs from the tracker could not be read; nothing was recorded or sent.
    #[error("could not read {what} in {tracker}")]
    Unread {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// What the check needed, such as the repository's issue types.
        what: &'static str,
        /// Why.
        #[source]
        source: Cause,
    },
    /// No credential for the tracker could be obtained; nothing was recorded or sent.
    #[error("no {tracker} credential is available")]
    Credential {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// Why.
        #[source]
        source: Cause,
    },
    /// Your credential may read the destination but not set a work item's type, labels and
    /// fields there, which the tracker would silently drop.
    #[error(
        "your {tracker} sign-in can't set a work item's type, labels and fields in {destination}: it needs push access"
    )]
    Push {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// Where the item would be created.
        destination: String,
    },
    /// The destination offers no work item type of the item's kind.
    #[error("{tracker} offers no type {kind} here; it offers {}", .offered.join(", "))]
    Kind {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The kind asked for.
        kind: Kind,
        /// The types it offers.
        offered: Vec<String>,
    },
    /// The owner's Priority field can't hold P1, P2 and P3.
    #[error(transparent)]
    PriorityField(PriorityFieldError),
}

/// Why the destination's Priority field can't hold a work item's priority. Each says what a
/// person does about it, since TJ never renames an owner's field.
#[derive(Debug, Error)]
pub enum PriorityFieldError {
    /// The owner has no field named Priority.
    #[error(
        "{owner} has no Priority issue field: an owner of {owner} adds one with the options P1, P2 and P3, or the tracker's entry in .tjentic/tracker.toml sets priority = \"labels\""
    )]
    Missing {
        /// The account that owns the repository.
        owner: String,
    },
    /// The owner's Priority field has options other than P1, P2 and P3.
    #[error(
        "{owner}'s Priority field has the options {}, not P1, P2 and P3: an owner of {owner} renames them to P1, P2 and P3 in its issue field settings, or the tracker's entry in .tjentic/tracker.toml sets priority = \"labels\"",
        .options.join(", ")
    )]
    Options {
        /// The account that owns the repository.
        owner: String,
        /// The field's options.
        options: Vec<String>,
    },
    /// A personal account's fields need a scope your sign-in lacks.
    #[error(
        "reading {owner}'s issue fields needs the read:user scope: run `gh auth refresh -s read:user`, or set priority = \"labels\" in the tracker's entry in .tjentic/tracker.toml"
    )]
    Scope {
        /// The account that owns the repository.
        owner: String,
    },
    /// Another person's account, whose fields only they can read.
    #[error(
        "only {owner} can read {owner}'s issue fields: set priority = \"labels\" in the tracker's entry in .tjentic/tracker.toml"
    )]
    Personal {
        /// The account that owns the repository.
        owner: String,
    },
    /// The owner's fields couldn't be read.
    #[error("could not read {owner}'s issue fields")]
    Unread {
        /// The account that owns the repository.
        owner: String,
        /// Why.
        #[source]
        source: Cause,
    },
}

/// A create request failed. Only [`SendError::Unknown`] can have created an item.
#[derive(Debug, Error)]
pub enum SendError {
    /// The tracker established that nothing was created.
    #[error(transparent)]
    NotCreated(NotCreated),
    /// The request may have reached the tracker, but its reply was lost.
    #[error("the reply from {tracker} was lost")]
    Unknown {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// What interrupted the reply.
        #[source]
        source: Cause,
    },
}

/// A create request that created nothing.
#[derive(Debug, Error)]
pub enum NotCreated {
    /// The credentials may not create items here; nothing was created.
    #[error("{tracker} denied the write")]
    Denied {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The tracker's explanation.
        #[source]
        source: Cause,
    },
    /// The tracker rejected the item; nothing was created.
    #[error("{tracker} refused the item")]
    Refused {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The tracker's explanation.
        #[source]
        source: Cause,
    },
    /// The request never reached the tracker.
    #[error("could not reach {tracker}")]
    Unsent {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// What failed.
        #[source]
        source: Cause,
    },
}

/// The tracker could not be searched for an earlier attempt's item.
#[derive(Debug, Error)]
#[error("could not search {tracker} for the earlier attempt")]
pub struct FindError {
    /// The tracker's name, as messages show it.
    pub tracker: &'static str,
    /// What failed.
    #[source]
    pub source: Cause,
}

/// The tracker could not be searched for an open item a caller marked.
#[derive(Debug, Error)]
#[error("could not search {tracker} for an open item TJ filed")]
pub struct MarkedError {
    /// The tracker's name, as messages show it.
    pub tracker: &'static str,
    /// What failed.
    #[source]
    pub source: Cause,
}

/// An item, as a listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The item's reference and address.
    pub item: Created,
    /// Its title in the tracker, whoever wrote it.
    pub title: String,
}

/// The tracker's items could not be listed.
#[derive(Debug, Error)]
#[error("could not list the items in {tracker}")]
pub struct ListError {
    /// The tracker's name, as messages show it.
    pub tracker: &'static str,
    /// What failed.
    #[source]
    pub source: Cause,
}

/// A work item could not be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The tracker has no such item, or not one this destination holds.
    #[error("{tracker} has no work item {item} here")]
    NotFound {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The item asked for.
        item: Reference,
    },
    /// Your credential may not read it.
    #[error("{tracker} denied reading {item}")]
    Denied {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The item asked for.
        item: Reference,
        /// The tracker's explanation.
        #[source]
        source: Cause,
    },
    /// The tracker couldn't be reached, or its reply couldn't be read.
    #[error("could not read {item} from {tracker}")]
    Unreachable {
        /// The tracker's name, as messages show it.
        tracker: &'static str,
        /// The item asked for.
        item: Reference,
        /// What failed.
        #[source]
        source: Cause,
    },
}

/// A work item's fields could not be written.
#[derive(Debug, Error)]
#[error("could not write {item}'s fields in {tracker}")]
pub struct EditError {
    /// The tracker's name, as messages show it.
    pub tracker: &'static str,
    /// The item.
    pub item: Reference,
    /// What failed.
    #[source]
    pub source: Cause,
}

/// The new item could not be linked to its parent; it remains recorded and the link is retried.
#[derive(Debug, Error)]
#[error("could not link it to its parent in {tracker}")]
pub struct LinkError {
    /// The tracker's name, as messages show it.
    pub tracker: &'static str,
    /// What failed.
    #[source]
    pub source: Cause,
}

/// A work-item system at one destination, such as GitHub Issues in a repository or Azure Boards
/// in a project. Each system is an adapter behind this one interface: it owns its API, where it
/// keeps each of a work item's fields, its own required fields, and the scoped reference of what
/// it creates, so another system is one more adapter.
pub trait Tracker {
    /// Where this adapter creates items.
    fn destination(&self) -> &Destination;

    /// Check the work item and its placement against the destination before it is sent: its
    /// declared fields and limits, that it can hold the item's type and priority, and that your
    /// credential can set them. It may read from the tracker and obtain a credential, so a
    /// request that cannot succeed is refused before an attempt is recorded.
    fn check(&self, item: &Item, placement: &Placement) -> Result<(), CheckError>;

    /// Send one create request, with every field of `item`.
    fn create(&self, item: &Item, placement: &Placement) -> Result<Created, SendError>;

    /// Find items with matching content at the destination created at or after `since`.
    /// These are candidates to inspect when the outcome of a create request is unknown.
    fn find(&self, item: &Item, since: DateTime<Utc>) -> Result<Vec<Created>, FindError>;

    /// The open items you created whose description holds `marker`, one word of ASCII
    /// letters and digits that a caller puts there to find its item again.
    fn open_marked(&self, marker: &str) -> Result<Vec<Created>, MarkedError>;

    /// Every open item at the destination, whoever created it and however. One missed would
    /// read as no such work, so a listing that can't be finished is an error.
    fn open(&self) -> Result<Vec<Listed>, ListError>;

    /// Every closed item at the destination that closed at or after `since`, or changed since
    /// then where the tracker doesn't say when an item closed. As with [`Self::open`], a listing
    /// that can't be finished is an error.
    fn closed_since(&self, since: DateTime<Utc>) -> Result<Vec<Listed>, ListError>;

    /// The work item `item` as the tracker holds it, unchecked.
    fn read(&self, item: &Reference) -> Result<Saved, ReadError>;

    /// Write every field of `to` onto `item`, keeping any label or tag TJ doesn't write for
    /// the repository's `parts`. Where the tracker keeps revisions, the write is refused unless
    /// the item is still at `read`, the revision TJ composed `to` from.
    fn edit(
        &self,
        item: &Reference,
        to: &Item,
        parts: &Parts,
        read: Option<Revision>,
    ) -> Result<(), EditError>;

    /// Make `parent` the parent of `item`. Succeeds when the link already exists.
    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError>;
}

/// Recorded requests could not be read, written or locked.
#[derive(Debug, Error)]
#[error("the item request store failed")]
pub struct StoreError(#[source] pub Cause);

impl StoreError {
    /// The adapter's own failure, kept as the source.
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }
}

/// The durable record of item requests, shared by every caller on this machine.
pub trait Requests {
    /// Held while one caller works on any request; released when dropped, including when the
    /// holder's process stops.
    type Guard;

    /// Wait until no other caller holds the requests.
    fn exclusive(&self) -> Result<Self::Guard, StoreError>;

    /// Hold the requests now, or `None` while another caller holds them.
    fn try_exclusive(&self) -> Result<Option<Self::Guard>, StoreError>;

    /// The recorded request with this id.
    fn request(&mut self, id: TypedUuid<Request>) -> Result<Option<Request>, StoreError>;

    /// The request that recorded this item, if any.
    fn owner(&mut self, item: &Reference) -> Result<Option<TypedUuid<Request>>, StoreError>;

    /// Insert or replace a request's record.
    fn record(&mut self, request: &Request) -> Result<(), StoreError>;
}
