use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use display_full_error::DisplayFullErrorExt;
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    Created, Draft, Mismatch, Progress, Request, ScopeError, TransitionError,
    ports::{
        CheckError, FindError, LinkError, NotCreated, Requests, SendError, StoreError, Tracker,
    },
};
use crate::domain::tracker::Reference;

/// How far before an attempt the tracker is searched, for a tracker clock behind this machine's.
pub const SKEW: TimeDelta = TimeDelta::minutes(5);

/// How the request's item was established.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// This call's create request created it.
    Created,
    /// An earlier call had already recorded it.
    Recorded,
}

impl Source {
    /// The name reported to callers.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Recorded => "recorded",
        }
    }
}

/// A completed request and how its item was established.
#[derive(Debug)]
pub struct Outcome {
    /// The request, now complete, with its item.
    pub request: Request,
    /// Where its item came from.
    pub source: Source,
}

/// An attempt whose outcome the tracker's records could not establish.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Unresolved {
    /// When the attempt started.
    pub attempted: DateTime<Utc>,
    /// What interrupted it.
    pub detail: Option<String>,
    /// Items with matching content that no other request has recorded.
    pub candidates: Vec<Created>,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the outcome of the attempt at {} is unknown",
            self.attempted
        )?;
        if let Some(detail) = &self.detail {
            write!(f, " ({detail})")?;
        }
        if self.candidates.is_empty() {
            return write!(f, ". No matching items were found");
        }
        write!(f, ". Inspect")?;
        for item in &self.candidates {
            write!(f, " {}", item.reference())?;
            if let Some(url) = item.url() {
                write!(f, " <{url}>")?;
            }
        }
        Ok(())
    }
}

/// An item request could not be completed.
#[derive(Debug, Error)]
pub enum CreateError {
    /// The draft does not meet the destination's rules, or the tracker could not confirm its
    /// parent or issue a credential; nothing was sent.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// The caller reused a request ID for a different destination or draft.
    #[error("item request {0} already identifies a different destination or draft")]
    ConflictingRequest(TypedUuid<Request>),
    /// The recorded request could not be read.
    #[error("could not read item request {request}")]
    Read {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// Another caller's hold on the requests could not be waited for.
    #[error("could not wait for other item requests")]
    Lock(#[source] StoreError),
    /// Which request created a candidate item could not be read.
    #[error("could not read which item request created {item}")]
    Owner {
        /// The candidate item.
        item: Reference,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// The request's progress could not be recorded.
    #[error("could not record item request {request}")]
    Record {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// The tracker reported an item outside the request's tracker scope.
    #[error("item request {request} cannot record the item the tracker reported")]
    Scope {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Where the item is.
        #[source]
        source: Box<ScopeError>,
    },
    /// The tracker established that nothing was created; repeating the request tries again.
    #[error("item request {request} created nothing")]
    NotCreated {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why nothing was created.
        #[source]
        source: NotCreated,
    },
    /// The request may have created an item, but the tracker's records cannot establish it.
    #[error("item request {request} is unresolved: {unresolved}")]
    Unresolved {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// What is unknown.
        unresolved: Unresolved,
    },
    /// The tracker could not be searched for what an interrupted attempt created.
    #[error("item request {request} is unresolved")]
    Search {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why the search failed.
        #[source]
        source: FindError,
    },
    /// The item was created and recorded, but its parent link failed; repeating the request
    /// retries only the link.
    #[error("item request {request} created {item}")]
    Link {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// The recorded item.
        item: Reference,
        /// Why the link failed.
        #[source]
        source: LinkError,
    },
}

/// Create the draft at the tracker's destination and retain an interrupted attempt for resolution.
///
/// The request is recorded before the tracker is contacted, and the returned reference before
/// any later step. Repeating the same request, from a restart or another caller, waits for any
/// caller already working on it, then returns the recorded item, finishes a remaining step, or
/// reports matching items for inspection. Only an explicit resolution can settle an unknown write.
pub fn create<R: Requests, T: Tracker + ?Sized>(
    requests: &mut R,
    tracker: &T,
    draft: Draft,
    request_id: Option<TypedUuid<Request>>,
    clock: impl Fn() -> DateTime<Utc>,
) -> Result<Outcome, CreateError> {
    let destination = tracker.destination().clone();
    let id = request_id.unwrap_or_else(|| Request::id_for(&destination, &draft));
    let read = |source| CreateError::Read {
        request: id,
        source,
    };
    let recorded = |source| CreateError::Record {
        request: id,
        source,
    };
    // The checks guard a send and can read from the tracker. A request already past its send
    // repeats without them, so its recorded result needs neither the network nor a credential.
    // A request recorded between this read and the lock was checked by its own caller.
    let sent = requests
        .request(id)
        .map_err(read)?
        .is_some_and(|request| !matches!(request.progress(), Progress::Requested { .. }));
    if !sent {
        tracker.check(&draft)?;
    }
    let _guard = requests.exclusive().map_err(CreateError::Lock)?;
    let (mut request, mut source) = match requests.request(id).map_err(read)? {
        Some(request) if request.destination() != &destination || request.draft() != &draft => {
            return Err(CreateError::ConflictingRequest(id));
        }
        Some(request) => (request, Source::Recorded),
        None => {
            let request = Request::new(id, destination, draft, clock());
            requests.record(&request).map_err(recorded)?;
            (request, Source::Created)
        }
    };
    loop {
        match request.progress().clone() {
            Progress::Requested { .. } => {
                request
                    .attempt(clock())
                    .expect("a requested request can be attempted");
                requests.record(&request).map_err(recorded)?;
                source = Source::Created;
                match tracker.create(request.draft()) {
                    Ok(item) => {
                        request.created(item).map_err(|error| match error {
                            Mismatch::Scope(source) => CreateError::Scope {
                                request: id,
                                source: Box::new(source),
                            },
                            Mismatch::Recorded { .. } => {
                                unreachable!("an attempted request has no item yet")
                            }
                        })?;
                    }
                    // Keep the attempt; the next pass consults the tracker's records.
                    Err(error @ SendError::Unknown { .. }) => request
                        .interrupted(&error.to_string_full())
                        .expect("an attempted request can be interrupted"),
                    Err(SendError::NotCreated(error)) => {
                        request
                            .refused(&error.to_string_full())
                            .expect("an attempted request can be refused");
                        requests.record(&request).map_err(recorded)?;
                        return Err(CreateError::NotCreated {
                            request: id,
                            source: error,
                        });
                    }
                }
                requests.record(&request).map_err(recorded)?;
            }
            Progress::Attempted { at, detail } => {
                let found = tracker.find(request.draft(), at - SKEW).map_err(|source| {
                    CreateError::Search {
                        request: id,
                        source,
                    }
                })?;
                let mut candidates = Vec::new();
                for item in found {
                    if requests
                        .owner(item.reference())
                        .map_err(|source| CreateError::Owner {
                            item: item.reference().clone(),
                            source,
                        })?
                        .is_none_or(|owner| owner == id)
                    {
                        candidates.push(item);
                    }
                }
                return Err(CreateError::Unresolved {
                    request: id,
                    unresolved: Unresolved {
                        attempted: at,
                        detail,
                        candidates,
                    },
                });
            }
            Progress::Created { item, .. } => {
                if let Some(parent) = request.draft().parent().cloned()
                    && let Err(error) = tracker.link_parent(item.reference(), &parent)
                {
                    request
                        .stalled(&error.to_string_full())
                        .expect("a created request can stall");
                    requests.record(&request).map_err(recorded)?;
                    return Err(CreateError::Link {
                        request: id,
                        item: item.reference().clone(),
                        source: error,
                    });
                }
                request.complete().expect("a created request can complete");
                requests.record(&request).map_err(recorded)?;
            }
            Progress::Complete { .. } => return Ok(Outcome { request, source }),
        }
    }
}

/// A decision about an unresolved request, made after inspecting the tracker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Resolution {
    /// The request created this item.
    Created(Created),
    /// The request created nothing, so repeating it may send it again.
    Absent,
}

/// A request could not be resolved.
#[derive(Debug, Error)]
pub enum ResolveError {
    /// No request has this id.
    #[error("no item request {0} is recorded")]
    Unknown(TypedUuid<Request>),
    /// Another request already recorded the item.
    #[error("{item} is already recorded by item request {owner}")]
    Owned {
        /// The item's scoped reference.
        item: Reference,
        /// The request that recorded it.
        owner: TypedUuid<Request>,
    },
    /// Another caller's hold on the requests could not be waited for.
    #[error("could not wait for other item requests")]
    Lock(#[source] StoreError),
    /// Which request created the item could not be read.
    #[error("could not read which item request created {item}")]
    Owner {
        /// The item's scoped reference.
        item: Reference,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// The recorded requests could not be read.
    #[error("could not read item request {request}")]
    Read {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// The resolution could not be recorded.
    #[error("could not record item request {request}")]
    Record {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// Why.
        #[source]
        source: StoreError,
    },
    /// The item cannot be the one the request created.
    #[error("item request {request} cannot record {item}")]
    Mismatch {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// The item's scoped reference.
        item: Reference,
        /// Why it cannot be the request's own.
        #[source]
        source: Box<Mismatch>,
    },
    /// The request cannot accept this resolution in its current state.
    #[error("item request {request} cannot be resolved")]
    Transition {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// The refused change.
        #[source]
        source: TransitionError,
    },
}

/// Record what an inspection of the tracker established about a request.
pub fn resolve<R: Requests>(
    requests: &mut R,
    id: TypedUuid<Request>,
    resolution: Resolution,
) -> Result<Request, ResolveError> {
    let read = |source| ResolveError::Read {
        request: id,
        source,
    };
    let refused = |source| ResolveError::Transition {
        request: id,
        source,
    };
    let _guard = requests.exclusive().map_err(ResolveError::Lock)?;
    let mut request = requests
        .request(id)
        .map_err(read)?
        .ok_or(ResolveError::Unknown(id))?;
    match resolution {
        Resolution::Absent => request.absent().map_err(refused)?,
        Resolution::Created(item) => {
            if let Some(owner) =
                requests
                    .owner(item.reference())
                    .map_err(|source| ResolveError::Owner {
                        item: item.reference().clone(),
                        source,
                    })?
                && owner != id
            {
                return Err(ResolveError::Owned {
                    item: item.reference().clone(),
                    owner,
                });
            }
            let reference = item.reference().clone();
            request
                .created(item)
                .map_err(|source| ResolveError::Mismatch {
                    request: id,
                    item: reference,
                    source: Box::new(source),
                })?;
        }
    }
    requests
        .record(&request)
        .map_err(|source| ResolveError::Record {
            request: id,
            source,
        })?;
    Ok(request)
}
