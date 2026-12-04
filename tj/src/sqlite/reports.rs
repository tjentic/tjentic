use diesel::{
    Insertable, NullableExpressionMethods, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper, sqlite::Sqlite,
};
use thiserror::Error;
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, Store, schema::reports, stored::Stored,
    worker::Worker,
};
use crate::domain::{
    id::Id,
    owner::Host,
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

/// A row of `reports`. Its row number is an integer, since `SQLite` stores nothing else in a row
/// number; every other column is read as `Stored`, as the store's other rows are.
#[derive(Queryable, Selectable)]
#[diesel(table_name = reports, check_for_backend(Sqlite))]
struct ReportRow {
    #[diesel(embed)]
    number: NumberRow,
    recorded_at: Stored<String>,
    host: Stored<Option<String>>,
    native_id: Stored<Option<String>>,
    tj_version: Stored<String>,
    client_version: Stored<Option<String>>,
    command: Stored<String>,
    output: Stored<String>,
}

impl TryFrom<ReportRow> for Report {
    type Error = ReadError;

    fn try_from(row: ReportRow) -> Result<Self, Self::Error> {
        let session = if row.host.is_null() && row.native_id.is_null() {
            None
        } else {
            Some(Handle::new(
                Host::parse(&row.host.required("host")?)
                    .map_err(|e| ReadError::invalid("host", e))?,
                Uuid::parse_str(&row.native_id.required("native_id")?)
                    .map_err(|e| ReadError::invalid("native_id", e))?,
            ))
        };
        Ok(Report::restore(
            Id::try_from(row.number)?,
            Failure {
                at: row.recorded_at.time("recorded_at")?,
                session,
                tj_version: row.tj_version.read("tj_version")?,
                client_version: row.client_version.read("client_version")?,
                command: row.command.read("command")?,
                output: row.output.read("output")?,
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
            host: failure.session.map(|session| session.host().as_str()),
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

impl Store {
    pub(super) fn record_report(&mut self, failure: &Failure) -> Result<Id<Report>, RecordError> {
        // A damaged row numbered below 0 makes SQLite number the new one below 1 too, which is
        // refused, so the insert commits only with a number that can be read back.
        self.connection.write(
            |e| RecordError::Unavailable(Box::new(e)),
            |tx| {
                let row = diesel::insert_into(reports::table)
                    .values(NewReport::from(failure))
                    .returning(NumberRow::as_returning())
                    .get_result::<NumberRow>(tx)
                    .map_err(|e| RecordError::Unavailable(Box::new(e)))?;
                Id::try_from(row).map_err(|e| RecordError::Unavailable(Box::new(e)))
            },
        )
    }

    pub(super) fn reports(&mut self) -> Result<Vec<Report>, ListError> {
        reports::table
            .select(ReportRow::as_select())
            .order_by(reports::id)
            .load(&mut self.connection)
            .map_err(|e| ListError::Unavailable(Box::new(e)))?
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
