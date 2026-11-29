/// Rows of the session tables and their conversion to the session model.
pub(super) mod rows;

use std::path::Path;

use chrono::{DateTime, Utc};
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use rusqlite::{Connection, OptionalExtension, Params, Row, TransactionBehavior, params};
use thiserror::Error;

use super::{ConnectionExt, DateTimeExt, ReadError, StorageError, Store};
use crate::domain::{
    session::{
        self, AdoptError, Claim, ClaimOwner, ClaimPath, EndReason, Handle, Launch, LaunchEnded,
        Link, Resume, Role, Session, TakeOverError, Terminal, Title, ports::Processes,
    },
    tracker::Reference,
};
use rows::{HandleColumns, LaunchStateColumns, StateColumns};

/// Stored paths must be UTF-8 so every TJ component reads the same text.
#[derive(Debug, Error)]
#[error("session paths must be valid UTF-8")]
pub struct PathEncodingError;

/// Paths as the session tables store them.
#[ext(PathExt)]
impl Path {
    /// The stored text.
    fn text(&self) -> Result<&str, PathEncodingError> {
        self.to_str().ok_or(PathEncodingError)
    }
}

/// A record could not be written.
#[derive(Debug, Error)]
pub enum WriteError {
    /// A path cannot be stored.
    #[error(transparent)]
    Path(PathEncodingError),
    /// The database refused or failed the write.
    #[error(transparent)]
    Storage(StorageError),
}

impl WriteError {
    fn storage(error: rusqlite::Error) -> Self {
        Self::Storage(StorageError::from(error))
    }
}

/// A launch could not be recorded.
#[derive(Debug, Error)]
pub enum OpenError {
    /// The id already belongs to a different launch.
    #[error("launch {0} is already recorded with a different owner")]
    LaunchExists(TypedUuid<Launch>),
    /// The launch cannot start this session.
    #[error(transparent)]
    Bind(#[from] session::BindError),
    /// The session cannot move into this launch.
    #[error(transparent)]
    TakeOver(#[from] TakeOverError),
    /// The recorded launch or session could not be read.
    #[error("cannot read the recorded launch or session")]
    Read(#[source] ReadError),
    /// The launch could not be recorded.
    #[error("cannot record the launch")]
    Write(#[source] WriteError),
}

/// A launch could not be ended.
#[derive(Debug, Error)]
pub enum EndError {
    /// No launch has this id.
    #[error("launch {0} is not recorded")]
    Unknown(TypedUuid<Launch>),
    /// The launch already ended.
    #[error(transparent)]
    Ended(#[from] LaunchEnded),
    /// The recorded launch or session could not be read.
    #[error("cannot read the recorded launch or session")]
    Read(#[source] ReadError),
    /// The end could not be recorded.
    #[error("cannot record the launch's end")]
    Write(#[source] WriteError),
}

/// A session could not be linked to a tracker item.
#[derive(Debug, Error)]
pub enum LinkError {
    /// The session has no record.
    #[error("session {0} is not registered")]
    NotRegistered(Handle),
    /// The recorded session could not be read.
    #[error("cannot read the recorded session")]
    Read(#[source] ReadError),
    /// The link could not be recorded.
    #[error("cannot record the link")]
    Write(#[source] WriteError),
}

/// A launch's native session could not be recorded after it started.
#[derive(Debug, Error)]
pub enum BindError {
    /// No launch has this id.
    #[error("launch {0} is not recorded")]
    Unknown(TypedUuid<Launch>),
    /// The launch cannot record this session.
    #[error(transparent)]
    Launch(#[from] session::BindError),
    /// The session cannot move into this launch.
    #[error(transparent)]
    Adopt(#[from] AdoptError),
    /// The launch records a session that has no record.
    #[error("session {0} bound to the launch is not registered")]
    Missing(Handle),
    /// The recorded launch or session could not be read.
    #[error("cannot read the recorded launch or session")]
    Read(#[source] ReadError),
    /// The binding could not be recorded.
    #[error("cannot record the launch's session")]
    Write(#[source] WriteError),
}

/// A worktree could not be claimed.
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
    /// The recorded session, launch or claim could not be read.
    #[error("cannot read the recorded worktree claim")]
    Read(#[source] ReadError),
    /// The claim could not be recorded.
    #[error("cannot record the worktree claim")]
    Write(#[source] StorageError),
}

/// A worktree claim could not be released.
#[derive(Debug, Error)]
pub enum ReleaseError {
    /// Another owner holds the worktree.
    #[error("worktree {} is owned by {}", .0.path().as_str(), .0.owner().session)]
    Claimed(Box<Claim>),
    /// The recorded claim could not be read.
    #[error("cannot read the recorded worktree claim")]
    Read(#[source] ReadError),
    /// The release could not be recorded.
    #[error("cannot release the worktree claim")]
    Write(#[source] StorageError),
}

/// A recorded launch with the session it binds, if any.
#[derive(Debug)]
pub struct Opened {
    /// The launch.
    pub launch: Launch,
    /// The bound session.
    pub session: Option<Session>,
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

/// The session row a handle names, as an SQL scalar over two parameters.
const SESSION_ID: &str = "(SELECT id FROM sessions WHERE host=? AND native_id=?)";

const LAUNCHES: &str = "SELECT l.*,
        r.provider AS item_provider, r.scope AS item_scope, r.native_id AS item_native_id,
        s.host AS session_host, s.native_id AS session_native_id
    FROM launches l
    LEFT JOIN tracker_references r ON r.id=l.reference
    LEFT JOIN sessions s ON s.id=l.session";

const CLAIMS: &str = "SELECT c.path, c.launch_id, c.claimed_at,
        s.host AS session_host, s.native_id AS session_native_id
    FROM worktree_claims c JOIN sessions s ON s.id=c.session";

/// The session tables, read and written through one connection or transaction.
pub(super) struct Tables<'c>(pub(super) &'c Connection);

impl Tables<'_> {
    /// Read every row a query returns.
    fn rows<T>(
        &self,
        sql: &str,
        values: impl Params,
        read: impl Fn(&Row<'_>) -> Result<T, ReadError>,
    ) -> Result<Vec<T>, ReadError> {
        let mut statement = self.0.prepare(sql).map_err(ReadError::storage)?;
        let mut rows = statement.query(values).map_err(ReadError::storage)?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().map_err(ReadError::storage)? {
            found.push(read(row)?);
        }
        Ok(found)
    }

    /// One recorded session.
    pub(super) fn session(&self, handle: Handle) -> Result<Option<Session>, ReadError> {
        Ok(self
            .sessions(
                "WHERE s.host=? AND s.native_id=?",
                params![handle.host().as_str(), handle.native_id().to_string()],
            )?
            .pop())
    }

    /// Sessions matching a filter, oldest first.
    fn sessions(&self, filter: &str, values: impl Params) -> Result<Vec<Session>, ReadError> {
        let sql = format!("SELECT * FROM sessions s {filter} ORDER BY s.started_at, s.id");
        self.rows(&sql, values, rows::Session::read)?
            .into_iter()
            .map(|row| {
                let links = self.rows(
                    "SELECT l.role, l.linked_at, r.provider AS item_provider,
                        r.scope AS item_scope, r.native_id AS item_native_id
                     FROM session_links l JOIN tracker_references r ON r.id=l.reference
                     WHERE l.session=? ORDER BY l.linked_at, r.id",
                    [row.id],
                    rows::Link::read,
                )?;
                Session::try_from(row.with_links(links))
            })
            .collect()
    }

    /// One recorded launch.
    pub(super) fn launch(&self, id: TypedUuid<Launch>) -> Result<Option<Launch>, ReadError> {
        self.rows(
            &format!("{LAUNCHES} WHERE l.launch_id=?"),
            [id.to_string()],
            rows::Launch::read,
        )?
        .pop()
        .map(Launch::try_from)
        .transpose()
    }

    /// Record a session and its links, replacing its stored values.
    pub(super) fn save_session(&self, session: &Session) -> Result<(), WriteError> {
        self.write_session(
            session,
            "ON CONFLICT(host,native_id) DO UPDATE SET cwd=excluded.cwd,
                worktree=excluded.worktree, terminal_kind=excluded.terminal_kind,
                terminal_id=excluded.terminal_id, wrapper_pid=excluded.wrapper_pid,
                wrapper_started_at=excluded.wrapper_started_at, title=excluded.title,
                parent=excluded.parent, launch_id=excluded.launch_id,
                closing_requested_at=excluded.closing_requested_at,
                ended_at=excluded.ended_at, end_reason=excluded.end_reason",
        )
        .map(|_| ())
    }

    /// Record a session and its links unless it is already recorded. Returns whether it was
    /// added.
    pub(super) fn insert_session(&self, session: &Session) -> Result<bool, WriteError> {
        self.write_session(session, "ON CONFLICT(host,native_id) DO NOTHING")
    }

    fn write_session(&self, session: &Session, on_conflict: &str) -> Result<bool, WriteError> {
        let handle = session.id();
        let state = StateColumns::from(session.state());
        let row: Option<i64> = self
            .0
            .query_row(
                &format!(
                    "INSERT INTO sessions(host,native_id,cwd,worktree,terminal_kind,terminal_id,
                        wrapper_pid,wrapper_started_at,title,parent,launch_id,started_at,
                        closing_requested_at,ended_at,end_reason)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) {on_conflict} RETURNING id"
                ),
                params![
                    handle.host().as_str(),
                    handle.native_id().to_string(),
                    session.cwd().text().map_err(WriteError::Path)?,
                    session
                        .worktree()
                        .map(Path::text)
                        .transpose()
                        .map_err(WriteError::Path)?,
                    session.terminal().map(Terminal::kind),
                    session.terminal().and_then(Terminal::id),
                    session.wrapper().map(|w| i64::from(w.pid())),
                    session.wrapper().map(|w| w.started_at().stamp()),
                    session.title().map(Title::as_str),
                    session.parent().map(|p| p.to_string()),
                    session.launch().map(|id| id.to_string()),
                    session.started_at().stamp(),
                    state.closing_requested_at.map(|t| t.stamp()),
                    state.ended_at.map(|t| t.stamp()),
                    state.end_reason,
                ],
                |r| r.get(0),
            )
            .optional()
            .map_err(WriteError::storage)?;
        let Some(row) = row else {
            return Ok(false);
        };
        for link in session.links() {
            let reference = self
                .0
                .reference_id(link.item())
                .map_err(WriteError::Storage)?;
            self.0
                .execute(
                    "INSERT INTO session_links(session,reference,role,linked_at) VALUES(?,?,?,?)
                     ON CONFLICT(session,reference) DO UPDATE SET role=excluded.role",
                    params![
                        row,
                        reference,
                        link.role().as_str(),
                        link.linked_at().stamp()
                    ],
                )
                .map_err(WriteError::storage)?;
        }
        Ok(true)
    }

    /// Record a launch unless its id is already recorded. Its session must be recorded first.
    /// Returns whether it was added.
    pub(super) fn insert_launch(&self, launch: &Launch) -> Result<bool, WriteError> {
        let placement = launch.placement();
        let reference = placement
            .item
            .as_ref()
            .map(|item| self.0.reference_id(item))
            .transpose()
            .map_err(WriteError::Storage)?;
        let state = LaunchStateColumns::from(launch.state());
        let session = launch.session();
        let added = self
            .0
            .execute(
                &format!(
                    "INSERT INTO launches(launch_id,host,title,cwd,worktree,terminal_kind,
                        terminal_id,wrapper_pid,wrapper_started_at,reference,parent,created_at,
                        session,closing_requested_at,ended_at,end_reason,open,origin)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,{SESSION_ID},?,?,?,?,?)
                     ON CONFLICT(launch_id) DO NOTHING"
                ),
                params![
                    launch.id().to_string(),
                    placement.host.as_str(),
                    placement.title.as_ref().map(Title::as_str),
                    placement.cwd.text().map_err(WriteError::Path)?,
                    placement
                        .worktree
                        .as_deref()
                        .map(Path::text)
                        .transpose()
                        .map_err(WriteError::Path)?,
                    placement.terminal.as_ref().map(Terminal::kind),
                    placement.terminal.as_ref().and_then(Terminal::id),
                    i64::from(launch.wrapper().pid()),
                    launch.wrapper().started_at().stamp(),
                    reference,
                    placement.parent.map(|p| p.to_string()),
                    launch.created_at().stamp(),
                    session.map(|h| h.host().as_str()),
                    session.map(|h| h.native_id().to_string()),
                    state.lifecycle.closing_requested_at.map(|t| t.stamp()),
                    state.lifecycle.ended_at.map(|t| t.stamp()),
                    state.lifecycle.end_reason,
                    state.open,
                    launch.origin().as_str(),
                ],
            )
            .map_err(WriteError::storage)?;
        Ok(added == 1)
    }

    /// Record a launch's session and lifecycle.
    pub(super) fn save_launch(&self, launch: &Launch) -> Result<(), StorageError> {
        let state = LaunchStateColumns::from(launch.state());
        let session = launch.session();
        self.0
            .execute(
                &format!(
                    "UPDATE launches SET session={SESSION_ID}, closing_requested_at=?,
                        ended_at=?, end_reason=?, open=? WHERE launch_id=?"
                ),
                params![
                    session.map(|h| h.host().as_str()),
                    session.map(|h| h.native_id().to_string()),
                    state.lifecycle.closing_requested_at.map(|t| t.stamp()),
                    state.lifecycle.ended_at.map(|t| t.stamp()),
                    state.lifecycle.end_reason,
                    state.open,
                    launch.id().to_string(),
                ],
            )
            .map_err(StorageError::from)?;
        Ok(())
    }

    /// Move the session's claims from the launch that held it to the one that took it over.
    fn transfer_claims(&self, resume: &Resume) -> Result<(), StorageError> {
        self.0
            .execute(
                &format!(
                    "UPDATE worktree_claims SET launch_id=?
                     WHERE session={SESSION_ID} AND launch_id=?"
                ),
                params![
                    resume.destination.to_string(),
                    resume.session.host().as_str(),
                    resume.session.native_id().to_string(),
                    resume.source.to_string(),
                ],
            )
            .map_err(StorageError::from)?;
        Ok(())
    }

    /// Record a takeover receipt unless it is already recorded. Both launches and the session
    /// must be recorded. Returns whether it was added.
    pub(super) fn record_resume(&self, resume: &Resume) -> Result<bool, StorageError> {
        self.0
            .execute(
                &format!(
                    "INSERT INTO session_resumes(session,source,destination)
                     VALUES({SESSION_ID},?,?) ON CONFLICT DO NOTHING"
                ),
                params![
                    resume.session.host().as_str(),
                    resume.session.native_id().to_string(),
                    resume.source.to_string(),
                    resume.destination.to_string(),
                ],
            )
            .map(|added| added == 1)
            .map_err(StorageError::from)
    }

    fn claim_at(&self, path: &ClaimPath) -> Result<Option<Claim>, ReadError> {
        self.rows(
            &format!("{CLAIMS} WHERE c.path=?"),
            [path.as_str()],
            rows::Claim::read,
        )?
        .pop()
        .map(Claim::try_from)
        .transpose()
    }

    fn claims(&self, owner: &ClaimOwner) -> Result<Vec<Claim>, ReadError> {
        self.rows(
            &format!(
                "{CLAIMS} WHERE s.host=? AND s.native_id=? AND c.launch_id IS ? ORDER BY c.path"
            ),
            params![
                owner.session.host().as_str(),
                owner.session.native_id().to_string(),
                owner.launch.map(|id| id.to_string())
            ],
            rows::Claim::read,
        )?
        .into_iter()
        .map(Claim::try_from)
        .collect()
    }

    /// Record a claim unless its path is already claimed. Returns whether it was added.
    pub(super) fn insert_claim(&self, claim: &Claim) -> Result<bool, StorageError> {
        let owner = claim.owner();
        self.0
            .execute(
                &format!(
                    "INSERT INTO worktree_claims(path,session,launch_id,claimed_at)
                     VALUES(?,{SESSION_ID},?,?) ON CONFLICT(path) DO NOTHING"
                ),
                params![
                    claim.path().as_str(),
                    owner.session.host().as_str(),
                    owner.session.native_id().to_string(),
                    owner.launch.map(|id| id.to_string()),
                    claim.claimed_at().stamp(),
                ],
            )
            .map(|added| added == 1)
            .map_err(StorageError::from)
    }

    fn delete_claim(&self, path: &ClaimPath) -> Result<(), StorageError> {
        self.0
            .execute("DELETE FROM worktree_claims WHERE path=?", [path.as_str()])
            .map_err(StorageError::from)?;
        Ok(())
    }

    fn items(&self) -> Result<Vec<LinkedItem>, ReadError> {
        let links = self.rows(
            "SELECT r.provider AS item_provider, r.scope AS item_scope,
                r.native_id AS item_native_id, s.host AS session_host,
                s.native_id AS session_native_id, l.role, l.linked_at
             FROM session_links l JOIN tracker_references r ON r.id=l.reference
             JOIN sessions s ON s.id=l.session
             ORDER BY r.provider, r.scope, r.native_id, l.linked_at, s.id",
            [],
            |row| {
                Ok((
                    rows::Link::read(row)?,
                    HandleColumns::require(row, "session_")?,
                ))
            },
        )?;
        let mut items: Vec<LinkedItem> = Vec::new();
        for (link, session) in links {
            let link = Link::try_from(link)?;
            let session = Handle::try_from(session)?;
            let (item, role) = (link.item().clone(), link.role().clone());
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
}

impl Store {
    /// Record a TJ launch and, for a known native session, bind it in one write transaction.
    ///
    /// A session whose previous TJ wrapper still runs is refused. Otherwise the session moves
    /// into this launch with its claims from the previous launch, and a takeover receipt is
    /// recorded. Repeating the exact launch, wrapper and session returns the existing binding.
    pub fn open_launch(
        &mut self,
        mut launch: Launch,
        session: Option<Handle>,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Opened, OpenError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| OpenError::Write(WriteError::storage(e)))?;
        let tables = Tables(&tx);
        if let Some(existing) = tables.launch(launch.id()).map_err(OpenError::Read)? {
            let bound = match session {
                Some(handle) => tables.session(handle).map_err(OpenError::Read)?,
                None => None,
            };
            let retry = existing.is_repeated_by(&launch, session)
                && bound.as_ref().is_none_or(|s| s.is_bound_to(&existing));
            if !retry {
                return Err(OpenError::LaunchExists(launch.id()));
            }
            return Ok(Opened {
                launch: existing,
                session: bound,
            });
        }
        let Some(handle) = session else {
            tables.insert_launch(&launch).map_err(OpenError::Write)?;
            tx.commit()
                .map_err(|e| OpenError::Write(WriteError::storage(e)))?;
            return Ok(Opened {
                launch,
                session: None,
            });
        };
        launch.bind(handle)?;
        let (session, resume) = match tables.session(handle).map_err(OpenError::Read)? {
            Some(mut current) => {
                let resume = current.take_over(&launch, processes, now)?;
                (current, resume)
            }
            None => (Session::begin(handle, &launch, now), None),
        };
        tables.save_session(&session).map_err(OpenError::Write)?;
        tables.insert_launch(&launch).map_err(OpenError::Write)?;
        if let Some(resume) = resume {
            let write = |e| OpenError::Write(WriteError::Storage(e));
            tables.transfer_claims(&resume).map_err(write)?;
            if let Some(mut previous) = tables.launch(resume.source).map_err(OpenError::Read)? {
                previous.detach();
                tables.save_launch(&previous).map_err(write)?;
                tables.record_resume(&resume).map_err(write)?;
            }
        }
        tx.commit()
            .map_err(|e| OpenError::Write(WriteError::storage(e)))?;
        Ok(Opened {
            launch,
            session: Some(session),
        })
    }

    /// Record the native session a launch started once its id is known, as for a new Codex
    /// thread. A session another launch already owns is never moved by this.
    pub fn bind_launch(
        &mut self,
        id: TypedUuid<Launch>,
        handle: Handle,
        processes: &impl Processes,
    ) -> Result<Session, BindError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BindError::Write(WriteError::storage(e)))?;
        let tables = Tables(&tx);
        let mut launch = tables
            .launch(id)
            .map_err(BindError::Read)?
            .ok_or_else(|| BindError::Unknown(id))?;
        if launch.session() == Some(handle) {
            return tables
                .session(handle)
                .map_err(BindError::Read)?
                .ok_or(BindError::Missing(handle));
        }
        launch.bind(handle)?;
        let session = match tables.session(handle).map_err(BindError::Read)? {
            Some(mut current) => {
                current.adopt(&launch, processes)?;
                current
            }
            None => Session::started_by(handle, &launch),
        };
        tables.save_session(&session).map_err(BindError::Write)?;
        tables
            .save_launch(&launch)
            .map_err(|e| BindError::Write(WriteError::Storage(e)))?;
        tx.commit()
            .map_err(|e| BindError::Write(WriteError::storage(e)))?;
        Ok(session)
    }

    /// Record that a launch's terminal finished, ending the session it still owns.
    pub fn end_launch(
        &mut self,
        id: TypedUuid<Launch>,
        reason: &EndReason,
        now: DateTime<Utc>,
    ) -> Result<Ended, EndError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| EndError::Write(WriteError::storage(e)))?;
        let tables = Tables(&tx);
        let mut launch = tables
            .launch(id)
            .map_err(EndError::Read)?
            .ok_or_else(|| EndError::Unknown(id))?;
        launch.end(reason.clone(), now)?;
        tables
            .save_launch(&launch)
            .map_err(|e| EndError::Write(WriteError::Storage(e)))?;
        let mut session = match launch.session() {
            Some(handle) => tables.session(handle).map_err(EndError::Read)?,
            None => None,
        };
        if let Some(current) = session.as_mut()
            && current.end_with(&launch)
        {
            tables.save_session(current).map_err(EndError::Write)?;
        }
        tx.commit()
            .map_err(|e| EndError::Write(WriteError::storage(e)))?;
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
            .map_err(|e| LinkError::Write(WriteError::storage(e)))?;
        let tables = Tables(&tx);
        let mut session = tables
            .session(handle)
            .map_err(LinkError::Read)?
            .ok_or(LinkError::NotRegistered(handle))?;
        session.link(item, role, now);
        tables.save_session(&session).map_err(LinkError::Write)?;
        tx.commit()
            .map_err(|e| LinkError::Write(WriteError::storage(e)))?;
        Ok(session)
    }

    /// Record a native conversation found outside TJ so it can be linked before its first launch.
    /// A session already recorded keeps its record.
    pub fn register_discovered(
        &mut self,
        handle: Handle,
        cwd: &Path,
        now: DateTime<Utc>,
    ) -> Result<(), WriteError> {
        Tables(&self.0)
            .insert_session(&Session::discover(handle, cwd.to_path_buf(), now))
            .map(|_| ())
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
            .map_err(|e| ClaimError::Write(StorageError::from(e)))?;
        let tables = Tables(&tx);
        let session = tables
            .session(owner.session)
            .map_err(ClaimError::Read)?
            .ok_or(ClaimError::NotRegistered(owner.session))?;
        let launch = match owner.launch {
            Some(id) => Some(
                tables
                    .launch(id)
                    .map_err(ClaimError::Read)?
                    .ok_or(ClaimError::Binding)?,
            ),
            None => None,
        };
        if !session.may_claim(launch.as_ref()) {
            return Err(ClaimError::Binding);
        }
        if let Some(existing) = tables.claim_at(path).map_err(ClaimError::Read)? {
            if existing.owner() == owner {
                return Ok(existing);
            }
            return Err(ClaimError::Claimed(Box::new(existing)));
        }
        let claim = Claim::new(path.clone(), owner.clone(), now);
        tables.insert_claim(&claim).map_err(ClaimError::Write)?;
        tx.commit()
            .map_err(|e| ClaimError::Write(StorageError::from(e)))?;
        Ok(claim)
    }

    /// Release the owner's claim. Releasing an absent claim succeeds; another owner's is refused.
    pub fn release(&mut self, owner: &ClaimOwner, path: &ClaimPath) -> Result<(), ReleaseError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ReleaseError::Write(StorageError::from(e)))?;
        let tables = Tables(&tx);
        if let Some(existing) = tables.claim_at(path).map_err(ReleaseError::Read)? {
            if existing.owner() != owner {
                return Err(ReleaseError::Claimed(Box::new(existing)));
            }
            tables.delete_claim(path).map_err(ReleaseError::Write)?;
        }
        tx.commit()
            .map_err(|e| ReleaseError::Write(StorageError::from(e)))?;
        Ok(())
    }

    /// Worktrees owned by exactly this session and launch, by path.
    pub fn claims(&self, owner: &ClaimOwner) -> Result<Vec<Claim>, ReadError> {
        Tables(&self.0).claims(owner)
    }

    /// One recorded session.
    pub fn session(&self, handle: Handle) -> Result<Option<Session>, ReadError> {
        // A session and its links are read in separate statements, so they share one snapshot.
        let tx = self.0.unchecked_transaction().map_err(ReadError::storage)?;
        Tables(&tx).session(handle)
    }

    /// Every recorded session, oldest first.
    pub fn sessions(&self) -> Result<Vec<Session>, ReadError> {
        let tx = self.0.unchecked_transaction().map_err(ReadError::storage)?;
        Tables(&tx).sessions("", [])
    }

    /// Sessions linked to a tracker item, oldest first.
    pub fn linked(&self, item: &Reference) -> Result<Vec<Session>, ReadError> {
        let tx = self.0.unchecked_transaction().map_err(ReadError::storage)?;
        Tables(&tx).sessions(
            "WHERE s.id IN (SELECT l.session FROM session_links l JOIN tracker_references r
               ON r.id=l.reference WHERE r.provider=? AND r.scope=? AND r.native_id=?)",
            params![
                item.provider().as_str(),
                item.scope().as_str(),
                item.native_id().as_str()
            ],
        )
    }

    /// Every tracker item that has linked sessions.
    pub fn items(&self) -> Result<Vec<LinkedItem>, ReadError> {
        Tables(&self.0).items()
    }

    /// One recorded launch.
    pub fn launch(&self, id: TypedUuid<Launch>) -> Result<Option<Launch>, ReadError> {
        Tables(&self.0).launch(id)
    }
}
