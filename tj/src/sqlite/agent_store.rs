use std::{collections::HashMap, fmt, path::Path, str::FromStr};

use diesel::{
    QueryableByName, RunQueryDsl,
    dsl::{select, sql},
    result::Error as DieselError,
    sql_query,
    sql_types::{BigInt, Bool, Text},
    sqlite::SqliteConnection,
};
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    PathExt, ReadError, SqliteConnectionExt, StorageError, Store,
    rows::ReferenceColumns,
    sessions::{
        Tables, WriteError,
        rows::{self, HandleColumns},
    },
    stored::Stored,
};
use crate::domain::{
    session::{Claim, Handle, Launch, Link, Resume, Session},
    tracker::Reference,
};

/// The migration histories of every released Agent Store schema.
const KNOWN: [&str; 5] = [
    "m20261108_000001_create_link_store",
    "m20261108_000002_add_launches",
    "m20261111_000001_add_worktree_ownership",
    "m20261112_000001_create_store",
    "m20261118_000001_record_resumes",
];

/// The Agent Store database cannot be imported without losing or misreading records.
#[derive(Debug, Error)]
pub enum ImportError {
    /// The source cannot be read as `SQLite`.
    #[error("cannot read the Agent Store database")]
    Source(#[source] StorageError),
    /// The source records a migration this importer does not understand.
    #[error("unsupported Agent Store migration {0}; nothing was imported")]
    Migration(String),
    /// An Agent Store row cannot be represented; the whole import is refused.
    #[error("{table} row {row} cannot be imported: {reason}; nothing was imported")]
    Row {
        /// The Agent Store table.
        table: &'static str,
        /// The Agent Store row id or key.
        row: String,
        /// Why it was refused.
        reason: String,
    },
    /// A pre-import copy of the workflow database could not be written.
    #[error("cannot back up the workflow database before importing")]
    Backup(#[source] StorageError),
    /// The pre-import copy's file could not be created without replacing another.
    #[error("cannot create a new backup file before importing")]
    BackupFile(#[source] std::io::Error),
    /// A source or workflow record could not be read.
    #[error("cannot read the records to import")]
    Read(#[source] ReadError),
    /// The workflow database could not record the import.
    #[error("cannot write the imported records")]
    Write(#[source] WriteError),
}

impl ImportError {
    /// The source database failed to run a statement.
    fn source(error: DieselError) -> Self {
        Self::Source(StorageError::from(error))
    }
}

/// What an import found and wrote.
#[derive(Debug, Default)]
pub struct ImportReport {
    /// The source's recorded migrations.
    pub migrations: Vec<String>,
    /// Sessions added.
    pub sessions: usize,
    /// Sessions already present, which keep their `TJentic` record.
    pub sessions_present: usize,
    /// Links added.
    pub links: usize,
    /// Tracker references in the source.
    pub references: usize,
    /// Launches added.
    pub launches: usize,
    /// Launches already present.
    pub launches_present: usize,
    /// Worktree claims added.
    pub claims: usize,
    /// Claims kept because the path already has an owner here.
    pub claims_present: usize,
    /// Guarded takeover receipts added.
    pub resumes: usize,
    /// Where the workflow database was copied before writing, unless this was a dry run.
    pub backup: Option<String>,
}

/// The Agent Store row an import step is working on, named in its refusal.
struct Key {
    table: &'static str,
    row: String,
}

impl Key {
    fn new(table: &'static str, row: impl fmt::Display) -> Self {
        Self {
            table,
            row: row.to_string(),
        }
    }

    /// Refuse the whole import because this row cannot be represented.
    fn refuse(&self, reason: impl fmt::Display) -> ImportError {
        ImportError::Row {
            table: self.table,
            row: self.row.clone(),
            reason: reason.to_string(),
        }
    }

    /// An invalid value refuses this row; a failed read is the database's.
    fn refuse_read(&self, error: ReadError) -> ImportError {
        match error {
            ReadError::Invalid { .. } => self.refuse(error),
            other => ImportError::Read(other),
        }
    }

    /// A broken constraint refuses this row; any other failure is the database's.
    fn refuse_storage(&self, error: StorageError) -> ImportError {
        match error {
            StorageError::Constraint(cause) => self.refuse(cause),
            other => ImportError::Write(WriteError::Storage(other)),
        }
    }

    /// An unrepresentable path or broken constraint refuses this row; any other failure is the
    /// database's.
    fn refuse_write(&self, error: WriteError) -> ImportError {
        match error {
            WriteError::Path(cause) => self.refuse(cause),
            WriteError::Storage(cause) => self.refuse_storage(cause),
        }
    }
}

/// A recorded Agent Store migration.
#[derive(QueryableByName)]
struct Migration {
    #[diesel(sql_type = Text)]
    version: Stored<String>,
}

/// A row of `work_item_references`, with the reference as `item_*` columns.
#[derive(QueryableByName)]
struct ReferenceRow {
    #[diesel(sql_type = BigInt)]
    id: Stored<i64>,
    #[diesel(embed)]
    item: ReferenceColumns,
}

/// A row of `session_links`, keyed by its session and reference row ids.
#[derive(QueryableByName)]
struct LinkRow {
    #[diesel(sql_type = BigInt)]
    session_id: Stored<i64>,
    #[diesel(sql_type = BigInt)]
    reference_id: Stored<i64>,
    #[diesel(embed)]
    link: rows::Link,
}

/// A row of `launches`, keyed by its row id.
#[derive(QueryableByName)]
struct LaunchRow {
    #[diesel(sql_type = BigInt)]
    id: Stored<i64>,
    #[diesel(embed)]
    launch: rows::Launch,
}

/// A row of `worktree_ownerships`, keyed by its path.
#[derive(QueryableByName)]
struct ClaimRow {
    #[diesel(sql_type = Text)]
    path: Stored<String>,
    #[diesel(embed)]
    claim: rows::Claim,
}

/// A row of `session_resumes` with its session as `session_*` columns.
#[derive(QueryableByName)]
struct ResumeRow {
    #[diesel(sql_type = BigInt)]
    session_id: Stored<i64>,
    #[diesel(sql_type = Text)]
    source: Stored<String>,
    #[diesel(sql_type = Text)]
    destination: Stored<String>,
    #[diesel(embed)]
    session: HandleColumns,
}

impl ResumeRow {
    /// Check every column, in order, for a value of its type.
    fn check(&self) -> Result<(), ReadError> {
        self.session.check()?;
        self.source.checked("source")?;
        self.destination.checked("destination")?;
        Ok(())
    }

    /// Whether the receipt names a session that has no row.
    fn misses_session(&self) -> bool {
        self.session.is_absent()
    }
}

impl TryFrom<ResumeRow> for Resume {
    type Error = ReadError;

    fn try_from(row: ResumeRow) -> Result<Self, Self::Error> {
        row.check()?;
        let launch =
            |text: &str| TypedUuid::from_str(text).map_err(|e| ReadError::invalid("launch_id", e));
        Ok(Resume {
            session: row.session.require()?,
            source: launch(&row.source.read("source")?)?,
            destination: launch(&row.destination.read("destination")?)?,
        })
    }
}

/// A read-only snapshot of TJ Agents' Agent Store database.
struct AgentStore(SqliteConnection);

impl AgentStore {
    /// Copy a consistent snapshot of the source into memory without writing to it.
    fn open(source: &Path) -> Result<Self, ImportError> {
        let copy = || {
            let mut source = source.read_only()?;
            source.distrust()?;
            let mut copy = source.copy()?;
            copy.distrust()?;
            Ok(copy)
        };
        copy().map(Self).map_err(ImportError::Source)
    }

    fn has_table(&mut self, name: &str) -> Result<bool, ImportError> {
        select(
            sql::<Bool>("EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=")
                .bind::<Text, _>(name)
                .sql(")"),
        )
        .get_result(&mut self.0)
        .map_err(ImportError::source)
    }

    fn has_column(&mut self, table: &str, column: &str) -> Result<bool, ImportError> {
        select(
            sql::<Bool>("EXISTS(SELECT 1 FROM pragma_table_info(")
                .bind::<Text, _>(table)
                .sql(") WHERE name=")
                .bind::<Text, _>(column)
                .sql(")"),
        )
        .get_result(&mut self.0)
        .map_err(ImportError::source)
    }

    /// The source's recorded migrations, oldest first.
    fn migrations(&mut self) -> Result<Vec<String>, ImportError> {
        if !self.has_table("seaql_migrations")? {
            return Ok(Vec::new());
        }
        sql_query("SELECT version FROM seaql_migrations ORDER BY version")
            .load::<Migration>(&mut self.0)
            .map_err(ImportError::source)?
            .into_iter()
            .map(|migration| {
                migration
                    .version
                    .read("version")
                    .map_err(|e| ImportError::Source(StorageError::Database(Box::new(e))))
            })
            .collect()
    }

    /// Every row a query returns, in order.
    fn rows<T: QueryableByName<diesel::sqlite::Sqlite> + 'static>(
        &mut self,
        query: &str,
    ) -> Result<Vec<T>, ImportError> {
        sql_query(query)
            .load(&mut self.0)
            .map_err(ImportError::source)
    }

    /// Record every Agent Store tracker reference, so the workflow store holds each one.
    fn import_references(
        &mut self,
        tables: &mut Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        let rows: Vec<ReferenceRow> = self.rows(
            "SELECT id, provider AS item_provider, scope AS item_scope,
                native_id AS item_native_id
             FROM work_item_references ORDER BY id",
        )?;
        for row in rows {
            let key = Key::new(
                "work_item_references",
                row.id.read("id").map_err(ImportError::Read)?,
            );
            let item = row
                .item
                .check()
                .and_then(|()| Option::<Reference>::try_from(row.item))
                .map_err(|e| key.refuse_read(e))?
                .ok_or_else(|| key.refuse("has no provider"))?;
            tables
                .0
                .reference_id(&item)
                .map_err(|e| key.refuse_storage(e))?;
            report.references += 1;
        }
        Ok(())
    }

    /// Record Agent Store sessions `TJentic` does not hold, and add their links to every session.
    fn import_sessions(
        &mut self,
        tables: &mut Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        // Each imported session, and whether this import must write it.
        let mut sessions: Vec<Session> = Vec::new();
        let mut changed: Vec<bool> = Vec::new();
        let mut by_row_id: HashMap<i64, usize> = HashMap::new();
        let mut by_handle: HashMap<Handle, i64> = HashMap::new();
        let rows: Vec<rows::Session> = self.rows(
            "SELECT id, host, native_id, cwd, worktree_path AS worktree, terminal_kind,
                terminal_id, wrapper_pid, wrapper_started_at, title, parent, launch_id,
                started_at, closing_requested_at, ended_at, end_reason
             FROM sessions ORDER BY id",
        )?;
        for row in rows {
            let id = row.id().map_err(ImportError::Read)?;
            let key = Key::new("sessions", id);
            let imported = Session::try_from((row, Vec::new())).map_err(|e| key.refuse_read(e))?;
            if let Some(first) = by_handle.insert(imported.id(), id) {
                return Err(key.refuse(format!("repeats session row {first}")));
            }
            let current = tables.session(imported.id()).map_err(ImportError::Read)?;
            let new = current.is_none();
            if new {
                report.sessions += 1;
            } else {
                report.sessions_present += 1;
            }
            let session = current.unwrap_or(imported);
            by_row_id.insert(id, sessions.len());
            sessions.push(session);
            changed.push(new);
        }
        let rows: Vec<LinkRow> = self.rows(
            "SELECT l.session_id, l.reference_id, l.role, l.linked_at,
                r.provider AS item_provider, r.scope AS item_scope,
                r.native_id AS item_native_id
             FROM session_links l LEFT JOIN work_item_references r ON r.id=l.reference_id",
        )?;
        for row in rows {
            let session = row
                .session_id
                .read("session_id")
                .map_err(ImportError::Read)?;
            let reference = row
                .reference_id
                .read("reference_id")
                .map_err(ImportError::Read)?;
            let key = Key::new("session_links", format!("{session}/{reference}"));
            row.link.check().map_err(|e| key.refuse_read(e))?;
            let (Some(&index), false) = (by_row_id.get(&session), row.link.misses_item()) else {
                return Err(key.refuse("links a missing session or reference"));
            };
            let link = Link::try_from(row.link).map_err(|e| key.refuse_read(e))?;
            if sessions[index].link_if_absent(
                link.item().clone(),
                link.role().clone(),
                link.linked_at(),
            ) {
                report.links += 1;
                changed[index] = true;
            }
        }
        for (session, changed) in sessions.iter().zip(changed) {
            if changed {
                let key = Key::new("sessions", session.id());
                tables
                    .save_session(session)
                    .map_err(|e| key.refuse_write(e))?;
            }
        }
        Ok(())
    }

    /// Record Agent Store launches `TJentic` does not hold, as launches TJ Agents started.
    fn import_launches(
        &mut self,
        tables: &mut Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        // Agent Store 0.2 has no open marker; its launches were never recorded as open tabs.
        let open = if self.has_column("launches", "open")? {
            "l.open"
        } else {
            "0"
        };
        let rows: Vec<LaunchRow> = self.rows(&format!(
            "SELECT l.id, l.launch_id, l.host, l.title, l.cwd, l.worktree_path AS worktree,
                l.terminal_kind, l.terminal_id, l.wrapper_pid, l.wrapper_started_at,
                l.reference_id AS reference, r.provider AS item_provider,
                r.scope AS item_scope, r.native_id AS item_native_id, l.parent,
                l.created_at, l.session_id AS session, s.host AS session_host,
                s.native_id AS session_native_id, l.closing_requested_at, l.ended_at,
                l.end_reason, {open} AS open, 'agent-store' AS origin
             FROM launches l
             LEFT JOIN work_item_references r ON r.id=l.reference_id
             LEFT JOIN sessions s ON s.id=l.session_id
             ORDER BY l.id"
        ))?;
        for row in rows {
            let key = Key::new("launches", row.id.read("id").map_err(ImportError::Read)?);
            row.launch.check().map_err(|e| key.refuse_read(e))?;
            if row.launch.misses_item() {
                return Err(key.refuse("links a missing reference"));
            }
            if row.launch.misses_session() {
                return Err(key.refuse("binds a missing session"));
            }
            let launch = Launch::try_from(row.launch).map_err(|e| key.refuse_read(e))?;
            if tables
                .insert_launch(&launch)
                .map_err(|e| key.refuse_write(e))?
            {
                report.launches += 1;
            } else {
                report.launches_present += 1;
            }
        }
        Ok(())
    }

    /// Record Agent Store worktree claims on paths `TJentic` has not claimed.
    fn import_claims(
        &mut self,
        tables: &mut Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        let rows: Vec<ClaimRow> = self.rows(
            "SELECT o.path, o.launch_id, o.claimed_at, s.host AS session_host,
                s.native_id AS session_native_id
             FROM worktree_ownerships o LEFT JOIN sessions s ON s.id=o.session_id",
        )?;
        for row in rows {
            let key = Key::new(
                "worktree_ownerships",
                row.path.read("path").map_err(ImportError::Read)?,
            );
            row.claim.check().map_err(|e| key.refuse_read(e))?;
            if row.claim.misses_session() {
                return Err(key.refuse("owned by a missing session"));
            }
            let claim = Claim::try_from(row.claim).map_err(|e| key.refuse_read(e))?;
            if tables
                .insert_claim(&claim)
                .map_err(|e| key.refuse_storage(e))?
            {
                report.claims += 1;
            } else {
                report.claims_present += 1;
            }
        }
        Ok(())
    }

    /// Record Agent Store takeover receipts.
    fn import_resumes(
        &mut self,
        tables: &mut Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        let rows: Vec<ResumeRow> = self.rows(
            "SELECT r.session_id, r.source_launch_id AS source,
                r.destination_launch_id AS destination, s.host AS session_host,
                s.native_id AS session_native_id
             FROM session_resumes r LEFT JOIN sessions s ON s.id=r.session_id",
        )?;
        for row in rows {
            let session = *row
                .session_id
                .checked("session_id")
                .map_err(ImportError::Read)?;
            let source = row
                .source
                .checked("source")
                .map_err(ImportError::Read)?
                .clone();
            let destination = row
                .destination
                .checked("destination")
                .map_err(ImportError::Read)?
                .clone();
            let key = Key::new(
                "session_resumes",
                format!("{session}/{source}/{destination}"),
            );
            row.check().map_err(|e| key.refuse_read(e))?;
            if row.misses_session() {
                return Err(key.refuse("names a missing session"));
            }
            let resume = Resume::try_from(row).map_err(|e| key.refuse_read(e))?;
            if tables
                .record_resume(&resume)
                .map_err(|e| key.refuse_storage(e))?
            {
                report.resumes += 1;
            }
        }
        Ok(())
    }
}

/// Why an import's transaction did not commit.
enum Unwritten {
    /// The import was refused or failed.
    Failed(ImportError),
    /// The import was a dry run, so it rolls back.
    DryRun,
}

impl From<DieselError> for Unwritten {
    fn from(error: DieselError) -> Self {
        Self::Failed(ImportError::Write(WriteError::Storage(StorageError::from(
            error,
        ))))
    }
}

impl Store {
    /// Import every Agent Store record into the workflow store in one transaction.
    ///
    /// The source is read from a snapshot and never written. Records `TJentic` already holds
    /// keep their `TJentic` values. Any row that cannot be represented refuses the whole import.
    /// Unless `dry_run`, the workflow database is first copied beside itself.
    pub fn import_agent_store(
        &mut self,
        source: &Path,
        backup_to: &Path,
        dry_run: bool,
    ) -> Result<ImportReport, ImportError> {
        let mut agent_store = AgentStore::open(source)?;
        let mut report = ImportReport {
            migrations: agent_store.migrations()?,
            ..ImportReport::default()
        };
        if let Some(unknown) = report
            .migrations
            .iter()
            .find(|m| !KNOWN.contains(&m.as_str()))
        {
            return Err(ImportError::Migration(unknown.clone()));
        }
        if !dry_run {
            // Claim the name first so a concurrent import cannot share or replace this copy.
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(backup_to)
                .map_err(ImportError::BackupFile)?;
            // `VACUUM INTO` fills the empty file with one committed snapshot.
            backup_to
                .uri("")
                .and_then(|uri| {
                    self.connection
                        .vacuum_into(None, &uri)
                        .map_err(StorageError::from)
                })
                .map_err(ImportError::Backup)?;
            backup_to.sync().map_err(ImportError::BackupFile)?;
            report.backup = Some(backup_to.display().to_string());
        }
        let written = self.connection.immediate_transaction(|tx| {
            let mut tables = Tables(tx);
            agent_store
                .import_references(&mut tables, &mut report)
                .map_err(Unwritten::Failed)?;
            agent_store
                .import_sessions(&mut tables, &mut report)
                .map_err(Unwritten::Failed)?;
            if agent_store
                .has_table("launches")
                .map_err(Unwritten::Failed)?
            {
                agent_store
                    .import_launches(&mut tables, &mut report)
                    .map_err(Unwritten::Failed)?;
            }
            if agent_store
                .has_table("worktree_ownerships")
                .map_err(Unwritten::Failed)?
            {
                agent_store
                    .import_claims(&mut tables, &mut report)
                    .map_err(Unwritten::Failed)?;
            }
            if agent_store
                .has_table("session_resumes")
                .map_err(Unwritten::Failed)?
            {
                agent_store
                    .import_resumes(&mut tables, &mut report)
                    .map_err(Unwritten::Failed)?;
            }
            if dry_run {
                Err(Unwritten::DryRun)
            } else {
                Ok(())
            }
        });
        match written {
            Ok(()) | Err(Unwritten::DryRun) => Ok(report),
            Err(Unwritten::Failed(error)) => Err(error),
        }
    }
}
