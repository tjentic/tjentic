use super::{ReadError, StorageError, Store};
use crate::domain::{
    owner::Host,
    session::{
        AlreadyEnded, Claim, ClaimOwner, ClaimPath, EndReason, Handle, Launch, LaunchEnded,
        LaunchId, Link, Placement, Processes, Role, Session, SessionParts, State, TakeOverError,
        Terminal, Title, Wrapper,
    },
    tracker::Reference,
};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use std::{error::Error, path::PathBuf};
use thiserror::Error;
use uuid::Uuid;

/// Stored paths must be UTF-8 so every TJ component reads the same text.
#[derive(Debug, Error)]
#[error("session paths must be valid UTF-8")]
pub struct PathEncodingError;

/// A record could not be written.
#[derive(Debug, Error)]
pub enum WriteError {
    /// A path cannot be stored.
    #[error(transparent)]
    Path(#[from] PathEncodingError),
    /// The write failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// A stored lifecycle has both a close request and an end, or an end without its reason.
#[derive(Debug, Error)]
#[error("inconsistent stored lifecycle")]
pub struct LifecycleError;

/// A launch could not be recorded or bound.
#[derive(Debug, Error)]
pub enum OpenError {
    /// The id already belongs to a different launch.
    #[error("launch {} is already recorded with a different owner", .0.as_str())]
    LaunchExists(LaunchId),
    /// The session cannot move into this launch.
    #[error(transparent)]
    TakeOver(#[from] TakeOverError),
    /// Existing records are invalid.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The write failed.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<StorageError> for OpenError {
    fn from(error: StorageError) -> Self {
        Self::Write(WriteError::Storage(error))
    }
}

/// A launch could not be ended.
#[derive(Debug, Error)]
pub enum EndError {
    /// No launch has this id.
    #[error("launch {} is not recorded", .0.as_str())]
    Unknown(LaunchId),
    /// The launch already ended.
    #[error(transparent)]
    Ended(#[from] LaunchEnded),
    /// Existing records are invalid.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The write failed.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<StorageError> for EndError {
    fn from(error: StorageError) -> Self {
        Self::Write(WriteError::Storage(error))
    }
}

/// A session could not be linked to a tracker item.
#[derive(Debug, Error)]
pub enum LinkError {
    /// The session has no record.
    #[error("session {0} is not registered")]
    NotRegistered(Handle),
    /// Existing records are invalid.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The write failed.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<StorageError> for LinkError {
    fn from(error: StorageError) -> Self {
        Self::Write(WriteError::Storage(error))
    }
}

/// A launch's native session could not be recorded after it started.
#[derive(Debug, Error)]
pub enum BindError {
    /// No launch has this id.
    #[error("launch {} is not recorded", .0.as_str())]
    Unknown(LaunchId),
    /// The launch already belongs to another session, or the session to another launch.
    #[error("launch {} or session {session} is already bound elsewhere", .launch.as_str())]
    Conflict {
        /// The launch.
        launch: LaunchId,
        /// The session.
        session: Handle,
    },
    /// The session cannot move into this launch.
    #[error(transparent)]
    TakeOver(#[from] TakeOverError),
    /// Existing records are invalid.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The write failed.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<StorageError> for BindError {
    fn from(error: StorageError) -> Self {
        Self::Write(WriteError::Storage(error))
    }
}

/// A worktree could not be claimed or released.
#[derive(Debug, Error)]
pub enum ClaimError {
    /// The session has no record.
    #[error("session {0} is not registered")]
    NotRegistered(Handle),
    /// The owner is not the session's active, exact launch binding.
    #[error("worktree ownership does not match the active session and launch")]
    Binding,
    /// Another owner holds the worktree.
    #[error("worktree {} is owned by {}", .0.path().as_str(), .0.owner().session)]
    Claimed(Box<Claim>),
    /// Existing records are invalid.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The write failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// A recorded launch with the session it binds, if any.
#[derive(Debug)]
pub struct Opened {
    /// The launch.
    pub launch: Launch,
    /// The bound session.
    pub session: Option<Session>,
    /// When the last TJ launch that ran this session's host ended, if one did. A host that
    /// still holds the session from then holds it with TJ's options.
    pub managed_until: Option<DateTime<Utc>>,
}

/// A finished launch and the session it still owned, if any.
#[derive(Debug)]
pub struct Ended {
    /// The launch.
    pub launch: Launch,
    /// The session, ended with it when it still belonged to this launch.
    pub session: Option<Session>,
}

/// Sessions linked to one tracker item.
#[derive(Debug)]
pub struct LinkedItem {
    /// The tracker item.
    pub item: Reference,
    /// Each linked session and its role.
    pub sessions: Vec<(Handle, Role)>,
}

pub(super) fn stamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

pub(super) fn invalid(
    field: &'static str,
    source: impl Error + Send + Sync + 'static,
) -> ReadError {
    ReadError::Invalid {
        field,
        source: Box::new(source),
    }
}

pub(super) fn time(field: &'static str, text: &str) -> Result<DateTime<Utc>, ReadError> {
    DateTime::parse_from_rfc3339(text)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|e| invalid(field, e))
}

fn column<T: rusqlite::types::FromSql>(row: &Row<'_>, name: &str) -> Result<T, ReadError> {
    row.get(name).map_err(|e| match e {
        rusqlite::Error::InvalidColumnType(..)
        | rusqlite::Error::FromSqlConversionFailure(..)
        | rusqlite::Error::IntegralValueOutOfRange(..) => invalid("session column", e),
        other => ReadError::Storage(StorageError::from(other)),
    })
}

fn text(path: &std::path::Path) -> Result<&str, PathEncodingError> {
    path.to_str().ok_or(PathEncodingError)
}

fn optional_text(path: Option<&std::path::Path>) -> Result<Option<&str>, PathEncodingError> {
    path.map(text).transpose()
}

fn state(
    owner: &'static str,
    closing: Option<String>,
    ended: Option<String>,
    reason: Option<String>,
) -> Result<State, ReadError> {
    match (closing, ended, reason) {
        (None, None, None) => Ok(State::Active),
        (Some(requested), None, None) => Ok(State::Closing {
            requested_at: time("closing_requested_at", &requested)?,
        }),
        (None, Some(at), Some(reason)) => Ok(State::Ended {
            at: time("ended_at", &at)?,
            reason: EndReason::parse(&reason).map_err(|e| invalid("end_reason", e))?,
        }),
        _ => Err(invalid(owner, LifecycleError)),
    }
}

type StateColumns = (Option<String>, Option<String>, Option<String>);

fn state_columns(state: &State) -> StateColumns {
    match state {
        State::Active => (None, None, None),
        State::Closing { requested_at } => (Some(stamp(*requested_at)), None, None),
        State::Ended { at, reason } => (None, Some(stamp(*at)), Some(reason.as_str().to_owned())),
    }
}

fn host(field: &'static str, text: &str) -> Result<Host, ReadError> {
    Host::parse(text).map_err(|e| invalid(field, e))
}

fn handle(field: &'static str, text: &str) -> Result<Handle, ReadError> {
    Handle::parse(text).map_err(|e| invalid(field, e))
}

fn terminal(kind: Option<String>, id: Option<&str>) -> Result<Option<Terminal>, ReadError> {
    kind.map(|kind| Terminal::new(&kind, id).map_err(|e| invalid("terminal_kind", e)))
        .transpose()
}

fn wrapper(pid: Option<i64>, started: Option<String>) -> Result<Option<Wrapper>, ReadError> {
    match (pid, started) {
        (Some(pid), Some(started)) => Ok(Some(Wrapper::new(
            u32::try_from(pid).map_err(|e| invalid("wrapper_pid", e))?,
            time("wrapper_started_at", &started)?,
        ))),
        (None, None) => Ok(None),
        _ => Err(invalid(
            "wrapper",
            std::io::Error::other("PID and start time must be stored together"),
        )),
    }
}

fn title(text: Option<String>) -> Result<Option<Title>, ReadError> {
    text.map(|t| Title::parse(&t).map_err(|e| invalid("title", e)))
        .transpose()
}

pub(super) fn reference(
    provider: &str,
    scope: &str,
    native_id: &str,
) -> Result<Reference, ReadError> {
    Reference::new(provider, scope, native_id).map_err(|e| invalid("tracker reference", e))
}

pub(super) fn reference_id(db: &Connection, item: &Reference) -> Result<i64, StorageError> {
    Ok(db.query_row(
        "INSERT INTO tracker_references(provider,scope,native_id) VALUES(?,?,?)
         ON CONFLICT(provider,scope,native_id) DO UPDATE SET provider=excluded.provider
         RETURNING id",
        params![
            item.provider().as_str(),
            item.scope().as_str(),
            item.native_id().as_str()
        ],
        |r| r.get(0),
    )?)
}

fn links(db: &Connection, session: i64) -> Result<Vec<Link>, ReadError> {
    let mut statement = db
        .prepare(
            "SELECT r.provider, r.scope, r.native_id, l.role, l.linked_at
             FROM session_links l JOIN tracker_references r ON r.id=l.reference
             WHERE l.session=? ORDER BY l.linked_at, r.id",
        )
        .map_err(StorageError::from)?;
    let mut rows = statement.query([session]).map_err(StorageError::from)?;
    let mut links = Vec::new();
    while let Some(row) = rows.next().map_err(StorageError::from)? {
        links.push(Link::restore(
            reference(
                &column::<String>(row, "provider")?,
                &column::<String>(row, "scope")?,
                &column::<String>(row, "native_id")?,
            )?,
            Role::parse(&column::<String>(row, "role")?).map_err(|e| invalid("role", e))?,
            time("linked_at", &column::<String>(row, "linked_at")?)?,
        ));
    }
    Ok(links)
}

fn read_session(db: &Connection, row: &Row<'_>) -> Result<Session, ReadError> {
    let id: i64 = column(row, "id")?;
    let host = host("host", &column::<String>(row, "host")?)?;
    let native: String = column(row, "native_id")?;
    let native = Uuid::parse_str(&native).map_err(|e| invalid("native_id", e))?;
    Ok(Session::restore(SessionParts {
        handle: Handle::new(host, native),
        cwd: PathBuf::from(column::<String>(row, "cwd")?),
        worktree: column::<Option<String>>(row, "worktree")?.map(PathBuf::from),
        terminal: terminal(
            column(row, "terminal_kind")?,
            column::<Option<String>>(row, "terminal_id")?.as_deref(),
        )?,
        wrapper: wrapper(
            column(row, "wrapper_pid")?,
            column(row, "wrapper_started_at")?,
        )?,
        title: title(column(row, "title")?)?,
        parent: column::<Option<String>>(row, "parent")?
            .map(|p| handle("parent", &p))
            .transpose()?,
        launch: column::<Option<String>>(row, "launch_id")?
            .map(|l| LaunchId::parse(&l).map_err(|e| invalid("launch_id", e)))
            .transpose()?,
        started_at: time("started_at", &column::<String>(row, "started_at")?)?,
        state: state(
            "session",
            column(row, "closing_requested_at")?,
            column(row, "ended_at")?,
            column(row, "end_reason")?,
        )?,
        links: links(db, id)?,
    }))
}

fn sessions_where(
    db: &Connection,
    filter: &str,
    value: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Session>, ReadError> {
    let mut statement = db
        .prepare(&format!(
            "SELECT * FROM sessions s {filter} ORDER BY s.started_at, s.id"
        ))
        .map_err(StorageError::from)?;
    let mut rows = statement.query(value).map_err(StorageError::from)?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next().map_err(StorageError::from)? {
        sessions.push(read_session(db, row)?);
    }
    Ok(sessions)
}

fn find_session(db: &Connection, handle: Handle) -> Result<Option<(i64, Session)>, ReadError> {
    let id: Option<i64> = db
        .query_row(
            "SELECT id FROM sessions WHERE host=? AND native_id=?",
            params![handle.host().as_str(), handle.id().to_string()],
            |r| r.get(0),
        )
        .optional()
        .map_err(StorageError::from)?;
    let Some(id) = id else {
        return Ok(None);
    };
    let mut sessions = sessions_where(db, "WHERE s.id=?", &[&id])?;
    Ok(sessions.pop().map(|session| (id, session)))
}

fn read_launch(db: &Connection, row: &Row<'_>) -> Result<Launch, ReadError> {
    let launch_id: String = column(row, "launch_id")?;
    let item = match column::<Option<i64>>(row, "reference")? {
        Some(id) => {
            let (provider, scope, native): (String, String, String) = db
                .query_row(
                    "SELECT provider,scope,native_id FROM tracker_references WHERE id=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(StorageError::from)?;
            Some(reference(&provider, &scope, &native)?)
        }
        None => None,
    };
    let session = match column::<Option<i64>>(row, "session")? {
        Some(id) => {
            let (host_text, native): (String, String) = db
                .query_row(
                    "SELECT host,native_id FROM sessions WHERE id=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(StorageError::from)?;
            Some(Handle::new(
                host("session host", &host_text)?,
                Uuid::parse_str(&native).map_err(|e| invalid("session native_id", e))?,
            ))
        }
        None => None,
    };
    let wrapper = wrapper(
        Some(column(row, "wrapper_pid")?),
        Some(column(row, "wrapper_started_at")?),
    )?
    .ok_or_else(|| invalid("wrapper", std::io::Error::other("missing launch wrapper")))?;
    Ok(Launch::restore(
        LaunchId::parse(&launch_id).map_err(|e| invalid("launch_id", e))?,
        Placement {
            host: host("host", &column::<String>(row, "host")?)?,
            cwd: PathBuf::from(column::<String>(row, "cwd")?),
            worktree: column::<Option<String>>(row, "worktree")?.map(PathBuf::from),
            terminal: terminal(
                column(row, "terminal_kind")?,
                column::<Option<String>>(row, "terminal_id")?.as_deref(),
            )?,
            title: title(column(row, "title")?)?,
            item,
            parent: column::<Option<String>>(row, "parent")?
                .map(|p| handle("parent", &p))
                .transpose()?,
        },
        wrapper,
        time("created_at", &column::<String>(row, "created_at")?)?,
        session,
        state(
            "launch",
            column(row, "closing_requested_at")?,
            column(row, "ended_at")?,
            column(row, "end_reason")?,
        )?,
        column::<i64>(row, "open")? != 0,
    ))
}

fn find_launch(db: &Connection, id: &LaunchId) -> Result<Option<Launch>, ReadError> {
    let mut statement = db
        .prepare("SELECT * FROM launches WHERE launch_id=?")
        .map_err(StorageError::from)?;
    let mut rows = statement.query([id.as_str()]).map_err(StorageError::from)?;
    match rows.next().map_err(StorageError::from)? {
        Some(row) => Ok(Some(read_launch(db, row)?)),
        None => Ok(None),
    }
}

/// Insert or update a session and its links. Returns the row id.
fn save_session(db: &Connection, session: &Session) -> Result<i64, WriteError> {
    let (closing, ended, reason) = state_columns(session.state());
    let id: i64 = db
        .query_row(
            "INSERT INTO sessions(host,native_id,cwd,worktree,terminal_kind,terminal_id,
                wrapper_pid,wrapper_started_at,title,parent,launch_id,started_at,
                closing_requested_at,ended_at,end_reason)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
             ON CONFLICT(host,native_id) DO UPDATE SET cwd=excluded.cwd,
                worktree=excluded.worktree, terminal_kind=excluded.terminal_kind,
                terminal_id=excluded.terminal_id, wrapper_pid=excluded.wrapper_pid,
                wrapper_started_at=excluded.wrapper_started_at, title=excluded.title,
                parent=excluded.parent, launch_id=excluded.launch_id,
                closing_requested_at=excluded.closing_requested_at,
                ended_at=excluded.ended_at, end_reason=excluded.end_reason
             RETURNING id",
            params![
                session.handle().host().as_str(),
                session.handle().id().to_string(),
                text(session.cwd())?,
                optional_text(session.worktree())?,
                session.terminal().map(Terminal::kind),
                session.terminal().and_then(Terminal::id),
                session.wrapper().map(|w| i64::from(w.pid())),
                session.wrapper().map(|w| stamp(w.started_at())),
                session.title().map(Title::as_str),
                session.parent().map(|p| p.to_string()),
                session.launch().map(LaunchId::as_str),
                stamp(session.started_at()),
                closing,
                ended,
                reason,
            ],
            |r| r.get(0),
        )
        .map_err(StorageError::from)?;
    for link in session.links() {
        let reference = reference_id(db, link.item())?;
        db.execute(
            "INSERT INTO session_links(session,reference,role,linked_at) VALUES(?,?,?,?)
             ON CONFLICT(session,reference) DO UPDATE SET role=excluded.role",
            params![id, reference, link.role().as_str(), stamp(link.linked_at())],
        )
        .map_err(StorageError::from)?;
    }
    Ok(id)
}

/// A launch that ends this way never started its native host.
pub const NOT_STARTED: &str = "not-started";

/// When the last TJ launch that actually ran this session's host ended.
fn managed_until(db: &Connection, handle: Handle) -> Result<Option<DateTime<Utc>>, ReadError> {
    let ended: Option<String> = db
        .query_row(
            "SELECT max(l.ended_at) FROM launches l JOIN sessions s ON s.id=l.session
             WHERE s.host=?1 AND s.native_id=?2 AND l.ended_at IS NOT NULL
               AND l.origin='tjentic' AND l.end_reason NOT IN (?3, 'not_started')",
            params![handle.host().as_str(), handle.id().to_string(), NOT_STARTED],
            |r| r.get(0),
        )
        .map_err(StorageError::from)?;
    ended.map(|text| time("ended_at", &text)).transpose()
}

fn insert_launch(db: &Connection, launch: &Launch) -> Result<(), WriteError> {
    let placement = launch.placement();
    let reference = placement
        .item
        .as_ref()
        .map(|item| reference_id(db, item))
        .transpose()?;
    db.execute(
        "INSERT INTO launches(launch_id,host,title,cwd,worktree,terminal_kind,terminal_id,
            wrapper_pid,wrapper_started_at,reference,parent,created_at,open)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            launch.id().as_str(),
            placement.host.as_str(),
            placement.title.as_ref().map(Title::as_str),
            text(&placement.cwd)?,
            optional_text(placement.worktree.as_deref())?,
            placement.terminal.as_ref().map(Terminal::kind),
            placement.terminal.as_ref().and_then(Terminal::id),
            i64::from(launch.wrapper().pid()),
            stamp(launch.wrapper().started_at()),
            reference,
            placement.parent.map(|p| p.to_string()),
            stamp(launch.created_at()),
            launch.is_open(),
        ],
    )
    .map_err(StorageError::from)?;
    Ok(())
}

fn save_launch_state(
    db: &Connection,
    launch: &Launch,
    session: Option<i64>,
) -> Result<(), StorageError> {
    let (closing, ended, reason) = state_columns(launch.state());
    db.execute(
        "UPDATE launches SET session=coalesce(?2,session), closing_requested_at=?3, ended_at=?4,
            end_reason=?5, open=?6 WHERE launch_id=?1",
        params![
            launch.id().as_str(),
            session,
            closing,
            ended,
            reason,
            launch.is_open()
        ],
    )?;
    Ok(())
}

impl Store {
    /// Record a TJ launch and, for a known native session, bind it in one write transaction.
    ///
    /// A session whose previous TJ wrapper still runs is refused. Otherwise the session moves
    /// into this launch with its claims from the previous launch, and a takeover receipt is
    /// recorded. Repeating the exact launch, wrapper and session returns the existing binding.
    pub fn open_launch(
        &mut self,
        launch: Launch,
        session: Option<Handle>,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Opened, OpenError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        if let Some(existing) = find_launch(&tx, launch.id())? {
            let bound = match session {
                Some(handle) => find_session(&tx, handle)?.map(|(_, s)| s),
                None => None,
            };
            let retry = existing.wrapper() == launch.wrapper()
                && existing.placement().host == launch.placement().host
                && existing.session() == session
                && bound.as_ref().is_none_or(|s| s.is_bound_to(&existing));
            if !retry {
                return Err(OpenError::LaunchExists(launch.id().clone()));
            }
            let managed_until = session
                .map(|h| managed_until(&tx, h))
                .transpose()?
                .flatten();
            return Ok(Opened {
                launch: existing,
                session: bound,
                managed_until,
            });
        }
        insert_launch(&tx, &launch)?;
        let mut launch = launch;
        let Some(handle) = session else {
            tx.commit().map_err(StorageError::from)?;
            return Ok(Opened {
                launch,
                session: None,
                managed_until: None,
            });
        };
        let managed_until = managed_until(&tx, handle)?;
        let (session, source) = match find_session(&tx, handle)? {
            None => (Session::begin(handle, &launch, now), None),
            Some((_, mut current)) => {
                let source = current.take_over(&launch, processes, now)?;
                (current, source)
            }
        };
        let row = save_session(&tx, &session)?;
        launch.bind(handle);
        save_launch_state(&tx, &launch, Some(row))?;
        if let Some(source) = source {
            tx.execute(
                "UPDATE worktree_claims SET launch_id=?3 WHERE session=?1 AND launch_id=?2",
                params![row, source.as_str(), launch.id().as_str()],
            )
            .map_err(StorageError::from)?;
            let recorded: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM launches WHERE launch_id=?)",
                    [source.as_str()],
                    |r| r.get(0),
                )
                .map_err(StorageError::from)?;
            if recorded {
                tx.execute(
                    "UPDATE launches SET open=0 WHERE launch_id=?",
                    [source.as_str()],
                )
                .map_err(StorageError::from)?;
                tx.execute(
                    "INSERT OR IGNORE INTO session_resumes(session,source,destination) VALUES(?,?,?)",
                    params![row, source.as_str(), launch.id().as_str()],
                )
                .map_err(StorageError::from)?;
            }
        }
        tx.commit().map_err(StorageError::from)?;
        Ok(Opened {
            launch,
            session: Some(session),
            managed_until,
        })
    }

    /// Record the native session a launch started once its id is known, as for a new Codex
    /// thread. A session another launch already owns is never moved by this.
    pub fn bind_launch(
        &mut self,
        id: &LaunchId,
        handle: Handle,
        processes: &impl Processes,
    ) -> Result<Session, BindError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        let mut launch = find_launch(&tx, id)?.ok_or_else(|| BindError::Unknown(id.clone()))?;
        let conflict = || BindError::Conflict {
            launch: id.clone(),
            session: handle,
        };
        match launch.session() {
            Some(bound) if bound == handle => {
                return find_session(&tx, handle)?
                    .map(|(_, session)| session)
                    .ok_or_else(conflict);
            }
            Some(_) => return Err(conflict()),
            None => {}
        }
        let mut session = match find_session(&tx, handle)? {
            Some((_, current)) if current.launch().is_some() => return Err(conflict()),
            Some((_, mut current)) => {
                current.take_over(&launch, processes, launch.created_at())?;
                current
            }
            None => Session::begin(handle, &launch, launch.created_at()),
        };
        if let State::Ended { at, reason } = launch.state() {
            match session.end(reason.clone(), *at) {
                Ok(()) | Err(AlreadyEnded(_)) => {}
            }
        }
        let row = save_session(&tx, &session)?;
        launch.bind(handle);
        save_launch_state(&tx, &launch, Some(row))?;
        tx.commit().map_err(StorageError::from)?;
        Ok(session)
    }

    /// Record that a launch's terminal finished, ending the session it still owns.
    pub fn end_launch(
        &mut self,
        id: &LaunchId,
        reason: &EndReason,
        now: DateTime<Utc>,
    ) -> Result<Ended, EndError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        let mut launch = find_launch(&tx, id)?.ok_or_else(|| EndError::Unknown(id.clone()))?;
        launch.end(reason.clone(), now)?;
        save_launch_state(&tx, &launch, None)?;
        let mut session = match launch.session() {
            Some(handle) => find_session(&tx, handle)?.map(|(_, s)| s),
            None => None,
        };
        if let Some(current) = session.as_mut()
            && current.launch() == Some(id)
        {
            match current.end(reason.clone(), now) {
                Ok(()) | Err(AlreadyEnded(_)) => {}
            }
            save_session(&tx, current)?;
        }
        tx.commit().map_err(StorageError::from)?;
        Ok(Ended { launch, session })
    }

    /// Link a recorded session to a tracker item, or change its role on that item.
    pub fn link(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        now: DateTime<Utc>,
    ) -> Result<Session, LinkError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        let (_, mut session) =
            find_session(&tx, handle)?.ok_or(LinkError::NotRegistered(handle))?;
        session.link(item, role, now);
        save_session(&tx, &session)?;
        tx.commit().map_err(StorageError::from)?;
        Ok(session)
    }

    /// Record a native conversation found outside TJ so it can be linked before its first launch.
    pub fn register_discovered(
        &mut self,
        handle: Handle,
        cwd: &std::path::Path,
        now: DateTime<Utc>,
    ) -> Result<(), WriteError> {
        self.0
            .execute(
                "INSERT INTO sessions(host,native_id,cwd,started_at) VALUES(?,?,?,?)
                 ON CONFLICT(host,native_id) DO NOTHING",
                params![
                    handle.host().as_str(),
                    handle.id().to_string(),
                    text(cwd)?,
                    stamp(now)
                ],
            )
            .map_err(StorageError::from)?;
        Ok(())
    }

    /// Claim an existing worktree for an active session and its exact launch binding.
    /// Repeating a claim by the same owner keeps the original claim time.
    pub fn claim(
        &mut self,
        owner: &ClaimOwner,
        path: &ClaimPath,
        now: DateTime<Utc>,
    ) -> Result<Claim, ClaimError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        let (row, session) =
            find_session(&tx, owner.session)?.ok_or(ClaimError::NotRegistered(owner.session))?;
        let launch = match &owner.launch {
            Some(id) => Some(find_launch(&tx, id)?.ok_or(ClaimError::Binding)?),
            None => None,
        };
        if !session.may_claim(launch.as_ref()) {
            return Err(ClaimError::Binding);
        }
        if let Some(existing) = claim_at(&tx, path)? {
            if existing.owner() == owner {
                return Ok(existing);
            }
            return Err(ClaimError::Claimed(Box::new(existing)));
        }
        tx.execute(
            "INSERT INTO worktree_claims(path,session,launch_id,claimed_at) VALUES(?,?,?,?)",
            params![
                path.as_str(),
                row,
                owner.launch.as_ref().map(LaunchId::as_str),
                stamp(now)
            ],
        )
        .map_err(StorageError::from)?;
        tx.commit().map_err(StorageError::from)?;
        Ok(Claim::restore(path.clone(), owner.clone(), now))
    }

    /// Release the owner's claim. Releasing an absent claim succeeds; another owner's is refused.
    pub fn release(&mut self, owner: &ClaimOwner, path: &ClaimPath) -> Result<(), ClaimError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        if let Some(existing) = claim_at(&tx, path)? {
            if existing.owner() != owner {
                return Err(ClaimError::Claimed(Box::new(existing)));
            }
            tx.execute("DELETE FROM worktree_claims WHERE path=?", [path.as_str()])
                .map_err(StorageError::from)?;
        }
        tx.commit().map_err(StorageError::from)?;
        Ok(())
    }

    /// Worktrees owned by exactly this session and launch, by path.
    pub fn claims(&self, owner: &ClaimOwner) -> Result<Vec<Claim>, ReadError> {
        let mut statement = self
            .0
            .prepare(
                "SELECT c.path, c.claimed_at FROM worktree_claims c JOIN sessions s ON s.id=c.session
                 WHERE s.host=?1 AND s.native_id=?2 AND c.launch_id IS ?3 ORDER BY c.path",
            )
            .map_err(StorageError::from)?;
        let mut rows = statement
            .query(params![
                owner.session.host().as_str(),
                owner.session.id().to_string(),
                owner.launch.as_ref().map(LaunchId::as_str)
            ])
            .map_err(StorageError::from)?;
        let mut claims = Vec::new();
        while let Some(row) = rows.next().map_err(StorageError::from)? {
            let path: String = column(row, "path")?;
            claims.push(Claim::restore(
                ClaimPath::new(std::path::Path::new(&path)).map_err(|e| invalid("path", e))?,
                owner.clone(),
                time("claimed_at", &column::<String>(row, "claimed_at")?)?,
            ));
        }
        Ok(claims)
    }

    /// One recorded session.
    pub fn session(&self, handle: Handle) -> Result<Option<Session>, ReadError> {
        Ok(find_session(&self.0, handle)?.map(|(_, s)| s))
    }

    /// Every recorded session, oldest first.
    pub fn sessions(&self) -> Result<Vec<Session>, ReadError> {
        sessions_where(&self.0, "", &[])
    }

    /// Sessions linked to a tracker item, oldest first.
    pub fn linked(&self, item: &Reference) -> Result<Vec<Session>, ReadError> {
        sessions_where(
            &self.0,
            "WHERE s.id IN (SELECT l.session FROM session_links l JOIN tracker_references r
               ON r.id=l.reference WHERE r.provider=? AND r.scope=? AND r.native_id=?)",
            &[
                &item.provider().as_str(),
                &item.scope().as_str(),
                &item.native_id().as_str(),
            ],
        )
    }

    /// Every tracker item that has linked sessions.
    pub fn items(&self) -> Result<Vec<LinkedItem>, ReadError> {
        let mut statement = self
            .0
            .prepare(
                "SELECT r.provider, r.scope, r.native_id, s.host, s.native_id AS session, l.role
                 FROM session_links l JOIN tracker_references r ON r.id=l.reference
                 JOIN sessions s ON s.id=l.session
                 ORDER BY r.provider, r.scope, r.native_id, l.linked_at, s.id",
            )
            .map_err(StorageError::from)?;
        let mut rows = statement.query([]).map_err(StorageError::from)?;
        let mut items: Vec<LinkedItem> = Vec::new();
        while let Some(row) = rows.next().map_err(StorageError::from)? {
            let item = reference(
                &column::<String>(row, "provider")?,
                &column::<String>(row, "scope")?,
                &column::<String>(row, "native_id")?,
            )?;
            let session = Handle::new(
                host("host", &column::<String>(row, "host")?)?,
                Uuid::parse_str(&column::<String>(row, "session")?)
                    .map_err(|e| invalid("native_id", e))?,
            );
            let role =
                Role::parse(&column::<String>(row, "role")?).map_err(|e| invalid("role", e))?;
            match items.last_mut() {
                Some(last) if last.item == item => last.sessions.push((session, role)),
                _ => items.push(LinkedItem {
                    item,
                    sessions: vec![(session, role)],
                }),
            }
        }
        Ok(items)
    }

    /// One recorded launch.
    pub fn launch(&self, id: &LaunchId) -> Result<Option<Launch>, ReadError> {
        find_launch(&self.0, id)
    }
}

fn claim_at(db: &Connection, path: &ClaimPath) -> Result<Option<Claim>, ReadError> {
    let found: Option<(String, String, Option<String>, String)> = db
        .query_row(
            "SELECT s.host, s.native_id, c.launch_id, c.claimed_at FROM worktree_claims c
             JOIN sessions s ON s.id=c.session WHERE c.path=?",
            [path.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(StorageError::from)?;
    found
        .map(|(host_text, native, launch, claimed)| {
            Ok(Claim::restore(
                path.clone(),
                ClaimOwner {
                    session: Handle::new(
                        host("host", &host_text)?,
                        Uuid::parse_str(&native).map_err(|e| invalid("native_id", e))?,
                    ),
                    launch: launch
                        .map(|l| LaunchId::parse(&l).map_err(|e| invalid("launch_id", e)))
                        .transpose()?,
                },
                time("claimed_at", &claimed)?,
            ))
        })
        .transpose()
}
