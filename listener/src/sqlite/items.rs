use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    path::PathBuf,
};

use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};
use thiserror::Error;

use super::{ConnectionExt, DateTimeExt, ReadError, RowExt, Store, rows::ReferenceColumns};
use crate::domain::{
    item::{
        Created, Destination, Draft, FieldError, FieldName, Progress, Request, RequestId, Title,
        ports::{Requests, StoreError},
    },
    tracker::{Reference, Selection},
};

/// A stored request has an inconsistent state.
#[derive(Debug, Error)]
#[error("stored item request has an inconsistent state `{0}`")]
pub struct ProgressError(String);

const SELECT: &str = "SELECT r.id, r.provider, r.scope, r.destination, r.title, r.description,
        r.fields, r.requested_at, r.state, r.attempted_at, r.detail, r.url,
        p.provider AS parent_provider, p.scope AS parent_scope, p.native_id AS parent_native_id,
        i.provider AS item_provider, i.scope AS item_scope, i.native_id AS item_native_id
    FROM item_requests r
    LEFT JOIN tracker_references p ON p.id = r.parent
    LEFT JOIN tracker_references i ON i.id = r.reference";

/// A row of `item_requests` with its parent as `parent_*` and its created item as `item_*`
/// columns.
struct RequestRow {
    id: String,
    provider: String,
    scope: String,
    destination: String,
    title: String,
    description: String,
    fields: String,
    requested_at: DateTime<Utc>,
    state: String,
    attempted_at: Option<DateTime<Utc>>,
    detail: Option<String>,
    url: Option<String>,
    parent: Option<ReferenceColumns>,
    item: Option<ReferenceColumns>,
}

impl RequestRow {
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            id: row.column("id")?,
            provider: row.column("provider")?,
            scope: row.column("scope")?,
            destination: row.column("destination")?,
            title: row.column("title")?,
            description: row.column("description")?,
            fields: row.column("fields")?,
            requested_at: row.time("requested_at")?,
            state: row.column("state")?,
            attempted_at: row.optional_time("attempted_at")?,
            detail: row.column("detail")?,
            url: row.column("url")?,
            parent: ReferenceColumns::read(row, "parent_")?,
            item: ReferenceColumns::read(row, "item_")?,
        })
    }
}

impl TryFrom<RequestRow> for Request {
    type Error = ReadError;

    fn try_from(row: RequestRow) -> Result<Self, Self::Error> {
        let tracker = Selection::new(&row.provider, &row.scope)
            .map_err(|e| ReadError::invalid("item scope", e))?;
        let destination = Destination::new(tracker, &row.destination);
        let fields: BTreeMap<String, String> =
            serde_json::from_str(&row.fields).map_err(|e| ReadError::invalid("item fields", e))?;
        let fields = fields
            .into_iter()
            .map(|(name, value)| Ok((FieldName::parse(&name)?, value)))
            .collect::<Result<Vec<_>, FieldError>>()
            .map_err(|e| ReadError::invalid("item fields", e))?;
        let parent = row.parent.map(Reference::try_from).transpose()?;
        let draft = Draft::new(
            Title::parse(&row.title).map_err(|e| ReadError::invalid("item title", e))?,
            &row.description,
            fields,
            parent,
        )
        .map_err(|e| ReadError::invalid("item fields", e))?;
        let item = row
            .item
            .map(Reference::try_from)
            .transpose()?
            .map(|reference| Created::new(reference, row.url));
        let progress = match (row.state.as_str(), row.attempted_at, item) {
            ("requested", None, None) => Progress::Requested {
                refusal: row.detail,
            },
            ("attempted", Some(at), None) => Progress::Attempted {
                at,
                detail: row.detail,
            },
            ("created", None, Some(item)) => Progress::Created {
                item,
                pending: row.detail,
            },
            ("complete", None, Some(item)) => Progress::Complete { item },
            _ => return Err(ReadError::invalid("item state", ProgressError(row.state))),
        };
        let id = RequestId::parse(&row.id).map_err(|e| ReadError::invalid("request ID", e))?;
        Ok(Request::restore(
            id,
            destination,
            draft,
            row.requested_at,
            progress,
        ))
    }
}

impl Store {
    fn lock_path(&self) -> Option<PathBuf> {
        let path = self.0.path().filter(|path| !path.is_empty())?;
        let mut lock = PathBuf::from(path).into_os_string();
        lock.push(".items.lock");
        Some(PathBuf::from(lock))
    }

    /// Recorded requests whose item is not yet established, oldest first.
    pub fn open_requests(&self) -> Result<Vec<Request>, ReadError> {
        self.requests(
            "WHERE r.state <> 'complete' ORDER BY r.requested_at, r.id",
            [],
        )
    }

    fn requests(
        &self,
        filter: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<Request>, ReadError> {
        let mut statement = self
            .0
            .prepare(&format!("{SELECT} {filter}"))
            .map_err(ReadError::storage)?;
        let mut rows = statement.query(values).map_err(ReadError::storage)?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().map_err(ReadError::storage)? {
            found.push(Request::try_from(RequestRow::read(row)?)?);
        }
        Ok(found)
    }
}

impl Requests for Store {
    type Guard = Option<File>;

    fn exclusive(&self) -> Result<Self::Guard, StoreError> {
        let Some(path) = self.lock_path() else {
            return Ok(None);
        };
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(StoreError::new)?;
        lock.lock().map_err(StoreError::new)?;
        Ok(Some(lock))
    }

    fn request(&self, id: RequestId) -> Result<Option<Request>, StoreError> {
        Ok(self
            .requests("WHERE r.id = ?", [id.to_string()])
            .map_err(StoreError::new)?
            .pop())
    }

    fn owner(&self, item: &Reference) -> Result<Option<RequestId>, StoreError> {
        let id: Option<String> = self
            .0
            .query_row(
                "SELECT r.id FROM item_requests r JOIN tracker_references t ON t.id = r.reference
                 WHERE t.provider = ? AND t.scope = ? AND t.native_id = ?",
                params![
                    item.provider().as_str(),
                    item.scope().as_str(),
                    item.native_id().as_str()
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::new)?;
        id.map(|id| RequestId::parse(&id).map_err(StoreError::new))
            .transpose()
    }

    fn record(&mut self, request: &Request) -> Result<(), StoreError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::new)?;
        let parent = request
            .draft()
            .parent()
            .map(|parent| tx.reference_id(parent))
            .transpose()
            .map_err(StoreError::new)?;
        let (attempted_at, detail) = match request.progress() {
            Progress::Requested { refusal } => (None, refusal.clone()),
            Progress::Attempted { at, detail } => (Some(at.stamp()), detail.clone()),
            Progress::Created { pending, .. } => (None, pending.clone()),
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
        tx.execute(
            "INSERT INTO item_requests(id, provider, scope, destination, title, description,
                 fields, parent, requested_at, state, attempted_at, detail, reference, url)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET state=excluded.state,
                 attempted_at=excluded.attempted_at, detail=excluded.detail,
                 reference=excluded.reference, url=excluded.url",
            params![
                request.id().to_string(),
                tracker.provider().as_str(),
                tracker.scope().as_str(),
                request.destination().detail(),
                request.draft().title().as_str(),
                request.draft().description(),
                serde_json::to_string(&fields).map_err(StoreError::new)?,
                parent,
                request.requested_at().stamp(),
                request.progress().as_str(),
                attempted_at,
                detail,
                reference,
                item.and_then(Created::url),
            ],
        )
        .map_err(StoreError::new)?;
        tx.commit().map_err(StoreError::new)?;
        Ok(())
    }
}
