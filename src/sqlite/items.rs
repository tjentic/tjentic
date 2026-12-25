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
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store, StrExt,
    rows::ReferenceColumns,
    schema::{item_requests, tracker_references},
};
use crate::domain::{
    item::{
        Created, Destination, FieldError, FieldName, Item, Kind, Placement, Progress, Recorded,
        Request, Title,
        description::{Description, Design, Details, DoneWhen, Problem},
        ports::{Requests, StoreError},
    },
    part::{self, Needs, Parts},
    priority::Priority,
    tracker::{Reference, Selection},
};

/// The file whose lock a `tj` holds while it works on any item request, as builds before the store
/// had a name for each schema do too.
pub(super) const REQUESTS_LOCK: &str = "store.sqlite3.items.lock";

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
    id: String,
    provider: String,
    scope: String,
    destination: String,
    title: String,
    kind: String,
    priority: String,
    affects: String,
    broken: bool,
    needs: String,
    problem: String,
    done_when: String,
    design: Option<String>,
    details: Option<String>,
    fields: String,
    requested_at: String,
    state: String,
    attempted_at: Option<String>,
    detail: Option<String>,
    url: Option<String>,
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
        let RequestRow {
            id,
            provider,
            scope,
            destination,
            title,
            kind,
            priority,
            affects,
            broken,
            needs,
            problem,
            done_when,
            design,
            details,
            fields,
            requested_at,
            state,
            attempted_at,
            detail,
            url,
            parent,
            item,
        } = row;
        let requested_at = requested_at.time("requested_at")?;
        let attempted_at = attempted_at
            .as_deref()
            .map(|at| at.time("attempted_at"))
            .transpose()?;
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
        let parent = Option::<Reference>::try_from(parent)?;
        let placement =
            Placement::new(fields, parent).map_err(|e| ReadError::invalid("item fields", e))?;
        let list = |text: &str, what: &'static str| -> Result<Vec<String>, ReadError> {
            serde_json::from_str(text).map_err(|e| ReadError::invalid(what, e))
        };
        let affects = list(&affects, "item affects")?;
        let needs = list(&needs, "item needs")?;
        // The request was recorded with parts the repository listed then, so the row's own
        // names are the list its parts are checked against.
        let parts = Parts::new(
            affects
                .iter()
                .chain(&needs)
                .map(|name| part::Name::parse(name))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| ReadError::invalid("item parts", e))?,
        );
        let needs = if needs.is_empty() {
            Needs::none()
        } else {
            parts
                .needs(&needs)
                .map_err(|e| ReadError::invalid("item needs", e))?
        };
        let description = Description::new(
            Problem::new(&problem).map_err(|e| ReadError::invalid("item problem", e))?,
            DoneWhen::new(&list(&done_when, "item done when")?)
                .map_err(|e| ReadError::invalid("item done when", e))?,
            design
                .as_deref()
                .map(Design::parse)
                .transpose()
                .map_err(|e| ReadError::invalid("item design", e))?,
            details.as_deref().and_then(Details::new),
        );
        let work = Item::new(
            Title::parse(&title).map_err(|e| ReadError::invalid("item title", e))?,
            Kind::parse(&kind).map_err(|e| ReadError::invalid("item type", e))?,
            Priority::parse(&priority).map_err(|e| ReadError::invalid("item priority", e))?,
            parts
                .affects(&affects, broken)
                .map_err(|e| ReadError::invalid("item affects", e))?,
            needs,
            description,
        );
        let item =
            Option::<Reference>::try_from(item)?.map(|reference| Created::new(reference, url));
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
        Request::restore(Recorded {
            id,
            destination,
            item: work,
            placement,
            requested_at,
            progress,
        })
        .map_err(|e| ReadError::invalid("item state", e))
    }
}

/// A request's `item_requests` row as TJ writes it.
#[derive(Insertable)]
#[diesel(table_name = item_requests)]
struct NewRequest<'a> {
    id: String,
    provider: &'a str,
    scope: &'a str,
    destination: &'a str,
    title: &'a str,
    kind: &'static str,
    priority: &'static str,
    affects: String,
    broken: bool,
    needs: String,
    problem: &'a str,
    done_when: String,
    design: Option<&'a str>,
    details: Option<&'a str>,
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
            .open(self.state.join(REQUESTS_LOCK))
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
            .map_err(|e| StoreError::new(StorageError::from(e)))?;
        id.map(|id| id.parse().map_err(StoreError::new)).transpose()
    }

    fn record(&mut self, request: &Request) -> Result<(), StoreError> {
        let failed = |e| StoreError::new(StorageError::from(e));
        self.connection.write(failed, |tx| {
            let parent = request
                .placement()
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
                .placement()
                .fields()
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let tracker = request.destination().tracker();
            let work = request.item();
            let names = |parts: &std::collections::BTreeSet<crate::domain::part::Part>| {
                serde_json::to_string(
                    &parts
                        .iter()
                        .map(crate::domain::part::Part::as_str)
                        .collect::<Vec<_>>(),
                )
                .map_err(StoreError::new)
            };
            let description = work.description();
            diesel::insert_into(item_requests::table)
                .values(NewRequest {
                    id: request.id().to_string(),
                    provider: tracker.provider().as_str(),
                    scope: tracker.scope().as_str(),
                    destination: request.destination().detail(),
                    title: work.title().as_str(),
                    kind: work.kind().as_str(),
                    priority: work.priority().as_str(),
                    affects: names(work.affects().parts())?,
                    broken: work.affects().is_broken(),
                    needs: names(work.needs().parts())?,
                    problem: description.problem().as_str(),
                    done_when: serde_json::to_string(description.done_when().lines())
                        .map_err(StoreError::new)?,
                    design: description.design().map(Design::as_str),
                    details: description.details().map(Details::as_str),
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
                .map_err(failed)?;
            Ok(())
        })
    }
}
