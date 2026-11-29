use std::error::Error;

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Created, Destination, Draft, Request, RequestId};
use crate::domain::tracker::Reference;

/// The draft cannot be sent: it breaks the destination's rules, its parent is missing or
/// unconfirmed, or no credential is available. Nothing was sent.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CheckError {
    /// Declared fields are missing or have values the destination does not accept.
    #[error("{tracker} requires {}", .usage.join(" "))]
    Missing {
        /// The tracker.
        tracker: &'static str,
        /// How to supply each missing or invalid field, such as `--field area=<a|b>`.
        usage: Vec<String>,
    },
    /// Fields the destination does not declare.
    #[error("{tracker} declares no field {}", .names.join(", "))]
    Undeclared {
        /// The tracker.
        tracker: &'static str,
        /// The undeclared names.
        names: Vec<String>,
    },
    /// The title is longer than the tracker accepts.
    #[error("{tracker} titles are at most {limit} characters")]
    TitleLength {
        /// The tracker.
        tracker: &'static str,
        /// Its limit.
        limit: usize,
    },
    /// The parent is not an item this destination can link, or does not exist.
    #[error("{parent} cannot be the parent of a new {tracker} item in this destination")]
    Parent {
        /// The tracker.
        tracker: &'static str,
        /// The rejected parent.
        parent: Reference,
    },
    /// The tracker could not be asked whether the parent exists; nothing was recorded or sent.
    #[error("could not confirm the parent in {tracker}: {message}")]
    Unconfirmed {
        /// The tracker.
        tracker: &'static str,
        /// Why.
        message: String,
    },
    /// No credential for the tracker could be obtained; nothing was recorded or sent.
    #[error("no {tracker} credential is available: {message}")]
    Credential {
        /// The tracker.
        tracker: &'static str,
        /// Why.
        message: String,
    },
}

/// A create request failed. Only [`SendError::Unknown`] can have created an item.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SendError {
    /// The credentials may not create items here; nothing was created.
    #[error("{tracker} denied the write: {message}")]
    Denied {
        /// The tracker.
        tracker: &'static str,
        /// The tracker's explanation.
        message: String,
    },
    /// The tracker rejected the item; nothing was created.
    #[error("{tracker} refused the item: {message}")]
    Refused {
        /// The tracker.
        tracker: &'static str,
        /// The tracker's explanation.
        message: String,
    },
    /// The request never reached the tracker.
    #[error("could not reach {tracker}: {message}")]
    Unsent {
        /// The tracker.
        tracker: &'static str,
        /// What failed.
        message: String,
    },
    /// The request may have reached the tracker, but its reply was lost.
    #[error("the reply from {tracker} was lost: {message}")]
    Unknown {
        /// The tracker.
        tracker: &'static str,
        /// What interrupted the reply.
        message: String,
    },
}

/// The tracker could not be searched for an earlier attempt's item.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("could not search {tracker} for the earlier attempt: {message}")]
pub struct FindError {
    /// The tracker.
    pub tracker: &'static str,
    /// What failed.
    pub message: String,
}

/// The new item could not be linked to its parent; it remains recorded and the link is retried.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("could not link it to its parent in {tracker}: {message}")]
pub struct LinkError {
    /// The tracker.
    pub tracker: &'static str,
    /// What failed.
    pub message: String,
}

/// A tracker that can create items at one destination. Each tracker's adapter owns its API,
/// required fields and the scoped reference of what it creates.
pub trait Tracker {
    /// Where this adapter creates items.
    fn destination(&self) -> &Destination;

    /// Check the draft against the destination's declared fields and limits before it is sent. It
    /// may read the parent from the tracker and obtain a credential, so a request that cannot
    /// succeed is refused before an attempt is recorded.
    fn check(&self, draft: &Draft) -> Result<(), CheckError>;

    /// Send one create request.
    fn create(&self, draft: &Draft) -> Result<Created, SendError>;

    /// Find items with matching content at the destination created at or after `since`.
    /// These are candidates to inspect when the outcome of a create request is unknown.
    fn find(&self, draft: &Draft, since: DateTime<Utc>) -> Result<Vec<Created>, FindError>;

    /// Make `parent` the parent of `item`. Succeeds when the link already exists.
    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError>;
}

/// Recorded requests could not be read, written or locked.
#[derive(Debug, Error)]
#[error("item request store: {0}")]
pub struct StoreError(#[source] pub Box<dyn Error + Send + Sync>);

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

    /// The recorded request with this id.
    fn request(&mut self, id: RequestId) -> Result<Option<Request>, StoreError>;

    /// The request that recorded this item, if any.
    fn owner(&mut self, item: &Reference) -> Result<Option<RequestId>, StoreError>;

    /// Insert or replace a request's record.
    fn record(&mut self, request: &Request) -> Result<(), StoreError>;
}
