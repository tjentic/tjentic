use std::path::PathBuf;

use diesel::{
    BoolExpressionMethods, ExpressionMethods, JoinOnDsl, NullableExpressionMethods, QueryDsl,
    Queryable, QueryableByName, RunQueryDsl, Selectable, SelectableHelper,
    dsl::sql,
    expression::SqlLiteral,
    expression_methods::SqliteExpressionMethods,
    sql_types::{BigInt, Nullable, Text},
    sqlite::{Sqlite, SqliteConnection},
};
use thiserror::Error;
use uuid::Uuid;

use super::{
    ReadError,
    schema::{pr_deliverable, pr_wait_snapshot, pr_waits, tracker_references},
    stored::Stored,
};
use crate::domain::{
    delivery::Notice,
    forge::{IssueRef, Oid, PullRef},
    id::Id,
    owner::{Host, Owner},
    tracker::Reference,
    wait::{Candidate, ItemKey, ItemName, Progress, Wait},
};

/// A foreign key names a row that does not exist.
#[derive(Debug, Error)]
#[error("the referenced row does not exist")]
pub(super) struct MissingRow;

/// A tracker reference stored as provider, scope and native id columns, which are NULL together
/// when an outer join finds no reference. Selected from a joined `tracker_references`, or by the
/// names `item_provider`, `item_scope` and `item_native_id`.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = tracker_references, check_for_backend(Sqlite))]
pub(super) struct ReferenceColumns {
    #[diesel(
        select_expression = tracker_references::provider.nullable(),
        column_name = item_provider,
        sql_type = Nullable<Text>
    )]
    provider: Stored<Option<String>>,
    #[diesel(
        select_expression = tracker_references::scope.nullable(),
        column_name = item_scope,
        sql_type = Nullable<Text>
    )]
    scope: Stored<Option<String>>,
    #[diesel(
        select_expression = tracker_references::native_id.nullable(),
        column_name = item_native_id,
        sql_type = Nullable<Text>
    )]
    native_id: Stored<Option<String>>,
}

impl ReferenceColumns {
    /// Whether no reference was found.
    pub(super) fn is_absent(&self) -> bool {
        self.provider.is_null()
    }

    /// Check that every column holds text or NULL.
    pub(super) fn check(&self) -> Result<(), ReadError> {
        self.provider.checked("provider")?;
        if !self.is_absent() {
            self.scope.present("scope")?;
            self.native_id.present("native_id")?;
        }
        Ok(())
    }
}

impl TryFrom<ReferenceColumns> for Option<Reference> {
    type Error = ReadError;

    fn try_from(columns: ReferenceColumns) -> Result<Self, Self::Error> {
        let Some(provider) = columns.provider.read("provider")? else {
            return Ok(None);
        };
        let scope = columns.scope.required("scope")?;
        let native_id = columns.native_id.required("native_id")?;
        Reference::new(&provider, &scope, &native_id)
            .map(Some)
            .map_err(|e| ReadError::invalid("tracker reference", e))
    }
}

/// A row of `pr_wait_snapshot`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = pr_wait_snapshot, check_for_backend(Sqlite))]
pub(super) struct WaitRow {
    item: Stored<String>,
    issue: Stored<String>,
    pr: Stored<String>,
    revision: Stored<String>,
    generation: Stored<i64>,
    state: Stored<String>,
    condition: Stored<String>,
    review_requested: Stored<bool>,
    merge_oid: Stored<Option<String>>,
}

impl TryFrom<WaitRow> for Wait {
    type Error = ReadError;

    fn try_from(row: WaitRow) -> Result<Self, Self::Error> {
        let item = row.item.read("item")?;
        let issue = row.issue.read("issue")?;
        let pr = row.pr.read("pr")?;
        let revision = row.revision.read("revision")?;
        let generation = row.generation.read("generation")?;
        let state = row.state.read("state")?;
        let condition = row.condition.read("condition")?;
        let review_requested = row.review_requested.read("review_requested")?;
        let merge_oid = row.merge_oid.read("merge_oid")?;
        if condition != "merged" {
            return Err(ReadError::Condition(condition));
        }
        let progress = match (state.as_str(), merge_oid) {
            ("decided", Some(merge)) => Progress::Closed(
                Oid::parse(&merge).map_err(|e| ReadError::invalid("merge_oid", e))?,
            ),
            ("pending", None) if review_requested => Progress::ReviewRequested,
            ("pending", None) => Progress::Pending,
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
    host: Stored<String>,
    #[diesel(select_expression = pr_waits::thread)]
    thread: Stored<String>,
    #[diesel(select_expression = pr_waits::profile)]
    profile: Stored<String>,
    #[diesel(select_expression = pr_deliverable::id.nullable())]
    notice_id: Stored<Option<i64>>,
    #[diesel(select_expression = pr_deliverable::item.nullable())]
    display_name: Stored<Option<String>>,
    #[diesel(select_expression = pr_deliverable::reason.nullable())]
    reason: Stored<Option<String>>,
}

pub(super) struct Pending {
    pub(super) wait: Wait,
    pub(super) notice: Option<Notice>,
}

impl TryFrom<PendingRow> for Pending {
    type Error = ReadError;

    fn try_from(row: PendingRow) -> Result<Self, Self::Error> {
        let wait = Wait::try_from(row.wait)?;
        let host = row.host.read("host")?;
        let thread = row.thread.read("thread")?;
        let profile = row.profile.read("profile")?;
        let owner = Owner::new(
            Host::parse(&host).map_err(|e| ReadError::invalid("host", e))?,
            PathBuf::from(profile),
            Uuid::parse_str(&thread).map_err(|e| ReadError::invalid("thread", e))?,
        )
        .map_err(|e| ReadError::invalid("profile", e))?;
        let notice = if let Some(id) = row.notice_id.read("notice_id")? {
            let name = row.display_name.required("display_name")?;
            Some(Notice::new(
                Id::new(u64::try_from(id).map_err(|e| ReadError::invalid("notice id", e))?)
                    .map_err(|e| ReadError::invalid("notice id", e))?,
                wait.item().clone(),
                ItemName::parse(&name).map_err(|e| ReadError::invalid("notice item name", e))?,
                wait.pr().clone(),
                wait.revision().clone(),
                row.reason.required("reason")?,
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
    last_error: Stored<Option<String>>,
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
        host: Option<Host>,
        owner: Option<&Owner>,
    ) -> Result<Self, ReadError> {
        let mut query = pr_wait_snapshot::table
            .inner_join(pr_waits::table.on(pr_waits::item.is(pr_wait_snapshot::item)))
            .left_join(
                pr_deliverable::table.on(pr_deliverable::item_key
                    .eq(pr_waits::item)
                    .and(pr_deliverable::delivery.eq("pending"))),
            )
            .filter(pr_wait_snapshot::state.eq("pending"))
            .select(ScanRow::as_select())
            .into_boxed();
        if let Some(host) = host {
            query = query
                .filter(pr_deliverable::host.eq(host.as_str()))
                .order_by(pr_deliverable::id);
        }
        if let Some(owner) = owner {
            query = query
                .filter(pr_deliverable::profile.eq(owner.profile_str()))
                .filter(pr_deliverable::thread.eq(owner.thread().to_string()));
        }
        let rows: Vec<ScanRow> = query.then_order_by(pr_wait_snapshot::item).load(db)?;
        let mut pending = Vec::new();
        let mut errors = Vec::new();
        for row in rows {
            match Pending::try_from(row.pending) {
                Ok(record) => pending.push(record),
                Err(error @ ReadError::Storage(_)) => return Err(error),
                Err(error) => {
                    let diagnostic = error.to_string();
                    if !row.last_error.holds(&Some(diagnostic.clone())) {
                        errors.push((row.wait_id, diagnostic));
                    }
                }
            }
        }
        Ok(Self { pending, errors })
    }
}
