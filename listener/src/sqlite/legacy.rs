use super::{StorageError, Store, sessions::stamp};
use crate::domain::{
    owner::Host,
    session::{ClaimPath, EndReason, LaunchId, Role, Terminal, Title},
    tracker::Reference,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, backup, params};
use serde::Serialize;
use std::{collections::HashMap, path::Path, time::Duration};
use thiserror::Error;
use uuid::Uuid;

/// The migration histories of every released Agent Store schema.
const KNOWN: [&str; 5] = [
    "m20261108_000001_create_link_store",
    "m20261108_000002_add_launches",
    "m20261111_000001_add_worktree_ownership",
    "m20261112_000001_create_store",
    "m20261118_000001_record_resumes",
];

/// The legacy database cannot be imported without losing or misreading records.
#[derive(Debug, Error)]
pub enum ImportError {
    /// The source cannot be read as `SQLite`.
    #[error("cannot read the Agent Store database")]
    Source(#[source] rusqlite::Error),
    /// The source records a migration this importer does not understand.
    #[error("unsupported Agent Store migration {0}; nothing was imported")]
    Migration(String),
    /// A legacy row cannot be represented; the whole import is refused.
    #[error("{table} row {row} cannot be imported: {reason}; nothing was imported")]
    Row {
        /// The legacy table.
        table: &'static str,
        /// The legacy row id or key.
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
    /// The workflow database write failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// What an import found and wrote.
#[derive(Debug, Default, Serialize)]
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

fn refused(
    table: &'static str,
    row: impl std::fmt::Display,
    reason: impl std::fmt::Display,
) -> ImportError {
    ImportError::Row {
        table,
        row: row.to_string(),
        reason: reason.to_string(),
    }
}

fn time(table: &'static str, row: i64, text: &str) -> Result<String, ImportError> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| stamp(t.with_timezone(&Utc)))
        .map_err(|e| refused(table, row, format!("invalid time {text:?}: {e}")))
}

fn optional_time(
    table: &'static str,
    row: i64,
    text: Option<String>,
) -> Result<Option<String>, ImportError> {
    text.map(|t| time(table, row, &t)).transpose()
}

fn has_table(db: &Connection, name: &str) -> Result<bool, ImportError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
        [name],
        |r| r.get(0),
    )
    .map_err(ImportError::Source)
}

fn has_column(db: &Connection, table: &str, column: &str) -> Result<bool, ImportError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
        [table, column],
        |r| r.get(0),
    )
    .map_err(ImportError::Source)
}

/// Read a consistent snapshot of the source without writing to it.
fn snapshot(source: &Path) -> Result<Connection, ImportError> {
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
    Ok(copy)
}

fn validate_session(row: i64, host: &str, native: &str) -> Result<(), ImportError> {
    Host::parse(host).map_err(|e| refused("sessions", row, e))?;
    Uuid::parse_str(native)
        .map_err(|e| refused("sessions", row, format!("native id {native:?}: {e}")))?;
    Ok(())
}

fn validate_parts(
    table: &'static str,
    row: i64,
    terminal_kind: Option<&str>,
    title: Option<&str>,
    parent: Option<&str>,
    end_reason: Option<&str>,
    launch: Option<&str>,
) -> Result<(), ImportError> {
    if let Some(kind) = terminal_kind {
        Terminal::new(kind, None).map_err(|e| refused(table, row, e))?;
    }
    if let Some(title) = title {
        Title::parse(title).map_err(|e| refused(table, row, e))?;
    }
    if let Some(parent) = parent {
        crate::domain::session::Handle::parse(parent).map_err(|e| refused(table, row, e))?;
    }
    if let Some(reason) = end_reason {
        EndReason::parse(reason).map_err(|e| refused(table, row, e))?;
    }
    if let Some(launch) = launch {
        LaunchId::parse(launch).map_err(|e| refused(table, row, e))?;
    }
    Ok(())
}

impl Store {
    /// Import every Agent Store record into the workflow store in one transaction.
    ///
    /// The source is read from a snapshot and never written. Records `TJentic` already holds
    /// keep their `TJentic` values. Any row that cannot be represented refuses the whole import.
    /// Unless `dry_run`, the workflow database is first copied beside itself.
    pub fn import_legacy(
        &mut self,
        source: &Path,
        backup_to: &Path,
        dry_run: bool,
    ) -> Result<ImportReport, ImportError> {
        let legacy = snapshot(source)?;
        let mut report = ImportReport::default();
        if has_table(&legacy, "seaql_migrations")? {
            let mut statement = legacy
                .prepare("SELECT version FROM seaql_migrations ORDER BY version")
                .map_err(ImportError::Source)?;
            report.migrations = statement
                .query_map([], |r| r.get(0))
                .and_then(Iterator::collect)
                .map_err(ImportError::Source)?;
        }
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
            .map_err(StorageError::from)?;
        let references = import_references(&legacy, &tx, &mut report)?;
        let sessions = import_sessions(&legacy, &tx, &mut report)?;
        import_links(&legacy, &tx, &references, &sessions, &mut report)?;
        if has_table(&legacy, "launches")? {
            import_launches(&legacy, &tx, &references, &sessions, &mut report)?;
        }
        if has_table(&legacy, "worktree_ownerships")? {
            import_claims(&legacy, &tx, &sessions, &mut report)?;
        }
        if has_table(&legacy, "session_resumes")? {
            import_resumes(&legacy, &tx, &sessions, &mut report)?;
        }
        if dry_run {
            tx.rollback().map_err(StorageError::from)?;
        } else {
            tx.commit().map_err(StorageError::from)?;
        }
        Ok(report)
    }
}

/// Map each legacy reference id to its id here.
fn import_references(
    legacy: &Connection,
    tx: &Connection,
    report: &mut ImportReport,
) -> Result<HashMap<i64, i64>, ImportError> {
    let mut statement = legacy
        .prepare("SELECT id, provider, scope, native_id FROM work_item_references ORDER BY id")
        .map_err(ImportError::Source)?;
    let rows: Vec<(i64, String, String, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .and_then(Iterator::collect)
        .map_err(ImportError::Source)?;
    let mut ids = HashMap::new();
    for (row, provider, scope, native) in rows {
        // Re-validate; a stored legacy value must still be a canonical reference.
        let item = Reference::new(&provider, &scope, &native)
            .map_err(|e| refused("work_item_references", row, e))?;
        let id: i64 = tx
            .query_row(
                "INSERT INTO tracker_references(provider,scope,native_id) VALUES(?,?,?)
                 ON CONFLICT(provider,scope,native_id) DO UPDATE SET provider=excluded.provider
                 RETURNING id",
                params![
                    item.provider().as_str(),
                    item.scope().as_str(),
                    item.native_id().as_str()
                ],
                |r| r.get(0),
            )
            .map_err(StorageError::from)?;
        ids.insert(row, id);
        report.references += 1;
    }
    Ok(ids)
}

/// Map each legacy session id to its id here.
fn import_sessions(
    legacy: &Connection,
    tx: &Connection,
    report: &mut ImportReport,
) -> Result<HashMap<i64, i64>, ImportError> {
    let mut statement = legacy
        .prepare(
            "SELECT id, host, native_id, cwd, worktree_path, terminal_kind, terminal_id,
                wrapper_pid, wrapper_started_at, started_at, closing_requested_at, ended_at,
                end_reason, title, parent, launch_id FROM sessions ORDER BY id",
        )
        .map_err(ImportError::Source)?;
    let mut rows = statement.query([]).map_err(ImportError::Source)?;
    let mut ids = HashMap::new();
    while let Some(r) = rows.next().map_err(ImportError::Source)? {
        let source = |e| ImportError::Source(e);
        let row: i64 = r.get(0).map_err(source)?;
        let host: String = r.get(1).map_err(source)?;
        let native: String = r.get(2).map_err(source)?;
        validate_session(row, &host, &native)?;
        let terminal_kind: Option<String> = r.get(5).map_err(source)?;
        let title: Option<String> = r.get(13).map_err(source)?;
        let parent: Option<String> = r.get(14).map_err(source)?;
        let end_reason: Option<String> = r.get(12).map_err(source)?;
        let launch: Option<String> = r.get(15).map_err(source)?;
        validate_parts(
            "sessions",
            row,
            terminal_kind.as_deref(),
            title.as_deref(),
            parent.as_deref(),
            end_reason.as_deref(),
            launch.as_deref(),
        )?;
        let wrapper_pid: Option<i64> = r.get(7).map_err(source)?;
        if wrapper_pid.is_some_and(|pid| u32::try_from(pid).is_err()) {
            return Err(refused("sessions", row, "wrapper PID out of range"));
        }
        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM sessions WHERE host=? AND native_id=?",
                params![host, native],
                |q| q.get(0),
            )
            .optional()
            .map_err(StorageError::from)?;
        if let Some(id) = existing {
            ids.insert(row, id);
            report.sessions_present += 1;
            continue;
        }
        let id: i64 = tx
            .query_row(
                "INSERT INTO sessions(host,native_id,cwd,worktree,terminal_kind,terminal_id,
                    wrapper_pid,wrapper_started_at,started_at,closing_requested_at,ended_at,
                    end_reason,title,parent,launch_id)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING id",
                params![
                    host,
                    native,
                    r.get::<_, String>(3).map_err(source)?,
                    r.get::<_, Option<String>>(4).map_err(source)?,
                    terminal_kind,
                    r.get::<_, Option<String>>(6).map_err(source)?,
                    wrapper_pid,
                    optional_time("sessions", row, r.get(8).map_err(source)?)?,
                    time("sessions", row, &r.get::<_, String>(9).map_err(source)?)?,
                    optional_time("sessions", row, r.get(10).map_err(source)?)?,
                    optional_time("sessions", row, r.get(11).map_err(source)?)?,
                    end_reason,
                    title,
                    parent,
                    launch,
                ],
                |q| q.get(0),
            )
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::ConstraintViolation) => refused("sessions", row, e),
                _ => ImportError::Storage(StorageError::from(e)),
            })?;
        ids.insert(row, id);
        report.sessions += 1;
    }
    Ok(ids)
}

fn import_links(
    legacy: &Connection,
    tx: &Connection,
    references: &HashMap<i64, i64>,
    sessions: &HashMap<i64, i64>,
    report: &mut ImportReport,
) -> Result<(), ImportError> {
    let mut statement = legacy
        .prepare("SELECT session_id, reference_id, role, linked_at FROM session_links")
        .map_err(ImportError::Source)?;
    let rows: Vec<(i64, i64, String, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .and_then(Iterator::collect)
        .map_err(ImportError::Source)?;
    for (session, reference, role, linked_at) in rows {
        let key = format!("{session}/{reference}");
        Role::parse(&role).map_err(|e| refused("session_links", &key, e))?;
        let (Some(session), Some(reference)) = (sessions.get(&session), references.get(&reference))
        else {
            return Err(refused(
                "session_links",
                key,
                "links a missing session or reference",
            ));
        };
        let linked_at = DateTime::parse_from_rfc3339(&linked_at)
            .map(|t| stamp(t.with_timezone(&Utc)))
            .map_err(|e| refused("session_links", &key, e))?;
        report.links += tx
            .execute(
                "INSERT INTO session_links(session,reference,role,linked_at) VALUES(?,?,?,?)
                 ON CONFLICT(session,reference) DO NOTHING",
                params![session, reference, role, linked_at],
            )
            .map_err(StorageError::from)?;
    }
    Ok(())
}

fn import_launches(
    legacy: &Connection,
    tx: &Connection,
    references: &HashMap<i64, i64>,
    sessions: &HashMap<i64, i64>,
    report: &mut ImportReport,
) -> Result<(), ImportError> {
    // Agent Store 0.2 has no open marker; its launches were never recorded as open tabs.
    let open = if has_column(legacy, "launches", "open")? {
        "open"
    } else {
        "0"
    };
    let mut statement = legacy
        .prepare(&format!(
            "SELECT id, launch_id, host, title, cwd, worktree_path, terminal_kind, terminal_id,
                wrapper_pid, wrapper_started_at, reference_id, parent, created_at, session_id,
                closing_requested_at, ended_at, end_reason, {open} FROM launches ORDER BY id"
        ))
        .map_err(ImportError::Source)?;
    let mut rows = statement.query([]).map_err(ImportError::Source)?;
    while let Some(r) = rows.next().map_err(ImportError::Source)? {
        let source = |e| ImportError::Source(e);
        let row: i64 = r.get(0).map_err(source)?;
        let launch: String = r.get(1).map_err(source)?;
        let host: String = r.get(2).map_err(source)?;
        Host::parse(&host).map_err(|e| refused("launches", row, e))?;
        let title: String = r.get(3).map_err(source)?;
        let terminal_kind: Option<String> = r.get(6).map_err(source)?;
        let parent: Option<String> = r.get(11).map_err(source)?;
        let end_reason: Option<String> = r.get(16).map_err(source)?;
        validate_parts(
            "launches",
            row,
            terminal_kind.as_deref(),
            Some(&title),
            parent.as_deref(),
            end_reason.as_deref(),
            Some(&launch),
        )?;
        let pid: i64 = r.get(8).map_err(source)?;
        if u32::try_from(pid).is_err() {
            return Err(refused("launches", row, "wrapper PID out of range"));
        }
        let reference = match r.get::<_, Option<i64>>(10).map_err(source)? {
            Some(id) => Some(
                *references
                    .get(&id)
                    .ok_or_else(|| refused("launches", row, "links a missing reference"))?,
            ),
            None => None,
        };
        let session = match r.get::<_, Option<i64>>(13).map_err(source)? {
            Some(id) => Some(
                *sessions
                    .get(&id)
                    .ok_or_else(|| refused("launches", row, "binds a missing session"))?,
            ),
            None => None,
        };
        let added = tx
            .execute(
                "INSERT INTO launches(launch_id,host,title,cwd,worktree,terminal_kind,terminal_id,
                    wrapper_pid,wrapper_started_at,reference,parent,created_at,session,
                    closing_requested_at,ended_at,end_reason,open,origin)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,'agent-store')
                 ON CONFLICT(launch_id) DO NOTHING",
                params![
                    launch,
                    host,
                    title,
                    r.get::<_, String>(4).map_err(source)?,
                    r.get::<_, Option<String>>(5).map_err(source)?,
                    terminal_kind,
                    r.get::<_, Option<String>>(7).map_err(source)?,
                    pid,
                    time("launches", row, &r.get::<_, String>(9).map_err(source)?)?,
                    reference,
                    parent,
                    time("launches", row, &r.get::<_, String>(12).map_err(source)?)?,
                    session,
                    optional_time("launches", row, r.get(14).map_err(source)?)?,
                    optional_time("launches", row, r.get(15).map_err(source)?)?,
                    end_reason,
                    r.get::<_, bool>(17).map_err(source)?,
                ],
            )
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::ConstraintViolation) => refused("launches", row, e),
                _ => ImportError::Storage(StorageError::from(e)),
            })?;
        if added == 1 {
            report.launches += 1;
        } else {
            report.launches_present += 1;
        }
    }
    Ok(())
}

fn import_claims(
    legacy: &Connection,
    tx: &Connection,
    sessions: &HashMap<i64, i64>,
    report: &mut ImportReport,
) -> Result<(), ImportError> {
    let mut statement = legacy
        .prepare("SELECT path, session_id, launch_id, claimed_at FROM worktree_ownerships")
        .map_err(ImportError::Source)?;
    let rows: Vec<(String, i64, Option<String>, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .and_then(Iterator::collect)
        .map_err(ImportError::Source)?;
    for (path, session, launch, claimed_at) in rows {
        ClaimPath::new(Path::new(&path)).map_err(|e| refused("worktree_ownerships", &path, e))?;
        let Some(session) = sessions.get(&session) else {
            return Err(refused(
                "worktree_ownerships",
                path,
                "owned by a missing session",
            ));
        };
        let claimed_at = DateTime::parse_from_rfc3339(&claimed_at)
            .map(|t| stamp(t.with_timezone(&Utc)))
            .map_err(|e| refused("worktree_ownerships", &path, e))?;
        let added = tx
            .execute(
                "INSERT INTO worktree_claims(path,session,launch_id,claimed_at) VALUES(?,?,?,?)
                 ON CONFLICT(path) DO NOTHING",
                params![path, session, launch, claimed_at],
            )
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::ConstraintViolation) => {
                    refused("worktree_ownerships", &path, e)
                }
                _ => ImportError::Storage(StorageError::from(e)),
            })?;
        if added == 1 {
            report.claims += 1;
        } else {
            report.claims_present += 1;
        }
    }
    Ok(())
}

fn import_resumes(
    legacy: &Connection,
    tx: &Connection,
    sessions: &HashMap<i64, i64>,
    report: &mut ImportReport,
) -> Result<(), ImportError> {
    let mut statement = legacy
        .prepare("SELECT session_id, source_launch_id, destination_launch_id FROM session_resumes")
        .map_err(ImportError::Source)?;
    let rows: Vec<(i64, String, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .and_then(Iterator::collect)
        .map_err(ImportError::Source)?;
    for (session, source, destination) in rows {
        let key = format!("{session}/{source}/{destination}");
        let Some(session) = sessions.get(&session) else {
            return Err(refused("session_resumes", key, "names a missing session"));
        };
        report.resumes += tx
            .execute(
                "INSERT OR IGNORE INTO session_resumes(session,source,destination) VALUES(?,?,?)",
                params![session, source, destination],
            )
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::ConstraintViolation) => {
                    refused("session_resumes", &key, e)
                }
                _ => ImportError::Storage(StorageError::from(e)),
            })?;
    }
    Ok(())
}
