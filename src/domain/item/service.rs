use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use display_full_error::DisplayFullErrorExt;
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    Created, Field, Found, Gap, Item, Mark, Mismatch, Placement, Progress, Request, Restore,
    ScopeError, Step, TransitionError,
    ports::{
        CheckError, EditError, FindError, LinkError, NotCreated, ReadError, Requests, SendError,
        StoreError, Tracker,
    },
};
use crate::domain::{part::Parts, tracker::Reference};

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
    /// What the item lacks, when TJ finished it without adding the fields it sent, as a repeat
    /// does since a person may have removed them: `tj item edit` adds them. Empty otherwise.
    pub lacks: Vec<Gap>,
    /// The `tj item edit` options that add back the marks among `lacks`.
    pub restore: Restore,
}

impl Outcome {
    /// The work item, open in its tracker.
    pub fn item(&self) -> Item {
        self.request
            .created()
            .expect("a completed request has created its item")
    }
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
    /// The work item does not meet the destination's rules, or the tracker could not confirm its
    /// parent or issue a credential; nothing was sent.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// The caller reused a request ID for a different destination or work item.
    #[error("item request {0} already identifies a different destination or work item")]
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
    /// The item was created and recorded, but reading it back, adding a field the tracker
    /// dropped or linking its parent failed; repeating the request retries only that.
    #[error("item request {request} created {item}")]
    Finish {
        /// The item request's id, to repeat or resolve it.
        request: TypedUuid<Request>,
        /// The recorded item.
        item: Reference,
        /// What failed.
        #[source]
        source: Box<FinishError>,
    },
}

/// A created item could not be finished.
#[derive(Debug, Error)]
pub enum FinishError {
    /// It could not be read back.
    #[error(transparent)]
    Read(ReadError),
    /// A field the tracker dropped could not be added.
    #[error(transparent)]
    Edit(EditError),
    /// It could not be linked to its parent.
    #[error(transparent)]
    Link(LinkError),
}

/// Read back what the tracker created as `sent`, add any field it dropped for the repository's
/// `parts` when this run `just_created` it, and link `parent`, returning what the item still
/// lacks. Only on the run that created it is an absent field one the tracker dropped. On a
/// repeat it may be one a person removed since, so TJ leaves the item as it is and says what it
/// lacks, as it does when a field reads back with another value than `sent`'s, or another
/// title or description, a person's change or another work item, such as one
/// `tj item resolve --created` named.
fn finish<T: Tracker + ?Sized>(
    tracker: &T,
    parts: &Parts,
    created: &Created,
    sent: &Item,
    parent: Option<&Reference>,
    just_created: bool,
) -> Result<(Vec<Gap>, Restore), FinishError> {
    let reference = created.reference();
    let saved = tracker.read(reference).map_err(FinishError::Read)?;
    let edit =
        just_created && saved.is_of(sent) && !saved.differs(sent, parts) && !saved.holds(sent);
    if edit {
        tracker
            .edit(reference, sent, parts, saved.revision)
            .map_err(FinishError::Edit)?;
    }
    if let Some(parent) = parent {
        tracker
            .link_parent(reference, parent)
            .map_err(FinishError::Link)?;
    }
    if edit {
        return Ok((Vec::new(), Restore::default()));
    }
    // Each mark sent and since gone is named, since a check alone reads no `needs:` mark as
    // needing none and no `broken` as not broken. Another work item's marks are its own.
    let lost = if saved.is_other_than(sent) {
        Vec::new()
    } else {
        saved.lost(sent, parts)
    };
    let restore = saved.restore(&lost, parts);
    let mut gaps = match saved.check(parts) {
        Found::Complete(_) => Vec::new(),
        Found::Incomplete(incomplete) => incomplete.gaps().to_vec(),
    };
    // The parts it affected are named in place of the field.
    if lost.iter().any(|mark| matches!(mark, Mark::Affects(_))) {
        gaps.retain(|gap| *gap != Gap::Missing(Field::Affects));
    }
    gaps.extend(lost.into_iter().map(Gap::Lost));
    Ok((gaps, restore))
}

impl Item {
    /// Create this work item at the tracker's destination, with `placement`, and retain an
    /// interrupted attempt for resolution. The returned request holds the work item, open.
    ///
    /// The request is recorded before the tracker is contacted, and the returned reference
    /// before any later step. Repeating the same request, from a restart or another caller,
    /// waits for any caller already working on it, then returns the recorded item, finishes a
    /// remaining step, or reports matching items for inspection. Only an explicit resolution
    /// can settle an unknown write. `parts` are those the repository lists, which say which
    /// labels or tags are TJ's when it adds a field the tracker dropped.
    pub fn submit<R: Requests, T: Tracker + ?Sized>(
        self,
        requests: &mut R,
        tracker: &T,
        parts: &Parts,
        placement: Placement,
        request_id: Option<TypedUuid<Request>>,
        clock: impl Fn() -> DateTime<Utc>,
    ) -> Result<Outcome, CreateError> {
        let destination = tracker.destination().clone();
        let id = request_id.unwrap_or_else(|| Request::id_for(&destination, &self, &placement));
        let read = |source| CreateError::Read {
            request: id,
            source,
        };
        let recorded = |source| CreateError::Record {
            request: id,
            source,
        };
        // The checks guard a send and can read from the tracker. A request already past its
        // send repeats without them, so its recorded result needs neither the network nor a
        // credential. A request recorded between this read and the lock was checked by its own
        // caller.
        let sent = requests
            .request(id)
            .map_err(read)?
            .is_some_and(|request| !matches!(request.progress(), Progress::Requested { .. }));
        if !sent {
            tracker.check(&self, &placement)?;
        }
        let _guard = requests.exclusive().map_err(CreateError::Lock)?;
        let (mut request, mut source) = match requests.request(id).map_err(read)? {
            Some(request)
                if request.destination() != &destination
                    || request.item() != &self
                    || request.placement() != &placement =>
            {
                return Err(CreateError::ConflictingRequest(id));
            }
            Some(request) => (request, Source::Recorded),
            None => {
                let request = Request::new(id, destination, self, placement, clock());
                requests.record(&request).map_err(recorded)?;
                (request, Source::Created)
            }
        };
        // Whether this run created the item, so a field it lacks was dropped by the tracker.
        let mut just_created = false;
        let mut lacks = Vec::new();
        let mut restore = Restore::default();
        loop {
            match request.step(clock()) {
                Step::Send(sending) => {
                    requests.record(sending.request()).map_err(recorded)?;
                    source = Source::Created;
                    let sent = sending.request();
                    match tracker.create(sent.item(), sent.placement()) {
                        Ok(item) => {
                            sending.created(item).map_err(|source| CreateError::Scope {
                                request: id,
                                source: Box::new(source),
                            })?;
                            just_created = true;
                        }
                        // Keep the attempt; the next pass consults the tracker's records.
                        Err(error @ SendError::Unknown { .. }) => {
                            sending.interrupted(&error.to_string_full());
                        }
                        Err(SendError::NotCreated(error)) => {
                            sending.refused(&error.to_string_full());
                            requests.record(&request).map_err(recorded)?;
                            return Err(CreateError::NotCreated {
                                request: id,
                                source: error,
                            });
                        }
                    }
                    requests.record(&request).map_err(recorded)?;
                }
                Step::Search { at, detail } => {
                    let found = tracker.find(request.item(), at - SKEW).map_err(|source| {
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
                Step::Finish(finishing) => {
                    let outcome = finish(
                        tracker,
                        parts,
                        finishing.item(),
                        finishing.sent(),
                        finishing.parent(),
                        just_created,
                    );
                    let outcome = outcome.map(|(gaps, marks)| {
                        lacks = gaps;
                        restore = marks;
                    });
                    if let Err(error) = outcome {
                        let item = finishing.item().reference().clone();
                        finishing.stalled(&error.to_string_full());
                        requests.record(&request).map_err(recorded)?;
                        return Err(CreateError::Finish {
                            request: id,
                            item,
                            source: Box::new(error),
                        });
                    }
                    finishing.finished();
                    requests.record(&request).map_err(recorded)?;
                }
                Step::Done => {
                    return Ok(Outcome {
                        request,
                        source,
                        lacks,
                        restore,
                    });
                }
            }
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
                .created_item(item)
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
