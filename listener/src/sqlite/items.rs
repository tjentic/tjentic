use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    path::PathBuf,
};

use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};
use thiserror::Error;

use super::{
    ReadError, StorageError, Store,
    sessions::{invalid, reference, reference_id, stamp, time},
};
use crate::domain::{
    item::{
        Created, Destination, Draft, FieldError, FieldName, Progress, Request, RequestId, Title,
        ports::{Requests, StoreError},
    },
    tracker::{Reference, Selection},
};

/// A stored request's content no longer produces its id.
#[derive(Debug, Error)]
#[error("stored item request {stored} does not match its content")]
pub struct IdentityError {
    stored: String,
}

/// A stored request has an inconsistent state.
#[derive(Debug, Error)]
#[error("stored item request has an inconsistent state `{0}`")]
pub struct ProgressError(String);

impl From<StorageError> for StoreError {
    fn from(error: StorageError) -> Self {
        Self(Box::new(error))
    }
}

impl From<ReadError> for StoreError {
    fn from(error: ReadError) -> Self {
        Self(Box::new(error))
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        StorageError::from(error).into()
    }
}

const SELECT: &str = "SELECT r.id, r.provider, r.scope, r.destination, r.title, r.description,
        r.fields, r.requested_at, r.state, r.attempted_at, r.detail, r.url,
        p.provider AS parent_provider, p.scope AS parent_scope, p.native_id AS parent_id,
        i.provider AS item_provider, i.scope AS item_scope, i.native_id AS item_id
    FROM item_requests r
    LEFT JOIN tracker_references p ON p.id = r.parent
    LEFT JOIN tracker_references i ON i.id = r.reference";

fn text(row: &Row<'_>, name: &str) -> Result<Option<String>, ReadError> {
    row.get(name).map_err(|e| invalid("item request", e))
}

fn required(row: &Row<'_>, name: &str) -> Result<String, ReadError> {
    row.get(name).map_err(|e| invalid("item request", e))
}

fn optional_reference(row: &Row<'_>, prefix: &str) -> Result<Option<Reference>, ReadError> {
    let column = |name: &str| text(row, &format!("{prefix}_{name}"));
    match (column("provider")?, column("scope")?, column("id")?) {
        (Some(provider), Some(scope), Some(id)) => Ok(Some(reference(&provider, &scope, &id)?)),
        _ => Ok(None),
    }
}

fn read(row: &Row<'_>) -> Result<Request, ReadError> {
    let get = |name: &str| required(row, name);
    let optional = |name: &str| text(row, name);
    let tracker =
        Selection::new(&get("provider")?, &get("scope")?).map_err(|e| invalid("item scope", e))?;
    let destination = Destination::new(tracker, &get("destination")?);
    let fields: BTreeMap<String, String> =
        serde_json::from_str(&get("fields")?).map_err(|e| invalid("item fields", e))?;
    let fields = fields
        .into_iter()
        .map(|(name, value)| Ok((FieldName::parse(&name)?, value)))
        .collect::<Result<Vec<_>, FieldError>>()
        .map_err(|e| invalid("item fields", e))?;
    let parent = optional_reference(row, "parent")?;
    let draft = Draft::new(
        Title::parse(&get("title")?).map_err(|e| invalid("item title", e))?,
        &get("description")?,
        fields,
        parent,
    )
    .map_err(|e| invalid("item fields", e))?;
    let url = optional("url")?;
    let item = optional_reference(row, "item")?.map(|reference| Created::new(reference, url));
    let detail = optional("detail")?;
    let state = get("state")?;
    let progress = match (state.as_str(), optional("attempted_at")?, item) {
        ("requested", None, None) => Progress::Requested { refusal: detail },
        ("attempted", Some(at), None) => Progress::Attempted {
            at: time("attempted_at", &at)?,
            detail,
        },
        ("created", None, Some(item)) => Progress::Created {
            item,
            pending: detail,
        },
        ("complete", None, Some(item)) => Progress::Complete { item },
        _ => return Err(invalid("item state", ProgressError(state))),
    };
    let request = Request::restore(
        destination,
        draft,
        time("requested_at", &get("requested_at")?)?,
        progress,
    );
    let stored = get("id")?;
    if request.id().to_string() != stored {
        return Err(invalid("item request", IdentityError { stored }));
    }
    Ok(request)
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
        let mut statement = self
            .0
            .prepare(&format!(
                "{SELECT} WHERE r.state <> 'complete' ORDER BY r.requested_at, r.id"
            ))
            .map_err(StorageError::from)?;
        let mut rows = statement.query([]).map_err(StorageError::from)?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().map_err(StorageError::from)? {
            found.push(read(row)?);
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
            .map_err(|e| StoreError(Box::new(e)))?;
        lock.lock().map_err(|e| StoreError(Box::new(e)))?;
        Ok(Some(lock))
    }

    fn request(&self, id: RequestId) -> Result<Option<Request>, StoreError> {
        let mut statement = self.0.prepare(&format!("{SELECT} WHERE r.id = ?"))?;
        let mut rows = statement.query([id.to_string()])?;
        match rows.next()? {
            Some(row) => Ok(Some(read(row)?)),
            None => Ok(None),
        }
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
            .optional()?;
        id.map(|id| RequestId::parse(&id).map_err(|e| StoreError(Box::new(e))))
            .transpose()
    }

    fn record(&mut self, request: &Request) -> Result<(), StoreError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let parent = request
            .draft()
            .parent()
            .map(|parent| reference_id(&tx, parent))
            .transpose()?;
        let (attempted_at, detail) = match request.progress() {
            Progress::Requested { refusal } => (None, refusal.clone()),
            Progress::Attempted { at, detail } => (Some(stamp(*at)), detail.clone()),
            Progress::Created { pending, .. } => (None, pending.clone()),
            Progress::Complete { .. } => (None, None),
        };
        let item = request.progress().item();
        let reference = item
            .map(|item| reference_id(&tx, item.reference()))
            .transpose()?;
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
                serde_json::to_string(&fields).map_err(|e| StoreError(Box::new(e)))?,
                parent,
                stamp(request.requested_at()),
                request.progress().as_str(),
                attempted_at,
                detail,
                reference,
                item.and_then(Created::url),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}
