use diesel::{
    Insertable, NullableExpressionMethods, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper,
    result::Error as DieselError,
    sqlite::{Sqlite, SqliteConnection},
};
use thiserror::Error;
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store, StrExt, schema::reports,
    worker::Worker,
};
use crate::domain::{
    client::Client,
    id::Id,
    report::{
        Failure, Report,
        ports::{ListError, RecordError, Reports},
    },
    session::Handle,
};

/// A report's row number, which recording returns.
#[derive(Queryable, Selectable)]
#[diesel(table_name = reports, check_for_backend(Sqlite))]
struct NumberRow {
    #[diesel(select_expression = reports::id.assume_not_null())]
    id: i64,
}

/// A stored report number below 1, which `SQLite` never assigns but a row can be given.
#[derive(Debug, Error)]
#[error("report {0} has a number below 1")]
struct NumberError(i64);

impl TryFrom<NumberRow> for Id<Report> {
    type Error = ReadError;

    fn try_from(row: NumberRow) -> Result<Self, Self::Error> {
        u64::try_from(row.id)
            .ok()
            .and_then(|number| Id::new(number).ok())
            .ok_or_else(|| ReadError::invalid("id", NumberError(row.id)))
    }
}

/// A row of `reports`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = reports, check_for_backend(Sqlite))]
struct ReportRow {
    #[diesel(embed)]
    number: NumberRow,
    recorded_at: String,
    host: Option<String>,
    native_id: Option<String>,
    tj_version: String,
    client_version: Option<String>,
    command: String,
    output: String,
}

impl TryFrom<ReportRow> for Report {
    type Error = ReadError;

    fn try_from(row: ReportRow) -> Result<Self, Self::Error> {
        // The table's check holds both or neither.
        let session = match (&row.host, &row.native_id) {
            (Some(host), Some(native_id)) => Some(Handle::new(
                Client::parse(host).map_err(|e| ReadError::invalid("host", e))?,
                Uuid::parse_str(native_id).map_err(|e| ReadError::invalid("native_id", e))?,
            )),
            _ => None,
        };
        Ok(Report::restore(
            Id::try_from(row.number)?,
            Failure {
                at: row.recorded_at.time("recorded_at")?,
                session,
                tj_version: row.tj_version,
                client_version: row.client_version,
                command: row.command,
                output: row.output,
            },
        ))
    }
}

/// A failure's `reports` row as `tj` writes it.
#[derive(Insertable)]
#[diesel(table_name = reports)]
struct NewReport<'a> {
    recorded_at: String,
    host: Option<&'static str>,
    native_id: Option<String>,
    tj_version: &'a str,
    client_version: Option<&'a str>,
    command: &'a str,
    output: &'a str,
}

impl<'a> From<&'a Failure> for NewReport<'a> {
    fn from(failure: &'a Failure) -> Self {
        Self {
            recorded_at: failure.at.stamp(),
            host: failure.session.map(|session| session.client().as_str()),
            native_id: failure
                .session
                .map(|session| session.native_id().to_string()),
            tj_version: &failure.tj_version,
            client_version: failure.client_version.as_deref(),
            command: &failure.command,
            output: &failure.output,
        }
    }
}

/// Record `failure` through `connection`, in its caller's transaction, and return its number.
pub(super) fn insert(
    connection: &mut SqliteConnection,
    failure: &Failure,
) -> Result<i64, DieselError> {
    diesel::insert_into(reports::table)
        .values(NewReport::from(failure))
        .returning(NumberRow::as_returning())
        .get_result::<NumberRow>(connection)
        .map(|row| row.id)
}

impl Store {
    pub(super) fn record_report(&mut self, failure: &Failure) -> Result<Id<Report>, RecordError> {
        // A damaged row numbered below 0 makes SQLite number the new one below 1 too, which is
        // refused, so the insert commits only with a number that can be read back.
        self.connection.write(
            |e| RecordError::Unavailable(Box::new(StorageError::from(e))),
            |tx| {
                let id = insert(tx, failure)
                    .map_err(|e| RecordError::Unavailable(Box::new(StorageError::from(e))))?;
                Id::try_from(NumberRow { id }).map_err(|e| RecordError::Unavailable(Box::new(e)))
            },
        )
    }

    pub(super) fn reports(&mut self) -> Result<Vec<Report>, ListError> {
        reports::table
            .select(ReportRow::as_select())
            .order_by(reports::id)
            .load(&mut self.connection)
            .map_err(|e| ListError::Unavailable(Box::new(StorageError::from(e))))?
            .into_iter()
            .map(|row| Report::try_from(row).map_err(|e| ListError::Unavailable(Box::new(e))))
            .collect()
    }
}

impl Reports for Worker {
    async fn record(&self, failure: &Failure) -> Result<Id<Report>, RecordError> {
        let failure = failure.clone();
        self.run(move |store| store.record_report(&failure))
            .await
            .map_err(|e| RecordError::Unavailable(Box::new(e)))?
    }

    async fn list(&self) -> Result<Vec<Report>, ListError> {
        self.run(Store::reports)
            .await
            .map_err(|e| ListError::Unavailable(Box::new(e)))?
    }
}
