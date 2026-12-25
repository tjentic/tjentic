//! Waits on linked pull requests: binding them, their eligibility and saves, and the review
//! notices they record, claimed for one submission each and finished with its receipt.

use std::path::Path;

use diesel::{
    BoolExpressionMethods, ExpressionMethods, IntoSql, NullableExpressionMethods,
    OptionalExtension, QueryDsl, RunQueryDsl, SelectableHelper,
    dsl::{case_when, exists, select},
    sql_types::{Nullable, Text},
    sqlite::SqliteConnection,
    upsert::excluded,
};
use thiserror::Error;

use super::{
    ReadError, SqliteConnectionExt, StorageError, Store, hex, lower, randomblob,
    rows::{self, Pending, Scan, WaitRow},
    schema::{self, pr_decisions, pr_waits},
    sessions::Tables,
};
use crate::{
    domain::{
        client::Client,
        delivery::{self, Failure, Notice, Submission},
        forge::IssueRef,
        id::Id,
        item::handoff::{self, Work},
        message::{Message, ports::PendingError},
        owner::Owner,
        session::Handle,
        tracker::Reference,
        wait::{
            self, Candidate, Condition, DecisionKind, Event, ItemName, ItemState, ReplaceError,
            Wait,
        },
    },
    worktree::Worktree,
};

/// Registration failed before binding the accepted revision.
#[derive(Debug, Error)]
pub enum BindError {
    /// The existing wait cannot accept the owner's new candidate.
    #[error(transparent)]
    Replacement(#[from] ReplaceError),

    /// One of the records could not be written.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// A stored identity or generation cannot be used.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// This name already belongs to another owner in the checkout.
    #[error("this item belongs to a different owner or worktree")]
    Owner,
    /// The item waits for the recipient of an offer, whose work it becomes.
    #[error("this item has an offer waiting, transfer {0}: cancel that first")]
    Offered(String),
    /// The directory identity no longer matches the binding.
    #[error("the registered Git worktree has been replaced")]
    Worktree,
    /// The store keeps paths as text, so they must be valid UTF-8.
    #[error("registered workflow paths must be valid UTF-8")]
    Path,
    /// The existing issue, owner, condition or closed item prevents this registration.
    #[error("registration conflicts with the existing issue, owner, wait condition or closed item")]
    Candidate,
}

/// What waited for a session, claimed for one delivery.
#[derive(Debug, Default)]
pub struct Claimed {
    /// Each review notice with its claim.
    pub notices: Vec<(Notice, Claim)>,
    /// The messages.
    pub messages: Vec<Message>,
}

/// An owner's pending review notices and messages could not be claimed.
#[derive(Debug, Error)]
pub enum ClaimError {
    /// The pending notices could not be read.
    #[error("cannot read the session's pending review notices")]
    Read(#[source] ReadError),
    /// The pending messages could not be read.
    #[error("cannot read the session's pending messages")]
    Messages(#[source] PendingError),
    /// The claims could not be recorded.
    #[error("cannot claim the session's pending review notices and messages")]
    Write(#[source] StorageError),
}

/// Finishing a native submission requires the same claim that authorised it.
#[derive(Debug, Error)]
pub enum FinishError {
    /// No receipt was recorded.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// The decision no longer has the supplied active claim.
    #[error("the delivery claim no longer owns the decision")]
    LostClaim,
}

/// Registration inputs verified by the command, native host and Git.
pub struct Binding<'a> {
    /// Worktree-scoped display name.
    pub item: &'a ItemName,
    /// Tracker issue authorising the wait.
    pub issue: &'a IssueRef,
    /// The candidate accepted against the local checkout.
    pub candidate: &'a Candidate,
    /// The exact native conversation and profile.
    pub owner: &'a Owner,
    /// The Git directory and filesystem identity verified at registration.
    pub worktree: &'a Worktree,
    /// Items of conversations that `owner` goes on with, which become `owner`'s with it.
    pub passed: &'a [Work],
}

/// Exclusive right to finish a single submission attempt.
#[derive(Debug)]
pub struct Claim {
    id: Id<Notice>,
    token: String,
}

impl Claim {
    /// Claim `notice` in the caller's transaction. `None` once it can't be delivered: it isn't
    /// pending, or its wait isn't eligible at its generation for its owner.
    fn take(tx: &mut SqliteConnection, notice: &Notice) -> Result<Option<Self>, StorageError> {
        let owner = notice.owner();
        let token: Option<Option<String>> = diesel::update(pr_decisions::table)
            .filter(pr_decisions::id.eq(i64::try_from(notice.id().get())?))
            .filter(pr_decisions::item.eq(notice.item_key().as_str()))
            .filter(pr_decisions::pr.eq(notice.pr().as_str()))
            .filter(pr_decisions::revision.eq(notice.revision().as_str()))
            .filter(pr_decisions::host.eq(owner.client().as_str()))
            .filter(pr_decisions::profile.eq(owner.profile_str()))
            .filter(pr_decisions::thread.eq(owner.thread().to_string()))
            .filter(pr_decisions::kind.eq(DecisionKind::Review.as_str()))
            .filter(pr_decisions::delivery.eq(delivery::State::Pending.as_str()))
            .filter(exists(
                pr_waits::table
                    .filter(pr_waits::item.eq(pr_decisions::item))
                    .filter(pr_waits::generation.eq(pr_decisions::generation))
                    .filter(pr_waits::pr.eq(pr_decisions::pr))
                    .filter(pr_waits::revision.eq(pr_decisions::revision))
                    .filter(pr_waits::host.eq(pr_decisions::host))
                    .filter(pr_waits::profile.eq(pr_decisions::profile))
                    .filter(pr_waits::thread.eq(pr_decisions::thread))
                    .filter(rows::eligible()),
            ))
            .set((
                pr_decisions::delivery.eq(delivery::State::Dispatching.as_str()),
                pr_decisions::dispatch_token.eq(lower(hex(randomblob(16_i64))).nullable()),
            ))
            .returning(pr_decisions::dispatch_token)
            .get_result(tx)
            .optional()?;
        Ok(token.flatten().map(|token| Self {
            id: notice.id(),
            token,
        }))
    }
}

/// Whether the current binding still authorised this observation at commit time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SaveOutcome {
    /// The observed transitions are durable.
    Saved,
    /// Eligibility changed; none of the aggregate's outstanding transitions were saved.
    Ineligible,
}

impl Store {
    /// Make `item`, with its wait, `to`'s, unless it has another owner by now.
    fn pass_on(tx: &mut SqliteConnection, item: &Work, to: &Owner) -> Result<(), StorageError> {
        let from = item.owner().map(|owner| owner.native_id().to_string());
        let (host, thread) = (to.client().as_str(), to.thread().to_string());
        diesel::update(
            schema::items::table
                .find(item.key())
                .filter(schema::items::thread.nullable().eq(&from)),
        )
        .set((
            schema::items::host.eq(host),
            schema::items::thread.eq(&thread),
        ))
        .execute(tx)?;
        diesel::update(
            pr_waits::table
                .find(item.key())
                .filter(pr_waits::thread.nullable().eq(&from)),
        )
        .set((
            pr_waits::host.eq(host),
            pr_waits::profile.eq(to.profile_str()),
            pr_waits::thread.eq(&thread),
        ))
        .execute(tx)?;
        Ok(())
    }

    /// Register this exact item, owner, checkout, and accepted Git revision.
    pub fn bind(&mut self, b: &Binding<'_>) -> Result<Wait, BindError> {
        use schema::worktree_ids;
        let root = b.worktree.root().to_str().ok_or(BindError::Path)?;
        let git_dir = b.worktree.git_dir().to_str().ok_or(BindError::Path)?;
        let profile = b.owner.profile_str();
        let host = b.owner.client().as_str();
        let thread = b.owner.thread().to_string();
        self.connection.write(
            |e| BindError::Storage(e.into()),
            |tx| {
                for item in b.passed {
                    Self::pass_on(tx, item, b.owner)?;
                }
                diesel::insert_into(schema::items::table)
                    .values((
                        schema::items::id.eq(lower(hex(randomblob(16_i64)))),
                        schema::items::name.eq(b.item.as_str()),
                        schema::items::thread.eq(&thread),
                        schema::items::worktree.eq(root),
                        schema::items::git_dir.eq(git_dir),
                        schema::items::host.eq(host),
                    ))
                    .on_conflict((schema::items::worktree, schema::items::name))
                    .do_nothing()
                    .execute(tx)
                    .map_err(StorageError::from)?;
                let (key, bound_git_dir): (String, String) = schema::items::table
                    .filter(schema::items::name.eq(b.item.as_str()))
                    .filter(schema::items::thread.eq(&thread))
                    .filter(schema::items::worktree.eq(root))
                    .filter(schema::items::host.eq(host))
                    .select((schema::items::id, schema::items::git_dir))
                    .first(tx)
                    .optional()
                    .map_err(StorageError::from)?
                    .ok_or(BindError::Owner)?;
                if Path::new(&bound_git_dir) != b.worktree.git_dir() {
                    return Err(BindError::Worktree);
                }
                let offered: Option<String> = schema::transfers::table
                    .filter(schema::transfers::item.eq(&key))
                    .filter(schema::transfers::state.eq(handoff::State::Offered.to_string()))
                    .select(schema::transfers::id)
                    .first(tx)
                    .optional()
                    .map_err(StorageError::from)?;
                if let Some(transfer) = offered {
                    return Err(BindError::Offered(transfer));
                }
                let device = b.worktree.device().to_string();
                let inode = b.worktree.inode().to_string();
                diesel::insert_into(worktree_ids::table)
                    .values((
                        worktree_ids::item.eq(&key),
                        worktree_ids::device.eq(&device),
                        worktree_ids::inode.eq(&inode),
                    ))
                    .on_conflict(worktree_ids::item)
                    .do_nothing()
                    .execute(tx)
                    .map_err(StorageError::from)?;
                let matches: bool = worktree_ids::table
                    .filter(worktree_ids::item.eq(&key))
                    .select(
                        worktree_ids::device
                            .eq(&device)
                            .and(worktree_ids::inode.eq(&inode)),
                    )
                    .first(tx)
                    .map_err(StorageError::from)?;
                if !matches {
                    return Err(BindError::Worktree);
                }
                // Rebinding keeps the wait's condition and issue, and moves a wait awaiting a new owner
                // back to pending.
                let upsert = diesel::insert_into(pr_waits::table)
                    .values((
                        pr_waits::item.eq(&key),
                        pr_waits::issue.eq(b.issue.as_str()),
                        pr_waits::pr.eq(b.candidate.pr().as_str()),
                        pr_waits::revision.eq(b.candidate.revision().as_str()),
                        pr_waits::host.eq(host),
                        pr_waits::profile.eq(profile),
                        pr_waits::thread.eq(&thread),
                    ))
                    .on_conflict(pr_waits::item)
                    .do_update()
                    .set((
                        pr_waits::host.eq(excluded(pr_waits::host)),
                        pr_waits::profile.eq(excluded(pr_waits::profile)),
                        pr_waits::thread.eq(excluded(pr_waits::thread)),
                        pr_waits::state.eq(case_when(
                            pr_waits::state.eq(wait::State::Rebind.as_str()),
                            wait::State::Pending.as_str().into_sql::<Text>(),
                        )
                        .otherwise(pr_waits::state)),
                        pr_waits::last_error.eq(None::<String>),
                    ));
                // `DO UPDATE ... WHERE`: the conflicting wait changes only for the same issue and
                // condition, and only when it awaits a new owner or already has this one.
                let changed = diesel::query_dsl::methods::FilterDsl::filter(
                    upsert,
                    pr_waits::condition
                        .eq(Condition::Merged.as_str())
                        .and(pr_waits::issue.eq(excluded(pr_waits::issue)))
                        .and(
                            pr_waits::state
                                .eq(wait::State::Rebind.as_str())
                                .or(pr_waits::host
                                    .eq(excluded(pr_waits::host))
                                    .and(pr_waits::profile.eq(excluded(pr_waits::profile)))
                                    .and(pr_waits::thread.eq(excluded(pr_waits::thread)))),
                        ),
                )
                .execute(tx)
                .map_err(StorageError::from)?;
                if changed != 1 {
                    return Err(BindError::Candidate);
                }
                let row: WaitRow = pr_waits::table
                    .filter(pr_waits::item.eq(&key))
                    .select(WaitRow::as_select())
                    .first(tx)
                    .map_err(StorageError::from)?;
                let mut wait = Wait::try_from(row)?;
                let previous = wait.generation();
                wait.replace_candidate(b.candidate)?;
                if wait.generation() != previous {
                    let updated = diesel::update(pr_waits::table)
                        .filter(pr_waits::item.eq(&key))
                        .filter(
                            pr_waits::generation
                                .eq(i64::try_from(previous).map_err(StorageError::from)?),
                        )
                        .filter(exists(
                            schema::items::table
                                .filter(schema::items::id.eq(&key))
                                .filter(schema::items::state.eq(ItemState::Open.as_str())),
                        ))
                        .set((
                            pr_waits::pr.eq(wait.pr().as_str()),
                            pr_waits::revision.eq(wait.revision().as_str()),
                            pr_waits::generation
                                .eq(i64::try_from(wait.generation()).map_err(StorageError::from)?),
                        ))
                        .execute(tx)
                        .map_err(StorageError::from)?;
                    if updated != 1 {
                        return Err(BindError::Candidate);
                    }
                }
                Ok(wait)
            },
        )
    }

    /// Check the durable closeout for precisely this PR and revision.
    pub fn has_closeout(&mut self, wait: &Wait) -> Result<bool, StorageError> {
        select(exists(
            pr_decisions::table
                .filter(pr_decisions::item.eq(wait.item().as_str()))
                .filter(pr_decisions::pr.eq(wait.pr().as_str()))
                .filter(pr_decisions::revision.eq(wait.revision().as_str()))
                .filter(pr_decisions::kind.eq(DecisionKind::Closeout.as_str())),
        ))
        .get_result(&mut self.connection)
        .map_err(StorageError::from)
    }

    /// Read pending waits, including held work that may become eligible again.
    pub fn waits(&mut self) -> Result<Vec<Wait>, ReadError> {
        Ok(self
            .pending(None, None)?
            .into_iter()
            .map(|r| r.wait)
            .collect())
    }

    fn pending(
        &mut self,
        host: Option<Client>,
        owner: Option<&Owner>,
    ) -> Result<Vec<Pending>, ReadError> {
        let first = Scan::read(&mut self.connection, host, owner)?;
        if first.errors.is_empty() {
            return Ok(first.pending);
        }
        // Recheck after acquiring the writer; another process may have repaired or rebound the item.
        self.connection.write(ReadError::from, |tx| {
            let current = Scan::read(tx, host, owner)?;
            for (id, error) in current.errors {
                diesel::update(pr_waits::table)
                    .filter(rows::ScanRow::wait_id().eq(id))
                    .set(pr_waits::last_error.eq(error))
                    .execute(tx)?;
            }
            Ok(current.pending)
        })
    }

    /// Record a transient observation error only if the binding is still current.
    pub fn record_error(&mut self, wait: &Wait, error: &str) -> Result<(), StorageError> {
        diesel::update(pr_waits::table)
            .filter(pr_waits::item.eq(wait.item().as_str()))
            .filter(pr_waits::issue.eq(wait.issue().as_str()))
            .filter(pr_waits::pr.eq(wait.pr().as_str()))
            .filter(pr_waits::revision.eq(wait.revision().as_str()))
            .filter(pr_waits::generation.eq(i64::try_from(wait.generation())?))
            .filter(pr_waits::state.eq(wait::State::Pending.as_str()))
            .filter(pr_waits::condition.eq(Condition::Merged.as_str()))
            .set(pr_waits::last_error.eq(error))
            .execute(&mut self.connection)?;
        Ok(())
    }

    /// Commit the observed transitions and their outbox records together.
    pub fn save(&mut self, wait: &mut Wait) -> Result<SaveOutcome, StorageError> {
        let outcome = self.connection.immediate_transaction(|tx| {
            let item = wait.item().as_str();
            let eligible: bool = select(exists(
                pr_waits::table
                    .filter(pr_waits::item.eq(item))
                    .filter(pr_waits::issue.eq(wait.issue().as_str()))
                    .filter(pr_waits::pr.eq(wait.pr().as_str()))
                    .filter(pr_waits::revision.eq(wait.revision().as_str()))
                    .filter(pr_waits::generation.eq(i64::try_from(wait.generation())?))
                    .filter(rows::eligible()),
            ))
            .get_result(tx)?;
            if !eligible {
                return Ok::<_, StorageError>(SaveOutcome::Ineligible);
            }
            diesel::update(pr_waits::table)
                .filter(pr_waits::item.eq(item))
                .set(pr_waits::last_error.eq(None::<String>))
                .execute(tx)?;
            for event in wait.events() {
                let (kind, reason, merge, delivery) = match event {
                    Event::Review(reason) => (
                        DecisionKind::Review,
                        reason.as_str(),
                        None,
                        delivery::State::Pending,
                    ),
                    Event::Closeout(oid) => (
                        DecisionKind::Closeout,
                        "The accepted revision merged.",
                        Some(oid.as_str()),
                        delivery::State::Recorded,
                    ),
                };
                diesel::insert_into(pr_decisions::table)
                    .values(pr_waits::table.filter(pr_waits::item.eq(item)).select((
                        pr_waits::item.assume_not_null(),
                        pr_waits::pr,
                        pr_waits::revision,
                        merge.into_sql::<Nullable<Text>>(),
                        pr_waits::host,
                        pr_waits::profile,
                        pr_waits::thread,
                        pr_waits::generation,
                        kind.as_str().into_sql::<Text>(),
                        reason.into_sql::<Text>(),
                        delivery.as_str().into_sql::<Text>(),
                    )))
                    .into_columns((
                        pr_decisions::item,
                        pr_decisions::pr,
                        pr_decisions::revision,
                        pr_decisions::merge_oid,
                        pr_decisions::host,
                        pr_decisions::profile,
                        pr_decisions::thread,
                        pr_decisions::generation,
                        pr_decisions::kind,
                        pr_decisions::reason,
                        pr_decisions::delivery,
                    ))
                    .on_conflict_do_nothing()
                    .execute(tx)?;
                if merge.is_some() {
                    diesel::update(pr_waits::table)
                        .filter(pr_waits::item.eq(item))
                        .set(pr_waits::state.eq(wait::State::Decided.as_str()))
                        .execute(tx)?;
                    diesel::update(schema::items::table)
                        .filter(schema::items::id.eq(item))
                        .set(schema::items::state.eq(ItemState::Closed.as_str()))
                        .execute(tx)?;
                    // Its work is done, so it is no session's any more.
                    if let Ok(issue) = Reference::parse(wait.issue().as_str(), None) {
                        Tables(tx).finish_item(&issue)?;
                    }
                }
            }
            Ok(SaveOutcome::Saved)
        })?;
        if outcome == SaveOutcome::Saved {
            drop(wait.drain_events());
        }
        Ok(outcome)
    }

    /// Snapshot eligible pending notices so one rejected preflight cannot starve other items.
    pub fn notices(
        &mut self,
        host: Client,
        owner: Option<&Owner>,
    ) -> Result<Vec<Notice>, ReadError> {
        if owner.is_some_and(|o| o.client() != host) {
            return Ok(Vec::new());
        }
        Ok(self
            .pending(Some(host), owner)?
            .into_iter()
            .filter_map(|r| r.notice)
            .collect())
    }

    /// Commit exclusive authorisation immediately before submitting outside `SQLite`.
    pub fn begin_submission(&mut self, notice: &Notice) -> Result<Option<Claim>, StorageError> {
        self.connection
            .write(StorageError::from, |tx| Claim::take(tx, notice))
    }

    /// Claim every review notice and message pending for `owner`, as [`Self::begin_submission`]
    /// and [`Self::claim_message`] claim one, in one transaction: either each is claimed or none
    /// is, so a failure leaves none of them claimed. One another process claimed meanwhile is
    /// left out.
    pub fn claim_all(&mut self, owner: &Owner) -> Result<Claimed, ClaimError> {
        let notices = self
            .notices(owner.client(), Some(owner))
            .map_err(ClaimError::Read)?;
        let messages = self
            .pending_messages(Handle::new(owner.client(), owner.thread()))
            .map_err(ClaimError::Messages)?;
        if notices.is_empty() && messages.is_empty() {
            return Ok(Claimed::default());
        }
        self.connection
            .write(StorageError::from, |tx| {
                let mut claimed = Claimed::default();
                for notice in notices {
                    if let Some(claim) = Claim::take(tx, &notice)? {
                        claimed.notices.push((notice, claim));
                    }
                }
                for message in messages {
                    if Tables(tx).claim_message(&message)? {
                        claimed.messages.push(message);
                    }
                }
                Ok(claimed)
            })
            .map_err(ClaimError::Write)
    }

    /// Record only what the native adapter knows, fenced to its exclusive claim.
    pub fn finish<E>(&mut self, claim: &Claim, outcome: &Submission<E>) -> Result<(), FinishError> {
        let Claim { id, token } = claim;
        let delivery = match outcome {
            Ok(receipt) => delivery::State::Submitted(*receipt),
            Err(Failure::Unsubmitted(_)) => delivery::State::Pending,
            Err(Failure::Uncertain(_)) => delivery::State::Uncertain,
        };
        let changed = diesel::update(pr_decisions::table)
            .filter(pr_decisions::id.eq(i64::try_from(id.get()).map_err(StorageError::from)?))
            .filter(pr_decisions::dispatch_token.eq(token))
            .filter(pr_decisions::delivery.eq(delivery::State::Dispatching.as_str()))
            .set((
                pr_decisions::delivery.eq(delivery.as_str()),
                pr_decisions::dispatch_token.eq(None::<String>),
            ))
            .execute(&mut self.connection)
            .map_err(StorageError::from)?;
        if changed != 1 {
            return Err(FinishError::LostClaim);
        }
        Ok(())
    }
}
