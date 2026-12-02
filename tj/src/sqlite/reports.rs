use chrono::{DateTime, Utc};
use diesel::{
    Insertable, NullableExpressionMethods, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper, sqlite::Sqlite,
};
use uuid::Uuid;

use super::{DateTimeExt, ReadError, Store, schema::reports};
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

impl From<NumberRow> for Id<Report> {
    fn from(row: NumberRow) -> Self {
        u64::try_from(row.id)
            .ok()
            .and_then(|number| Id::new(number).ok())
            .expect("SQLite assigns positive row numbers and TJ never sets one")
    }
}

/// A row of `reports`. Only `tj` writes the table.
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
        let id = Id::from(row.number);
        let at = DateTime::parse_from_rfc3339(&row.recorded_at)
            .map_err(|e| ReadError::invalid("recorded_at", e))?
            .with_timezone(&Utc);
        let session = match (row.host, row.native_id) {
            (None, None) => None,
            (host, native_id) => Some(Handle::new(
                Host::parse(host.as_deref().unwrap_or_default())
                    .map_err(|e| ReadError::invalid("host", e))?,
                Uuid::parse_str(native_id.as_deref().unwrap_or_default())
                    .map_err(|e| ReadError::invalid("native_id", e))?,
            )),
        };
        Ok(Report::restore(
            id,
            Failure {
                at,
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

impl Reports for Store {
    fn record(&mut self, failure: &Failure) -> Result<Id<Report>, RecordError> {
        diesel::insert_into(reports::table)
            .values(NewReport::from(failure))
            .returning(NumberRow::as_returning())
            .get_result::<NumberRow>(&mut self.connection)
            .map(Id::from)
            .map_err(|e| RecordError::Unavailable(Box::new(e)))
    }

    fn list(&mut self) -> Result<Vec<Report>, ListError> {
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
