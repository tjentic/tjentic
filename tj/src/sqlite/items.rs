use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions, TryLockError},
};

use diesel::{
    ExpressionMethods, Insertable, JoinOnDsl, NullableExpressionMethods, OptionalExtension,
    QueryDsl, Queryable, RunQueryDsl, Selectable, SelectableHelper,
    dsl::{self, Nullable},
    query_source::AliasedField,
    sqlite::Sqlite,
    upsert::excluded,
};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, Store,
    rows::ReferenceColumns,
    schema::{item_requests, tracker_references},
    stored::Stored,
};
use crate::domain::{
    item::{
        Created, Destination, Draft, FieldError, FieldName, Progress, Request, Title,
        ports::{Requests, StoreError},
    },
    tracker::{Reference, Selection},
};

diesel::alias! {
    const PARENT_REFERENCES: Alias<ParentReferences> = tracker_references as parent_references;
    const ITEM_REFERENCES: Alias<ItemReferences> = tracker_references as item_references;
}

/// A stored request has an inconsistent state.
#[derive(Debug, Error)]
#[error("stored item request has an inconsistent state `{0}`")]
pub struct ProgressError(String);

/// A row of `item_requests` with its parent and its created item.
#[derive(Queryable, Selectable)]
#[diesel(table_name = item_requests, check_for_backend(Sqlite))]
struct RequestRow {
    id: Stored<String>,
    provider: Stored<String>,
    scope: Stored<String>,
    destination: Stored<String>,
    title: Stored<String>,
    description: Stored<String>,
    fields: Stored<String>,
    requested_at: Stored<String>,
    state: Stored<String>,
    attempted_at: Stored<Option<String>>,
    detail: Stored<Option<String>>,
    url: Stored<Option<String>>,
    #[diesel(
        select_expression = (
            PARENT_REFERENCES.field(tracker_references::provider).nullable(),
            PARENT_REFERENCES.field(tracker_references::scope).nullable(),
            PARENT_REFERENCES.field(tracker_references::native_id).nullable(),
        ),
        select_expression_type = (
            Nullable<AliasedField<ParentReferences, tracker_references::provider>>,
            Nullable<AliasedField<ParentReferences, tracker_references::scope>>,
            Nullable<AliasedField<ParentReferences, tracker_references::native_id>>,
        )
    )]
    parent: ReferenceColumns,
    #[diesel(
        select_expression = (
            ITEM_REFERENCES.field(tracker_references::provider).nullable(),
            ITEM_REFERENCES.field(tracker_references::scope).nullable(),
            ITEM_REFERENCES.field(tracker_references::native_id).nullable(),
        ),
        select_expression_type = (
            Nullable<AliasedField<ItemReferences, tracker_references::provider>>,
            Nullable<AliasedField<ItemReferences, tracker_references::scope>>,
            Nullable<AliasedField<ItemReferences, tracker_references::native_id>>,
        )
    )]
    item: ReferenceColumns,
}

impl TryFrom<RequestRow> for Request {
    type Error = ReadError;

    fn try_from(row: RequestRow) -> Result<Self, Self::Error> {
        let id = row.id.read("id")?;
        let provider = row.provider.read("provider")?;
        let scope = row.scope.read("scope")?;
        let destination = row.destination.read("destination")?;
        let title = row.title.read("title")?;
        let description = row.description.read("description")?;
        let fields = row.fields.read("fields")?;
        let requested_at = row.requested_at.time("requested_at")?;
        let state = row.state.read("state")?;
        let attempted_at = row.attempted_at.optional_time("attempted_at")?;
        let detail = row.detail.read("detail")?;
        let url = row.url.read("url")?;
        row.parent.check()?;
        row.item.check()?;
        let tracker =
            Selection::new(&provider, &scope).map_err(|e| ReadError::invalid("item scope", e))?;
        let destination = Destination::new(tracker, &destination);
        let fields: BTreeMap<String, String> =
            serde_json::from_str(&fields).map_err(|e| ReadError::invalid("item fields", e))?;
        let fields = fields
            .into_iter()
            .map(|(name, value)| Ok((FieldName::parse(&name)?, value)))
            .collect::<Result<Vec<_>, FieldError>>()
            .map_err(|e| ReadError::invalid("item fields", e))?;
        let parent = Option::<Reference>::try_from(row.parent)?;
        let draft = Draft::new(
            Title::parse(&title).map_err(|e| ReadError::invalid("item title", e))?,
            &description,
            fields,
            parent,
        )
        .map_err(|e| ReadError::invalid("item fields", e))?;
        let item =
            Option::<Reference>::try_from(row.item)?.map(|reference| Created::new(reference, url));
        let progress = match (state.as_str(), attempted_at, item) {
            ("requested", None, None) => Progress::Requested { refusal: detail },
            ("attempted", Some(at), None) => Progress::Attempted { at, detail },
            ("created", None, Some(item)) => Progress::Created {
                item,
                pending: detail,
            },
            ("complete", None, Some(item)) => Progress::Complete { item },
            _ => return Err(ReadError::invalid("item state", ProgressError(state))),
        };
        let id = id
            .parse::<TypedUuid<Request>>()
            .map_err(|e| ReadError::invalid("request ID", e))?;
        Request::restore(id, destination, draft, requested_at, progress)
            .map_err(|e| ReadError::invalid("item state", e))
    }
}

/// A request's `item_requests` row as the listener writes it.
#[derive(Insertable)]
#[diesel(table_name = item_requests)]
struct NewRequest<'a> {
    id: String,
    provider: &'a str,
    scope: &'a str,
    destination: &'a str,
    title: &'a str,
    description: &'a str,
    fields: String,
    parent: Option<i64>,
    requested_at: String,
    state: &'static str,
    attempted_at: Option<String>,
    detail: Option<&'a str>,
    reference: Option<i64>,
    url: Option<&'a str>,
}

type Requested = dsl::IntoBoxed<
    'static,
    dsl::Select<
        dsl::LeftJoinOn<
            dsl::LeftJoinOn<
                item_requests::table,
                diesel::query_source::Alias<ParentReferences>,
                dsl::Eq<
                    item_requests::parent,
                    AliasedField<ParentReferences, tracker_references::id>,
                >,
            >,
            diesel::query_source::Alias<ItemReferences>,
            dsl::Eq<item_requests::reference, AliasedField<ItemReferences, tracker_references::id>>,
        >,
        dsl::AsSelect<RequestRow, Sqlite>,
    >,
    Sqlite,
>;

impl Store {
    /// The requests, with their parents and created items.
    fn requested() -> Requested {
        item_requests::table
            .left_join(
                PARENT_REFERENCES
                    .on(item_requests::parent.eq(PARENT_REFERENCES.field(tracker_references::id))),
            )
            .left_join(
                ITEM_REFERENCES
                    .on(item_requests::reference.eq(ITEM_REFERENCES.field(tracker_references::id))),
            )
            .select(RequestRow::as_select())
            .into_boxed()
    }

    /// Recorded requests whose item is not yet established, oldest first.
    pub fn open_requests(&mut self) -> Result<Vec<Request>, ReadError> {
        Self::requested()
            .filter(item_requests::state.ne("complete"))
            .order_by((item_requests::requested_at, item_requests::id))
            .load::<RequestRow>(&mut self.connection)?
            .into_iter()
            .map(Request::try_from)
            .collect()
    }

    /// The file every caller locks while it works on any item request.
    fn requests_lock(&self) -> Result<File, StoreError> {
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.file.beside(".items.lock"))
            .map_err(StoreError::new)
    }
}

impl Requests for Store {
    type Guard = File;

    fn exclusive(&self) -> Result<Self::Guard, StoreError> {
        let lock = self.requests_lock()?;
        lock.lock().map_err(StoreError::new)?;
        Ok(lock)
    }

    fn try_exclusive(&self) -> Result<Option<Self::Guard>, StoreError> {
        let lock = self.requests_lock()?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(StoreError::new(error)),
        }
    }

    fn request(&mut self, id: TypedUuid<Request>) -> Result<Option<Request>, StoreError> {
        Self::requested()
            .filter(item_requests::id.eq(id.to_string()))
            .load::<RequestRow>(&mut self.connection)
            .map_err(|e| StoreError::new(ReadError::from(e)))?
            .pop()
            .map(Request::try_from)
            .transpose()
            .map_err(StoreError::new)
    }

    fn owner(&mut self, item: &Reference) -> Result<Option<TypedUuid<Request>>, StoreError> {
        let id: Option<String> = item_requests::table
            .inner_join(
                tracker_references::table.on(tracker_references::id.eq(item_requests::reference)),
            )
            .filter(tracker_references::provider.eq(item.provider().as_str()))
            .filter(tracker_references::scope.eq(item.scope().as_str()))
            .filter(tracker_references::native_id.eq(item.native_id().as_str()))
            .select(item_requests::id.assume_not_null())
            .first(&mut self.connection)
            .optional()
            .map_err(StoreError::new)?;
        id.map(|id| id.parse().map_err(StoreError::new)).transpose()
    }

    fn record(&mut self, request: &Request) -> Result<(), StoreError> {
        self.connection.write(StoreError::new, |tx| {
            let parent = request
                .draft()
                .parent()
                .map(|parent| tx.reference_id(parent))
                .transpose()
                .map_err(StoreError::new)?;
            let (attempted_at, detail) = match request.progress() {
                Progress::Requested { refusal } => (None, refusal.as_deref()),
                Progress::Attempted { at, detail } => (Some(at.stamp()), detail.as_deref()),
                Progress::Created { pending, .. } => (None, pending.as_deref()),
                Progress::Complete { .. } => (None, None),
            };
            let item = request.progress().item();
            let reference = item
                .map(|item| tx.reference_id(item.reference()))
                .transpose()
                .map_err(StoreError::new)?;
            let fields: BTreeMap<&str, &str> = request
                .draft()
                .fields()
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let tracker = request.destination().tracker();
            diesel::insert_into(item_requests::table)
                .values(NewRequest {
                    id: request.id().to_string(),
                    provider: tracker.provider().as_str(),
                    scope: tracker.scope().as_str(),
                    destination: request.destination().detail(),
                    title: request.draft().title().as_str(),
                    description: request.draft().description(),
                    fields: serde_json::to_string(&fields).map_err(StoreError::new)?,
                    parent,
                    requested_at: request.requested_at().stamp(),
                    state: request.progress().as_str(),
                    attempted_at,
                    detail,
                    reference,
                    url: item.and_then(Created::url),
                })
                .on_conflict(item_requests::id)
                .do_update()
                .set((
                    item_requests::state.eq(excluded(item_requests::state)),
                    item_requests::attempted_at.eq(excluded(item_requests::attempted_at)),
                    item_requests::detail.eq(excluded(item_requests::detail)),
                    item_requests::reference.eq(excluded(item_requests::reference)),
                    item_requests::url.eq(excluded(item_requests::url)),
                ))
                .execute(tx)
                .map_err(StoreError::new)?;
            Ok(())
        })
    }
}
