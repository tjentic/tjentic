use std::{collections::HashMap, fmt, path::Path, str::FromStr, time::Duration};

use newtype_uuid::TypedUuid;
use rusqlite::{Connection, OpenFlags, Row, TransactionBehavior, backup};
use thiserror::Error;

use super::{
    ConnectionExt, ReadError, RowExt, StorageError, Store,
    rows::{MissingRow, ReferenceColumns},
    sessions::{
        Tables, WriteError,
        rows::{self, HandleColumns},
    },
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
    Source(#[source] rusqlite::Error),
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
    Backup(#[source] rusqlite::Error),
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

/// A row of `session_resumes` with its session as `session_*` columns.
struct ResumeRow {
    session: Option<HandleColumns>,
    source: String,
    destination: String,
}

impl ResumeRow {
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            session: HandleColumns::read(row, "session_")?,
            source: row.column("source")?,
            destination: row.column("destination")?,
        })
    }

    /// Whether the receipt names a session that has no row.
    fn misses_session(&self) -> bool {
        self.session.is_none()
    }
}

impl TryFrom<ResumeRow> for Resume {
    type Error = ReadError;

    fn try_from(row: ResumeRow) -> Result<Self, Self::Error> {
        let launch =
            |text: &str| TypedUuid::from_str(text).map_err(|e| ReadError::invalid("launch_id", e));
        Ok(Resume {
            session: row
                .session
                .ok_or_else(|| ReadError::invalid("session", MissingRow))?
                .try_into()?,
            source: launch(&row.source)?,
            destination: launch(&row.destination)?,
        })
    }
}

/// A read-only snapshot of TJ Agents' Agent Store database.
struct AgentStore(Connection);

impl AgentStore {
    /// Copy a consistent snapshot of the source into memory without writing to it.
    fn open(source: &Path) -> Result<Self, ImportError> {
        let original = Connection::open_with_flags(
            source,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(ImportError::Source)?;
        original
            .busy_timeout(Duration::from_secs(10))
            .map_err(ImportError::Source)?;
        let mut copy = Connection::open_in_memory().map_err(ImportError::Source)?;
        backup::Backup::new(&original, &mut copy)
            .and_then(|b| b.run_to_completion(256, Duration::ZERO, None))
            .map_err(ImportError::Source)?;
        Ok(Self(copy))
    }

    fn has_table(&self, name: &str) -> Result<bool, ImportError> {
        self.0
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
                [name],
                |r| r.get(0),
            )
            .map_err(ImportError::Source)
    }

    fn has_column(&self, table: &str, column: &str) -> Result<bool, ImportError> {
        self.0
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                [table, column],
                |r| r.get(0),
            )
            .map_err(ImportError::Source)
    }

    /// The source's recorded migrations, oldest first.
    fn migrations(&self) -> Result<Vec<String>, ImportError> {
        if !self.has_table("seaql_migrations")? {
            return Ok(Vec::new());
        }
        let mut statement = self
            .0
            .prepare("SELECT version FROM seaql_migrations ORDER BY version")
            .map_err(ImportError::Source)?;
        statement
            .query_map([], |r| r.get(0))
            .and_then(Iterator::collect)
            .map_err(ImportError::Source)
    }

    /// Visit every row a query returns, in order.
    fn each(
        &self,
        sql: &str,
        mut visit: impl FnMut(&Row<'_>) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let mut statement = self.0.prepare(sql).map_err(ImportError::Source)?;
        let mut rows = statement.query([]).map_err(ImportError::Source)?;
        while let Some(row) = rows.next().map_err(ImportError::Source)? {
            visit(row)?;
        }
        Ok(())
    }

    /// Record every Agent Store tracker reference, so the workflow store holds each one.
    fn import_references(
        &self,
        tables: &Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        self.each(
            "SELECT id, provider AS item_provider, scope AS item_scope,
                native_id AS item_native_id
             FROM work_item_references ORDER BY id",
            |row| {
                let key = Key::new(
                    "work_item_references",
                    row.column::<i64>("id").map_err(ImportError::Read)?,
                );
                let item = ReferenceColumns::read(row, "item_")
                    .and_then(|columns| columns.map(Reference::try_from).transpose())
                    .map_err(|e| key.refuse_read(e))?
                    .ok_or_else(|| key.refuse("has no provider"))?;
                tables
                    .0
                    .reference_id(&item)
                    .map_err(|e| key.refuse_storage(e))?;
                report.references += 1;
                Ok(())
            },
        )
    }

    /// Record Agent Store sessions `TJentic` does not hold, and add their links to every session.
    fn import_sessions(
        &self,
        tables: &Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        // Each imported session, and whether this import must write it.
        let mut sessions: Vec<Session> = Vec::new();
        let mut changed: Vec<bool> = Vec::new();
        let mut by_row_id: HashMap<i64, usize> = HashMap::new();
        let mut by_handle: HashMap<Handle, i64> = HashMap::new();
        self.each(
            "SELECT id, host, native_id, cwd, worktree_path AS worktree, terminal_kind,
                terminal_id, wrapper_pid, wrapper_started_at, title, parent, launch_id,
                started_at, closing_requested_at, ended_at, end_reason
             FROM sessions ORDER BY id",
            |row| {
                let id: i64 = row.column("id").map_err(ImportError::Read)?;
                let key = Key::new("sessions", id);
                let imported = rows::Session::read(row)
                    .and_then(Session::try_from)
                    .map_err(|e| key.refuse_read(e))?;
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
                Ok(())
            },
        )?;
        self.each(
            "SELECT l.session_id, l.reference_id, l.role, l.linked_at,
                r.provider AS item_provider, r.scope AS item_scope,
                r.native_id AS item_native_id
             FROM session_links l LEFT JOIN work_item_references r ON r.id=l.reference_id",
            |row| {
                let session: i64 = row.column("session_id").map_err(ImportError::Read)?;
                let reference: i64 = row.column("reference_id").map_err(ImportError::Read)?;
                let key = Key::new("session_links", format!("{session}/{reference}"));
                let link = rows::Link::read(row).map_err(|e| key.refuse_read(e))?;
                let (Some(&index), false) = (by_row_id.get(&session), link.misses_item()) else {
                    return Err(key.refuse("links a missing session or reference"));
                };
                let link = Link::try_from(link).map_err(|e| key.refuse_read(e))?;
                if sessions[index].link_if_absent(
                    link.item().clone(),
                    link.role().clone(),
                    link.linked_at(),
                ) {
                    report.links += 1;
                    changed[index] = true;
                }
                Ok(())
            },
        )?;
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
        &self,
        tables: &Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        // Agent Store 0.2 has no open marker; its launches were never recorded as open tabs.
        let open = if self.has_column("launches", "open")? {
            "l.open"
        } else {
            "0"
        };
        self.each(
            &format!(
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
            ),
            |row| {
                let key = Key::new(
                    "launches",
                    row.column::<i64>("id").map_err(ImportError::Read)?,
                );
                let launch = rows::Launch::read(row).map_err(|e| key.refuse_read(e))?;
                if launch.misses_item() {
                    return Err(key.refuse("links a missing reference"));
                }
                if launch.misses_session() {
                    return Err(key.refuse("binds a missing session"));
                }
                let launch = Launch::try_from(launch).map_err(|e| key.refuse_read(e))?;
                if tables
                    .insert_launch(&launch)
                    .map_err(|e| key.refuse_write(e))?
                {
                    report.launches += 1;
                } else {
                    report.launches_present += 1;
                }
                Ok(())
            },
        )
    }

    /// Record Agent Store worktree claims on paths `TJentic` has not claimed.
    fn import_claims(
        &self,
        tables: &Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        self.each(
            "SELECT o.path, o.launch_id, o.claimed_at, s.host AS session_host,
                s.native_id AS session_native_id
             FROM worktree_ownerships o LEFT JOIN sessions s ON s.id=o.session_id",
            |row| {
                let key = Key::new(
                    "worktree_ownerships",
                    row.column::<String>("path").map_err(ImportError::Read)?,
                );
                let claim = rows::Claim::read(row).map_err(|e| key.refuse_read(e))?;
                if claim.misses_session() {
                    return Err(key.refuse("owned by a missing session"));
                }
                let claim = Claim::try_from(claim).map_err(|e| key.refuse_read(e))?;
                if tables
                    .insert_claim(&claim)
                    .map_err(|e| key.refuse_storage(e))?
                {
                    report.claims += 1;
                } else {
                    report.claims_present += 1;
                }
                Ok(())
            },
        )
    }

    /// Record Agent Store takeover receipts.
    fn import_resumes(
        &self,
        tables: &Tables<'_>,
        report: &mut ImportReport,
    ) -> Result<(), ImportError> {
        self.each(
            "SELECT r.session_id, r.source_launch_id AS source,
                r.destination_launch_id AS destination, s.host AS session_host,
                s.native_id AS session_native_id
             FROM session_resumes r LEFT JOIN sessions s ON s.id=r.session_id",
            |row| {
                let session: i64 = row.column("session_id").map_err(ImportError::Read)?;
                let source: String = row.column("source").map_err(ImportError::Read)?;
                let destination: String = row.column("destination").map_err(ImportError::Read)?;
                let key = Key::new(
                    "session_resumes",
                    format!("{session}/{source}/{destination}"),
                );
                let resume = ResumeRow::read(row).map_err(|e| key.refuse_read(e))?;
                if resume.misses_session() {
                    return Err(key.refuse("names a missing session"));
                }
                let resume = Resume::try_from(resume).map_err(|e| key.refuse_read(e))?;
                if tables
                    .record_resume(&resume)
                    .map_err(|e| key.refuse_storage(e))?
                {
                    report.resumes += 1;
                }
                Ok(())
            },
        )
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
        let agent_store = AgentStore::open(source)?;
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
            let mut copy = Connection::open(backup_to).map_err(ImportError::Backup)?;
            backup::Backup::new(&self.0, &mut copy)
                .and_then(|b| b.run_to_completion(256, Duration::ZERO, None))
                .map_err(ImportError::Backup)?;
            report.backup = Some(backup_to.display().to_string());
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ImportError::Write(WriteError::Storage(e.into())))?;
        let tables = Tables(&tx);
        agent_store.import_references(&tables, &mut report)?;
        agent_store.import_sessions(&tables, &mut report)?;
        if agent_store.has_table("launches")? {
            agent_store.import_launches(&tables, &mut report)?;
        }
        if agent_store.has_table("worktree_ownerships")? {
            agent_store.import_claims(&tables, &mut report)?;
        }
        if agent_store.has_table("session_resumes")? {
            agent_store.import_resumes(&tables, &mut report)?;
        }
        if dry_run { tx.rollback() } else { tx.commit() }
            .map_err(|e| ImportError::Write(WriteError::Storage(e.into())))?;
        Ok(report)
    }
}
