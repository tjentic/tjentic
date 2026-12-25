use std::{num::TryFromIntError, path::PathBuf};

use diesel::{
    BoolExpressionMethods, ExpressionMethods, JoinOnDsl, NullableExpressionMethods, QueryDsl,
    Queryable, RunQueryDsl, Selectable, SelectableHelper,
    dsl::{self, Nullable, exists, not, sql},
    expression::SqlLiteral,
    query_source::AliasedField,
    sql_types::BigInt,
    sqlite::{Sqlite, SqliteConnection},
};
use thiserror::Error;
use uuid::Uuid;

use super::{
    ReadError,
    schema::{items, pr_decisions, pr_waits, receipts, tracker_references, transfers},
};
use crate::domain::{
    agent::Agent,
    delivery::{self, Notice},
    forge::{IssueRef, Oid, PullRef},
    id::Id,
    item::handoff,
    message,
    owner::Owner,
    tracker::Reference,
    wait::{
        self, Candidate, Condition, DecisionKind, ItemKey, ItemName, ItemState, Progress, Wait,
    },
};

// A wait's pending review notice, joined beside the decisions its own columns read.
diesel::alias! {
    pub(super) const NOTICES: Alias<Notices> = pr_decisions as notices;
}

/// A foreign key names a row that does not exist.
#[derive(Debug, Error)]
#[error("the referenced row does not exist")]
pub(super) struct MissingRow;

/// A stored process ID outside the range process IDs take.
#[derive(Debug, Error)]
#[error("process ID {stored} is out of range")]
struct ProcessIdError {
    stored: i64,
    source: TryFromIntError,
}

/// A process ID as a column holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ProcessId(pub(super) i64);

impl ProcessId {
    /// The process ID, read from `column`.
    pub(super) fn get(self, column: &'static str) -> Result<u32, ReadError> {
        u32::try_from(self.0).map_err(|source| {
            ReadError::invalid(
                column,
                ProcessIdError {
                    stored: self.0,
                    source,
                },
            )
        })
    }
}

/// A tracker reference stored as provider, scope and native id columns, which are NULL together
/// when an outer join finds no reference. Selected from a joined `tracker_references`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = tracker_references, check_for_backend(Sqlite))]
pub(super) struct ReferenceColumns {
    #[diesel(select_expression = tracker_references::provider.nullable())]
    provider: Option<String>,
    #[diesel(select_expression = tracker_references::scope.nullable())]
    scope: Option<String>,
    #[diesel(select_expression = tracker_references::native_id.nullable())]
    native_id: Option<String>,
}

impl ReferenceColumns {
    /// Whether no reference was found.
    pub(super) fn is_absent(&self) -> bool {
        self.provider.is_none()
    }
}

impl TryFrom<ReferenceColumns> for Option<Reference> {
    type Error = ReadError;

    fn try_from(columns: ReferenceColumns) -> Result<Self, Self::Error> {
        let (Some(provider), Some(scope), Some(native_id)) =
            (columns.provider, columns.scope, columns.native_id)
        else {
            return Ok(None);
        };
        Reference::new(&provider, &scope, &native_id)
            .map(Some)
            .map_err(|e| ReadError::invalid("tracker reference", e))
    }
}

/// Whether the wait's owner was asked to review its current candidate: a review decision for its
/// pull request, revision and generation, addressed to its owner.
#[dsl::auto_type]
pub(super) fn review_requested() -> _ {
    let review: &'static str = DecisionKind::Review.as_str();
    exists(
        pr_decisions::table
            .filter(pr_decisions::item.eq(pr_waits::item))
            .filter(pr_decisions::pr.eq(pr_waits::pr))
            .filter(pr_decisions::revision.eq(pr_waits::revision))
            .filter(pr_decisions::generation.eq(pr_waits::generation))
            .filter(pr_decisions::kind.eq(review))
            .filter(pr_decisions::host.eq(pr_waits::host))
            .filter(pr_decisions::profile.eq(pr_waits::profile))
            .filter(pr_decisions::thread.eq(pr_waits::thread)),
    )
}

/// The merge commit of the wait's pull request and revision, once its closeout is recorded. An
/// item has at most one closeout for each pull request and revision.
#[dsl::auto_type]
pub(super) fn merge_oid() -> _ {
    let closeout: &'static str = DecisionKind::Closeout.as_str();
    pr_decisions::table
        .filter(pr_decisions::item.eq(pr_waits::item))
        .filter(pr_decisions::pr.eq(pr_waits::pr))
        .filter(pr_decisions::revision.eq(pr_waits::revision))
        .filter(pr_decisions::kind.eq(closeout))
        .select(pr_decisions::merge_oid)
        .single_value()
}

/// Whether the wait's item is open and still owned by the wait's owner.
#[dsl::auto_type]
fn owned() -> _ {
    let open: &'static str = ItemState::Open.as_str();
    exists(
        items::table
            .filter(items::id.eq(pr_waits::item))
            .filter(items::host.eq(pr_waits::host))
            .filter(items::thread.eq(pr_waits::thread))
            .filter(items::state.eq(open)),
    )
}

/// Whether a handoff of the wait's item is under way: offered, or accepted with its next action
/// not yet delivered to the recipient.
#[dsl::auto_type]
fn handing_off() -> _ {
    let offered: String = handoff::State::Offered.to_string();
    let accepted: String = handoff::State::Accepted.to_string();
    let delivered: &'static str = message::Receipt::Delivered.as_str();
    exists(
        transfers::table
            .filter(transfers::item.eq(pr_waits::item))
            .filter(
                transfers::state.eq(offered).or(transfers::state
                    .eq(accepted)
                    .and(transfers::action_message.is_not_null())
                    .and(not(exists(
                        receipts::table
                            .filter(receipts::message.nullable().eq(transfers::action_message))
                            .filter(receipts::state.eq(delivered)),
                    )))),
            ),
    )
}

/// Whether the wait may act now: pending on a merge, for the item's current owner, with no
/// handoff of the item under way.
#[dsl::auto_type]
pub(super) fn eligible() -> _ {
    let pending: &'static str = wait::State::Pending.as_str();
    let merged: &'static str = Condition::Merged.as_str();
    pr_waits::state
        .eq(pending)
        .and(pr_waits::condition.eq(merged))
        .and(owned())
        .and(not(handing_off()))
}

/// The name the wait's owner knows its item by.
#[dsl::auto_type]
fn item_name() -> _ {
    items::table
        .filter(items::id.eq(pr_waits::item))
        .select(items::name)
        .single_value()
}

/// A wait, with whether a review was requested and its closeout's merge commit.
#[derive(Queryable, Selectable)]
#[diesel(table_name = pr_waits, check_for_backend(Sqlite))]
pub(super) struct WaitRow {
    item: String,
    issue: String,
    pr: String,
    revision: String,
    generation: i64,
    state: String,
    condition: String,
    #[diesel(
        select_expression = review_requested(),
        select_expression_type = review_requested
    )]
    review_requested: bool,
    #[diesel(select_expression = merge_oid(), select_expression_type = merge_oid)]
    merge_oid: Option<String>,
}

impl TryFrom<WaitRow> for Wait {
    type Error = ReadError;

    fn try_from(row: WaitRow) -> Result<Self, Self::Error> {
        let WaitRow {
            item,
            issue,
            pr,
            revision,
            generation,
            state,
            condition,
            review_requested,
            merge_oid,
        } = row;
        if condition != Condition::Merged.as_str() {
            return Err(ReadError::Condition(condition));
        }
        let progress = match merge_oid {
            Some(merge) if state == wait::State::Decided.as_str() => Progress::Closed(
                Oid::parse(&merge).map_err(|e| ReadError::invalid("merge_oid", e))?,
            ),
            None if state == wait::State::Pending.as_str() && review_requested => {
                Progress::ReviewRequested
            }
            None if state == wait::State::Pending.as_str() => Progress::Pending,
            _ => return Err(ReadError::Lifecycle),
        };
        Wait::restore(
            ItemKey::parse(&item).map_err(|e| ReadError::invalid("item", e))?,
            IssueRef::parse(&issue).map_err(|e| ReadError::invalid("issue", e))?,
            Candidate::restore(
                PullRef::parse(&pr).map_err(|e| ReadError::invalid("pr", e))?,
                Oid::parse(&revision).map_err(|e| ReadError::invalid("revision", e))?,
            ),
            u64::try_from(generation).map_err(|e| ReadError::invalid("generation", e))?,
            progress,
        )
        .map_err(|e| ReadError::invalid("generation", e))
    }
}

/// A pending wait with its owner and, when one is deliverable, its pending notice.
#[derive(Queryable, Selectable)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct PendingRow {
    #[diesel(embed)]
    wait: WaitRow,
    #[diesel(select_expression = pr_waits::host)]
    host: String,
    #[diesel(select_expression = pr_waits::thread)]
    thread: String,
    #[diesel(select_expression = pr_waits::profile)]
    profile: String,
    #[diesel(
        select_expression = NOTICES.field(pr_decisions::id).nullable(),
        select_expression_type = Nullable<AliasedField<Notices, pr_decisions::id>>
    )]
    notice_id: Option<i64>,
    #[diesel(select_expression = item_name(), select_expression_type = item_name)]
    display_name: Option<String>,
    #[diesel(
        select_expression = NOTICES.field(pr_decisions::reason).nullable(),
        select_expression_type = Nullable<AliasedField<Notices, pr_decisions::reason>>
    )]
    reason: Option<String>,
}

pub(super) struct Pending {
    pub(super) wait: Wait,
    pub(super) notice: Option<Notice>,
}

impl TryFrom<PendingRow> for Pending {
    type Error = ReadError;

    fn try_from(row: PendingRow) -> Result<Self, Self::Error> {
        let wait = Wait::try_from(row.wait)?;
        let owner = Owner::new(
            Agent::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?,
            PathBuf::from(row.profile),
            Uuid::parse_str(&row.thread).map_err(|e| ReadError::invalid("thread", e))?,
        )
        .map_err(|e| ReadError::invalid("profile", e))?;
        let notice = if let Some(id) = row.notice_id {
            let name = row
                .display_name
                .ok_or_else(|| ReadError::invalid("notice item name", MissingRow))?;
            Some(Notice::new(
                Id::new(u64::try_from(id).map_err(|e| ReadError::invalid("notice id", e))?)
                    .map_err(|e| ReadError::invalid("notice id", e))?,
                wait.item().clone(),
                ItemName::parse(&name).map_err(|e| ReadError::invalid("notice item name", e))?,
                wait.pr().clone(),
                wait.revision().clone(),
                row.reason
                    .ok_or_else(|| ReadError::invalid("reason", MissingRow))?,
                owner,
            ))
        } else {
            None
        };
        Ok(Self { wait, notice })
    }
}

/// A pending wait as a scan reads it, with the row that records its diagnostic.
#[derive(Queryable, Selectable)]
#[diesel(check_for_backend(Sqlite))]
pub(super) struct ScanRow {
    #[diesel(
        select_expression = ScanRow::wait_id(),
        select_expression_type = SqlLiteral<BigInt>
    )]
    wait_id: i64,
    #[diesel(select_expression = pr_waits::last_error)]
    last_error: Option<String>,
    #[diesel(embed)]
    pending: PendingRow,
}

impl ScanRow {
    /// The `pr_waits` row id, which identifies a row even when its `item` key is invalid. The
    /// schema does not declare it, so Diesel has no column for it.
    pub(super) fn wait_id() -> SqlLiteral<BigInt> {
        sql::<BigInt>("pr_waits.rowid")
    }
}

pub(super) struct Scan {
    pub(super) pending: Vec<Pending>,
    pub(super) errors: Vec<(i64, String)>,
}

impl Scan {
    pub(super) fn read(
        db: &mut SqliteConnection,
        host: Option<&Agent>,
        owner: Option<&Owner>,
    ) -> Result<Self, ReadError> {
        // A wait's pending review notice, when the wait is eligible: its decision for the wait's
        // candidate, generation and owner.
        let mut query = pr_waits::table
            .left_join(
                NOTICES.on(NOTICES
                    .field(pr_decisions::item)
                    .eq(pr_waits::item)
                    .and(
                        NOTICES
                            .field(pr_decisions::generation)
                            .eq(pr_waits::generation),
                    )
                    .and(NOTICES.field(pr_decisions::pr).eq(pr_waits::pr))
                    .and(NOTICES.field(pr_decisions::revision).eq(pr_waits::revision))
                    .and(NOTICES.field(pr_decisions::host).eq(pr_waits::host))
                    .and(NOTICES.field(pr_decisions::profile).eq(pr_waits::profile))
                    .and(NOTICES.field(pr_decisions::thread).eq(pr_waits::thread))
                    .and(
                        NOTICES
                            .field(pr_decisions::kind)
                            .eq(DecisionKind::Review.as_str()),
                    )
                    .and(
                        NOTICES
                            .field(pr_decisions::delivery)
                            .eq(delivery::State::Pending.as_str()),
                    )
                    .and(eligible())),
            )
            .filter(pr_waits::state.eq(wait::State::Pending.as_str()))
            .select(ScanRow::as_select())
            .into_boxed();
        if let Some(host) = host {
            query = query
                .filter(
                    NOTICES
                        .field(pr_decisions::host)
                        .eq(host.as_str().to_owned()),
                )
                .order_by(NOTICES.field(pr_decisions::id));
        }
        if let Some(owner) = owner {
            query = query
                .filter(NOTICES.field(pr_decisions::profile).eq(owner.profile_str()))
                .filter(
                    NOTICES
                        .field(pr_decisions::thread)
                        .eq(owner.thread().to_string()),
                );
        }
        let rows: Vec<ScanRow> = query.then_order_by(pr_waits::item).load(db)?;
        let mut pending = Vec::new();
        let mut errors = Vec::new();
        for row in rows {
            match Pending::try_from(row.pending) {
                Ok(record) => pending.push(record),
                Err(error @ ReadError::Storage(_)) => return Err(error),
                Err(error) => {
                    let diagnostic = error.to_string();
                    if row.last_error.as_ref() != Some(&diagnostic) {
                        errors.push((row.wait_id, diagnostic));
                    }
                }
            }
        }
        Ok(Self { pending, errors })
    }
}
