use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use thiserror::Error;

use super::{
    Created, Draft, Progress, Request, RequestId, TransitionError,
    ports::{CheckError, FindError, LinkError, Requests, SendError, StoreError, Tracker},
};

/// How long after an interrupted attempt started the tracker may still create its item. Until
/// then, finding no matching item cannot establish that the attempt created nothing.
pub const SETTLE: TimeDelta = TimeDelta::minutes(3);

/// How far before an attempt the tracker is searched, for a tracker clock behind this machine's.
pub const SKEW: TimeDelta = TimeDelta::minutes(5);

/// How the request's item was established.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// This call's create request created it.
    Created,
    /// An earlier call had already recorded it.
    Recorded,
    /// The tracker's records showed that an interrupted attempt created it.
    Recovered,
}

impl Source {
    /// The name reported to callers.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Recorded => "recorded",
            Self::Recovered => "recovered",
        }
    }
}

/// A completed request and how its item was established.
#[derive(Debug)]
pub struct Outcome {
    /// The complete request.
    pub request: Request,
    /// Where its item came from.
    pub source: Source,
}

/// Why an attempt's outcome could not be established.
#[derive(Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// No matching item exists yet, but the interrupted attempt could still create one.
    Settling {
        /// When the attempt started.
        attempted: DateTime<Utc>,
        /// When finding nothing will establish that the attempt created nothing.
        retry_after: DateTime<Utc>,
        /// What interrupted it.
        detail: Option<String>,
    },
    /// Several items match the request.
    Ambiguous {
        /// The matching items no other request recorded.
        candidates: Vec<Created>,
    },
    /// The tracker could not be searched.
    Search(FindError),
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settling {
                attempted,
                retry_after,
                detail,
            } => {
                write!(
                    f,
                    "an attempt at {attempted} may still create the item and no matching item exists yet; retry after {retry_after}"
                )?;
                if let Some(detail) = detail {
                    write!(f, " ({detail})")?;
                }
                Ok(())
            }
            Self::Ambiguous { candidates } => {
                let found: Vec<String> = candidates
                    .iter()
                    .map(|item| match item.url() {
                        Some(url) => format!("{} <{url}>", item.reference()),
                        None => item.reference().to_string(),
                    })
                    .collect();
                write!(
                    f,
                    "{} items match the request: {}",
                    found.len(),
                    found.join(", ")
                )
            }
            Self::Search(error) => error.fmt(f),
        }
    }
}

/// An item request could not be completed.
#[derive(Debug, Error)]
pub enum CreateError {
    /// The draft does not meet the destination's rules; nothing was recorded or sent.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// The caller reused a request ID for a different destination or draft.
    #[error("item request {0} already identifies a different destination or draft")]
    ConflictingRequest(RequestId),
    /// The request record could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The recorded request cannot make the next change.
    #[error(transparent)]
    Transition(#[from] TransitionError),
    /// The tracker established that nothing was created; repeating the request tries again.
    #[error("item request {request} created nothing: {source}")]
    NotCreated {
        /// The request.
        request: RequestId,
        /// Why nothing was created.
        source: SendError,
    },
    /// The request may have created an item, but the tracker's records cannot establish it.
    #[error("item request {request} is unresolved: {reason}")]
    Unresolved {
        /// The request.
        request: RequestId,
        /// What is unknown.
        reason: Unresolved,
    },
    /// The item was created and recorded, but its parent link failed; repeating the request
    /// retries only the link.
    #[error("item request {request} created {item}, but {source}")]
    Link {
        /// The request.
        request: RequestId,
        /// The recorded item.
        item: String,
        /// Why the link failed.
        source: LinkError,
    },
}

fn record_item<R: Requests>(
    requests: &mut R,
    request: &mut Request,
    item: Created,
) -> Result<(), CreateError> {
    request.created(item)?;
    requests.record(request)?;
    Ok(())
}

/// Create the draft at the tracker's destination exactly once.
///
/// The request is recorded before the tracker is contacted, and the returned reference before
/// any later step. Repeating the same request, from a restart or another caller, waits for any
/// caller already working on it, then returns the recorded item, finishes a remaining step, or
/// establishes an interrupted attempt's outcome from the tracker's records before sending again.
pub fn create<R: Requests, T: Tracker>(
    requests: &mut R,
    tracker: &T,
    draft: Draft,
    request_id: Option<RequestId>,
    clock: &dyn Fn() -> DateTime<Utc>,
) -> Result<Outcome, CreateError> {
    tracker.check(&draft)?;
    let destination = tracker.destination().clone();
    let id = request_id.unwrap_or_else(|| RequestId::of(&destination, &draft));
    let _guard = requests.exclusive()?;
    let (mut request, mut source) = match requests.request(id)? {
        Some(request) if request.destination() != &destination || request.draft() != &draft => {
            return Err(CreateError::ConflictingRequest(id));
        }
        Some(request) => (request, Source::Recorded),
        None => {
            let request = Request::new(id, destination, draft, clock());
            requests.record(&request)?;
            (request, Source::Created)
        }
    };
    loop {
        match request.progress().clone() {
            Progress::Requested { .. } => {
                request.attempt(clock())?;
                requests.record(&request)?;
                source = Source::Created;
                match tracker.create(request.draft()) {
                    Ok(item) => record_item(requests, &mut request, item)?,
                    Err(error @ SendError::Unknown { .. }) => {
                        // Keep the attempt; the next pass consults the tracker's records.
                        request.interrupted(&error.to_string())?;
                        requests.record(&request)?;
                    }
                    Err(error) => {
                        request.refused(&error.to_string())?;
                        requests.record(&request)?;
                        return Err(CreateError::NotCreated {
                            request: id,
                            source: error,
                        });
                    }
                }
            }
            Progress::Attempted { at, detail } => {
                let unresolved = |reason| CreateError::Unresolved {
                    request: id,
                    reason,
                };
                let found = tracker
                    .find(request.draft(), at - SKEW)
                    .map_err(|error| unresolved(Unresolved::Search(error)))?;
                let mut candidates = Vec::new();
                for item in found {
                    if requests
                        .owner(item.reference())?
                        .is_none_or(|owner| owner == id)
                    {
                        candidates.push(item);
                    }
                }
                match candidates.len() {
                    1 => {
                        record_item(requests, &mut request, candidates.remove(0))?;
                        source = Source::Recovered;
                    }
                    0 if clock() >= at + SETTLE => {
                        request.absent()?;
                        requests.record(&request)?;
                    }
                    0 => {
                        return Err(unresolved(Unresolved::Settling {
                            attempted: at,
                            retry_after: at + SETTLE,
                            detail,
                        }));
                    }
                    _ => return Err(unresolved(Unresolved::Ambiguous { candidates })),
                }
            }
            Progress::Created { item, .. } => {
                if let Some(parent) = request.draft().parent().cloned() {
                    if let Err(error) = tracker.link_parent(item.reference(), &parent) {
                        request.stalled(&error.to_string())?;
                        requests.record(&request)?;
                        return Err(CreateError::Link {
                            request: id,
                            item: item.reference().to_string(),
                            source: error,
                        });
                    }
                }
                request.complete()?;
                requests.record(&request)?;
            }
            Progress::Complete { .. } => return Ok(Outcome { request, source }),
        }
    }
}

/// A decision about an unresolved request, made after inspecting the tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    Unknown(RequestId),
    /// Another request already recorded the item.
    #[error("{item} is already recorded by item request {owner}")]
    Owned {
        /// The item.
        item: String,
        /// The request that recorded it.
        owner: RequestId,
    },
    /// The caller reused a request ID for a different destination or draft.
    #[error("item request {0} already identifies a different destination or draft")]
    ConflictingRequest(RequestId),
    /// The request record could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The request cannot accept this resolution in its current state.
    #[error(transparent)]
    Transition(#[from] TransitionError),
}

/// Record what an inspection of the tracker established about a request.
pub fn resolve<R: Requests>(
    requests: &mut R,
    id: RequestId,
    resolution: Resolution,
) -> Result<Request, ResolveError> {
    let _guard = requests.exclusive()?;
    let mut request = requests.request(id)?.ok_or(ResolveError::Unknown(id))?;
    match resolution {
        Resolution::Absent => request.absent()?,
        Resolution::Created(item) => {
            if let Some(owner) = requests.owner(item.reference())?
                && owner != id
            {
                return Err(ResolveError::Owned {
                    item: item.reference().to_string(),
                    owner,
                });
            }
            request.created(item)?;
        }
    }
    requests.record(&request)?;
    Ok(request)
}
