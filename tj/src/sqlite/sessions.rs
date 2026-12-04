/// Rows of the session tables and their conversion to the session model.
pub(super) mod rows;

use std::path::Path;

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SelectableHelper,
    dsl::auto_type,
    result::Error as DieselError,
    sqlite::{Sqlite, SqliteConnection},
    upsert::excluded,
};
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    schema::{
        launches, session_branches, session_commits, session_links, session_resumes, sessions,
        tracker_references, worktrees,
    },
    stored::Stored,
};
use crate::domain::{
    session::{
        self, AdoptError, Handle, Launch, LaunchEnded, Link, Resume, Role, Session, TakeOverError,
        Wrapper,
        ending::Ending,
        ports::{Checkouts, Identity, Processes, RecordError, Records},
    },
    tracker::Reference,
};
use rows::{HandleColumns, LaunchStateColumns, NewLaunch, NewSession, boot_columns};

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
    fn storage(error: DieselError) -> Self {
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

/// A launch's client could not be marked started.
#[derive(Debug, Error)]
pub enum StartError {
    /// No launch has this id.
    #[error("launch {0} is not recorded")]
    Unknown(TypedUuid<Launch>),
    /// The launch already ended.
    #[error(transparent)]
    Ended(#[from] LaunchEnded),
    /// The recorded launch could not be read.
    #[error("cannot read the recorded launch")]
    Read(#[source] ReadError),
    /// The mark could not be recorded.
    #[error("cannot record that the client started")]
    Write(#[source] StorageError),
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

/// The id of the `sessions` row a handle names, as a scalar subquery: NULL when no row has it,
/// as for a launch without a session.
#[auto_type(no_type_alias)]
fn session_row(host: Option<&'static str>, native_id: Option<String>) -> _ {
    sessions::table
        .filter(sessions::host.nullable().eq(host))
        .filter(sessions::native_id.nullable().eq(native_id))
        .select(sessions::id)
        .single_value()
}

/// Statements that name a session by its handle.
#[ext(HandleExt)]
impl Option<Handle> {
    /// The handle's host and native id as `sessions` stores them.
    fn columns(&self) -> (Option<&'static str>, Option<String>) {
        (
            self.map(|h| h.host().as_str()),
            self.map(|h| h.native_id().to_string()),
        )
    }
}

/// The session tables, read and written through one connection or transaction.
pub(super) struct Tables<'c>(pub(super) &'c mut SqliteConnection);

impl Tables<'_> {
    /// One recorded session.
    pub(super) fn session(&mut self, handle: Handle) -> Result<Option<Session>, ReadError> {
        Ok(self
            .sessions(
                sessions::table
                    .filter(sessions::host.eq(handle.host().as_str()))
                    .filter(sessions::native_id.eq(handle.native_id().to_string()))
                    .into_boxed(),
            )?
            .pop())
    }

    /// Sessions a query selects, oldest first.
    fn sessions(
        &mut self,
        query: sessions::BoxedQuery<'static, Sqlite>,
    ) -> Result<Vec<Session>, ReadError> {
        let found: Vec<rows::Session> = query
            .order_by((sessions::started_at, sessions::id))
            .select(rows::Session::as_select())
            .load(self.0)?;
        for row in &found {
            row.check()?;
        }
        found
            .into_iter()
            .map(|row| {
                let links: Vec<rows::Link> = session_links::table
                    .inner_join(tracker_references::table)
                    .filter(session_links::session.eq(row.id()?))
                    .order_by((session_links::linked_at, tracker_references::id))
                    .select(rows::Link::as_select())
                    .load(self.0)?;
                Session::try_from((row, links))
            })
            .collect()
    }

    /// One recorded launch.
    pub(super) fn launch(&mut self, id: TypedUuid<Launch>) -> Result<Option<Launch>, ReadError> {
        let mut found: Vec<rows::Launch> = launches::table
            .left_join(tracker_references::table)
            .left_join(sessions::table)
            .filter(launches::launch_id.eq(id.to_string()))
            .select(rows::Launch::as_select())
            .load(self.0)?;
        for row in &found {
            row.check()?;
        }
        found.pop().map(Launch::try_from).transpose()
    }

    /// The launches that bound a session, newest first.
    fn launches_of(&mut self, handle: Handle) -> Result<Vec<Launch>, ReadError> {
        let found: Vec<rows::Launch> = launches::table
            .left_join(tracker_references::table)
            .left_join(sessions::table)
            .filter(sessions::host.eq(handle.host().as_str()))
            .filter(sessions::native_id.eq(handle.native_id().to_string()))
            .order_by((launches::created_at.desc(), launches::id.desc()))
            .select(rows::Launch::as_select())
            .load(self.0)?;
        for row in &found {
            row.check()?;
        }
        found.into_iter().map(Launch::try_from).collect()
    }

    /// The branches TJ saw a session check out in the checkout at `folder`, newest first.
    fn branches_seen(&mut self, handle: Handle, folder: &Path) -> Result<Vec<String>, ReadError> {
        let (host, native_id) = Some(handle).columns();
        let Ok(folder) = folder.text() else {
            return Ok(Vec::new());
        };
        Ok(session_branches::table
            .inner_join(worktrees::table)
            .filter(
                session_branches::session
                    .nullable()
                    .eq(session_row(host, native_id)),
            )
            .filter(worktrees::path.eq(folder))
            .order_by(session_branches::first_seen_at.desc())
            .select(session_branches::branch)
            .load(self.0)?)
    }

    /// The worktrees recorded at `folder`: all of them, and those `handle` started in, checked
    /// branches out in or committed in.
    fn checkouts_at(&mut self, handle: Handle, folder: &Path) -> Result<Checkouts, ReadError> {
        let Ok(folder) = folder.text() else {
            return Ok(Checkouts::default());
        };
        let rows: Vec<(Option<i64>, String, String, Option<i64>)> = worktrees::table
            .filter(worktrees::path.eq(folder))
            .select((
                worktrees::id,
                worktrees::git_dir,
                worktrees::git_dir_created_at,
                worktrees::starter,
            ))
            .load(self.0)?;
        if rows.is_empty() {
            return Ok(Checkouts::default());
        }
        let (host, native_id) = Some(handle).columns();
        let session: Option<Option<i64>> = sessions::table
            .filter(sessions::host.nullable().eq(host))
            .filter(sessions::native_id.nullable().eq(native_id))
            .select(sessions::id)
            .first(self.0)
            .optional()?;
        let session = session.flatten();
        let mut used: Vec<i64> = Vec::new();
        if let Some(session) = session {
            used.extend(
                session_branches::table
                    .filter(session_branches::session.eq(session))
                    .select(session_branches::checkout)
                    .load::<i64>(self.0)?,
            );
            used.extend(
                session_commits::table
                    .filter(session_commits::session.eq(session))
                    .select(session_commits::checkout)
                    .load::<i64>(self.0)?,
            );
        }
        let mut found = Checkouts::default();
        for (id, git_dir, created_at, starter) in rows {
            let created_at = DateTime::parse_from_rfc3339(&created_at)
                .map(|time| time.with_timezone(&Utc))
                .map_err(|e| ReadError::invalid("git_dir_created_at", e))?;
            let identity = Identity {
                git_dir: git_dir.into(),
                created_at: Some(created_at),
            };
            if session.is_some() && (starter == session || id.is_some_and(|id| used.contains(&id)))
            {
                found.linked.push(identity.clone());
            }
            found.at_the_path.push(identity);
        }
        Ok(found)
    }

    /// Record a session and its links, replacing its stored values.
    pub(super) fn save_session(&mut self, session: &Session) -> Result<(), WriteError> {
        self.write_session(session, true).map(|_| ())
    }

    /// Record a session and its links unless it is already recorded. Returns whether it was
    /// added.
    pub(super) fn insert_session(&mut self, session: &Session) -> Result<bool, WriteError> {
        self.write_session(session, false)
    }

    fn write_session(&mut self, session: &Session, replace: bool) -> Result<bool, WriteError> {
        let record = NewSession::try_from(session).map_err(WriteError::Path)?;
        let insert = diesel::insert_into(sessions::table)
            .values(&record)
            .on_conflict((sessions::host, sessions::native_id));
        let row: Option<i64> = if replace {
            insert
                .do_update()
                .set((
                    sessions::cwd.eq(excluded(sessions::cwd)),
                    sessions::worktree.eq(excluded(sessions::worktree)),
                    sessions::terminal_kind.eq(excluded(sessions::terminal_kind)),
                    sessions::terminal_id.eq(excluded(sessions::terminal_id)),
                    sessions::wrapper_pid.eq(excluded(sessions::wrapper_pid)),
                    sessions::wrapper_started_at.eq(excluded(sessions::wrapper_started_at)),
                    sessions::wrapper_boot_id.eq(excluded(sessions::wrapper_boot_id)),
                    sessions::wrapper_start_ticks.eq(excluded(sessions::wrapper_start_ticks)),
                    sessions::title.eq(excluded(sessions::title)),
                    sessions::parent.eq(excluded(sessions::parent)),
                    sessions::launch_id.eq(excluded(sessions::launch_id)),
                    sessions::closing_requested_at.eq(excluded(sessions::closing_requested_at)),
                    sessions::ended_at.eq(excluded(sessions::ended_at)),
                    sessions::end_reason.eq(excluded(sessions::end_reason)),
                ))
                .returning(sessions::id.assume_not_null())
                .get_result(self.0)
        } else {
            insert
                .do_nothing()
                .returning(sessions::id.assume_not_null())
                .get_result(self.0)
        }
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
            diesel::insert_into(session_links::table)
                .values((
                    session_links::session.eq(row),
                    session_links::reference.eq(reference),
                    session_links::role.eq(link.role().as_str()),
                    session_links::linked_at.eq(link.linked_at().stamp()),
                ))
                .on_conflict((session_links::session, session_links::reference))
                .do_update()
                .set(session_links::role.eq(excluded(session_links::role)))
                .execute(self.0)
                .map_err(WriteError::storage)?;
        }
        Ok(true)
    }

    /// Record a launch unless its id is already recorded. Its session must be recorded first.
    /// Returns whether it was added.
    pub(super) fn insert_launch(&mut self, launch: &Launch) -> Result<bool, WriteError> {
        let reference = launch
            .placement()
            .item
            .as_ref()
            .map(|item| self.0.reference_id(item))
            .transpose()
            .map_err(WriteError::Storage)?;
        let record = NewLaunch::new(launch, reference).map_err(WriteError::Path)?;
        let (host, native_id) = launch.session().columns();
        let added = diesel::insert_into(launches::table)
            .values((&record, launches::session.eq(session_row(host, native_id))))
            .on_conflict(launches::launch_id)
            .do_nothing()
            .execute(self.0)
            .map_err(WriteError::storage)?;
        Ok(added == 1)
    }

    /// Record a launch's session and lifecycle.
    pub(super) fn save_launch(&mut self, launch: &Launch) -> Result<(), StorageError> {
        let state = LaunchStateColumns::from(launch.state());
        let (host, native_id) = launch.session().columns();
        diesel::update(launches::table)
            .filter(launches::launch_id.eq(launch.id().to_string()))
            .set((
                launches::session.eq(session_row(host, native_id)),
                launches::closing_requested_at
                    .eq(state.lifecycle.closing_requested_at.map(|t| t.stamp())),
                launches::ended_at.eq(state.lifecycle.ended_at.map(|t| t.stamp())),
                launches::end_reason.eq(state.lifecycle.end_reason),
                launches::open.eq(state.open),
                launches::branch.eq(launch.branch()),
                launches::client_started_at.eq(launch.client_started_at().map(|t| t.stamp())),
            ))
            .execute(self.0)?;
        Ok(())
    }

    /// Record a takeover receipt unless it is already recorded. Both launches and the session
    /// must be recorded. Returns whether it was added.
    pub(super) fn record_resume(&mut self, resume: &Resume) -> Result<bool, StorageError> {
        let (host, native_id) = Some(resume.session).columns();
        let added = diesel::insert_into(session_resumes::table)
            .values((
                session_resumes::session.eq(session_row(host, native_id).assume_not_null()),
                session_resumes::source.eq(resume.source.to_string()),
                session_resumes::destination.eq(resume.destination.to_string()),
            ))
            .on_conflict_do_nothing()
            .execute(self.0)?;
        Ok(added == 1)
    }

    /// Record the boot of each cutover launch's wrapper that still runs, matched by its PID and
    /// recorded start time, and of its session's wrapper when that is the same process, so a
    /// later change to the system clock can't make it look stopped. A wrapper that has stopped, or
    /// whose row or process can't be read, keeps no boot, and its start time identifies it.
    pub(super) fn identify_cutover(
        &mut self,
        processes: &impl Processes,
    ) -> Result<(), StorageError> {
        let unended: Vec<(Stored<String>, Stored<i64>, Stored<String>)> = launches::table
            .filter(launches::cutover.eq(true))
            .filter(launches::ended_at.is_null())
            .filter(launches::wrapper_boot_id.is_null())
            .select((
                launches::launch_id,
                launches::wrapper_pid,
                launches::wrapper_started_at,
            ))
            .load(self.0)?;
        for (launch, pid, started_at) in unended {
            let (Ok(started), Ok(launch), Ok(pid), Ok(started_at)) = (
                started_at.time("wrapper_started_at"),
                launch.read("launch_id"),
                pid.read("wrapper_pid"),
                started_at.read("wrapper_started_at"),
            ) else {
                continue;
            };
            let Ok(pid) = u32::try_from(pid) else {
                continue;
            };
            let Ok(Some(wrapper)) = Wrapper::new(pid, started, None).identified(processes) else {
                continue;
            };
            let (Some(boot_id), Some(ticks)) = boot_columns(Some(wrapper)) else {
                continue;
            };
            diesel::update(launches::table)
                .filter(launches::launch_id.eq(&launch))
                .set((
                    launches::wrapper_boot_id.eq(&boot_id),
                    launches::wrapper_start_ticks.eq(ticks),
                ))
                .execute(self.0)?;
            diesel::update(sessions::table)
                .filter(sessions::launch_id.eq(&launch))
                .filter(sessions::wrapper_pid.eq(i64::from(pid)))
                .filter(sessions::wrapper_started_at.eq(&started_at))
                .set((
                    sessions::wrapper_boot_id.eq(&boot_id),
                    sessions::wrapper_start_ticks.eq(ticks),
                ))
                .execute(self.0)?;
        }
        Ok(())
    }

    fn items(&mut self) -> Result<Vec<LinkedItem>, ReadError> {
        let links: Vec<(rows::Link, HandleColumns)> = session_links::table
            .inner_join(tracker_references::table)
            .inner_join(sessions::table)
            .order_by((
                tracker_references::provider,
                tracker_references::scope,
                tracker_references::native_id,
                session_links::linked_at,
                sessions::id,
            ))
            .select((rows::Link::as_select(), HandleColumns::as_select()))
            .load(self.0)?;
        for (link, session) in &links {
            link.check()?;
            session.check_present()?;
        }
        let mut items: Vec<LinkedItem> = Vec::new();
        for (link, session) in links {
            let link = Link::try_from(link)?;
            let session = session.require()?;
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
    /// Record a TJ launch and, for a known native session, bind it in one write transaction,
    /// with `branch`, the branch the launch's folder holds.
    ///
    /// A session whose previous TJ wrapper still runs is refused. Otherwise the session moves
    /// into this launch, the previous launch is detached, and a takeover receipt is recorded. Repeating the exact launch, wrapper and session returns the existing binding.
    pub fn open_launch(
        &mut self,
        mut launch: Launch,
        session: Option<Handle>,
        branch: Option<String>,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Opened, OpenError> {
        self.connection.write(
            |e| OpenError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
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
                    return Ok(Opened {
                        launch,
                        session: None,
                    });
                };
                launch.bind(handle, branch)?;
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
                    if let Some(mut previous) =
                        tables.launch(resume.source).map_err(OpenError::Read)?
                    {
                        previous.detach();
                        tables.save_launch(&previous).map_err(write)?;
                        tables.record_resume(&resume).map_err(write)?;
                    }
                }
                Ok(Opened {
                    launch,
                    session: Some(session),
                })
            },
        )
    }

    /// Record the native session a launch started once its id is known, as for a new Codex
    /// thread, with `branch`, the branch the launch's folder holds now. A session another launch
    /// already owns is never moved by this.
    pub fn bind_launch(
        &mut self,
        id: TypedUuid<Launch>,
        handle: Handle,
        branch: Option<String>,
        processes: &impl Processes,
    ) -> Result<Session, BindError> {
        self.connection.write(
            |e| BindError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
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
                launch.bind(handle, branch)?;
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
                Ok(session)
            },
        )
    }

    /// Record that a launch's client started, once its launcher's standards check and the client's
    /// own start have passed. A second mark keeps the first.
    pub fn start_client(
        &mut self,
        id: TypedUuid<Launch>,
        now: DateTime<Utc>,
    ) -> Result<Launch, StartError> {
        self.connection.write(
            |e| StartError::Write(StorageError::from(e)),
            |tx| {
                let mut tables = Tables(tx);
                let mut launch = tables
                    .launch(id)
                    .map_err(StartError::Read)?
                    .ok_or(StartError::Unknown(id))?;
                launch.mark_client_started(now)?;
                tables.save_launch(&launch).map_err(StartError::Write)?;
                Ok(launch)
            },
        )
    }

    /// Record how a launch's terminal finished, ending the session it still owns.
    pub fn end_launch(
        &mut self,
        id: TypedUuid<Launch>,
        ending: &Ending,
        now: DateTime<Utc>,
    ) -> Result<Ended, EndError> {
        self.connection.write(
            |e| EndError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
                let mut launch = tables
                    .launch(id)
                    .map_err(EndError::Read)?
                    .ok_or_else(|| EndError::Unknown(id))?;
                launch.end(ending.clone(), now)?;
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
                Ok(Ended { launch, session })
            },
        )
    }

    /// Link a recorded session to a tracker item, or change its role on that item.
    pub fn link(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        now: DateTime<Utc>,
    ) -> Result<Session, LinkError> {
        self.connection.write(
            |e| LinkError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
                let mut session = tables
                    .session(handle)
                    .map_err(LinkError::Read)?
                    .ok_or(LinkError::NotRegistered(handle))?;
                session.link(item, role, now);
                tables.save_session(&session).map_err(LinkError::Write)?;
                Ok(session)
            },
        )
    }

    /// Record a native conversation found outside TJ so it can be linked before its first launch.
    /// A session already recorded keeps its record.
    pub fn register_discovered(
        &mut self,
        handle: Handle,
        cwd: &Path,
        now: DateTime<Utc>,
    ) -> Result<(), WriteError> {
        Tables(&mut self.connection)
            .insert_session(&Session::discover(handle, cwd.to_path_buf(), now))
            .map(|_| ())
    }

    /// One recorded session.
    pub fn session(&mut self, handle: Handle) -> Result<Option<Session>, ReadError> {
        // A session and its links are read in separate statements, so they share one snapshot.
        self.connection
            .read(ReadError::from, |tx| Tables(tx).session(handle))
    }

    /// Every recorded session, oldest first.
    pub fn sessions(&mut self) -> Result<Vec<Session>, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            Tables(tx).sessions(sessions::table.into_boxed())
        })
    }

    /// Sessions linked to a tracker item, oldest first.
    pub fn linked(&mut self, item: &Reference) -> Result<Vec<Session>, ReadError> {
        let linking = session_links::table
            .inner_join(tracker_references::table)
            .filter(tracker_references::provider.eq(item.provider().as_str().to_owned()))
            .filter(tracker_references::scope.eq(item.scope().as_str().to_owned()))
            .filter(tracker_references::native_id.eq(item.native_id().as_str().to_owned()))
            .select(session_links::session.nullable());
        self.connection.read(ReadError::from, |tx| {
            Tables(tx).sessions(
                sessions::table
                    .filter(sessions::id.eq_any(linking))
                    .into_boxed(),
            )
        })
    }

    /// Every tracker item that has linked sessions.
    pub fn items(&mut self) -> Result<Vec<LinkedItem>, ReadError> {
        Tables(&mut self.connection).items()
    }

    /// One recorded launch.
    pub fn launch(&mut self, id: TypedUuid<Launch>) -> Result<Option<Launch>, ReadError> {
        Tables(&mut self.connection).launch(id)
    }

    /// The launches that bound a session, newest first.
    pub fn launches_of(&mut self, handle: Handle) -> Result<Vec<Launch>, ReadError> {
        self.connection
            .read(ReadError::from, |tx| Tables(tx).launches_of(handle))
    }

    /// The branches TJ saw a session check out in the checkout at `folder`, newest first.
    pub fn branches_seen(
        &mut self,
        handle: Handle,
        folder: &Path,
    ) -> Result<Vec<String>, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            Tables(tx).branches_seen(handle, folder)
        })
    }

    /// The worktrees recorded at `folder`: all of them, and those `handle` started in, checked
    /// branches out in or committed in.
    pub fn checkouts_at(&mut self, handle: Handle, folder: &Path) -> Result<Checkouts, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            Tables(tx).checkouts_at(handle, folder)
        })
    }
}

impl Records for Store {
    fn sessions(&mut self) -> Result<Vec<Session>, RecordError> {
        Store::sessions(self).map_err(|e| RecordError(Box::new(e)))
    }

    fn launches(&mut self, session: Handle) -> Result<Vec<Launch>, RecordError> {
        self.launches_of(session)
            .map_err(|e| RecordError(Box::new(e)))
    }

    fn branches(&mut self, session: Handle, folder: &Path) -> Result<Vec<String>, RecordError> {
        self.branches_seen(session, folder)
            .map_err(|e| RecordError(Box::new(e)))
    }

    fn checkouts(&mut self, session: Handle, folder: &Path) -> Result<Checkouts, RecordError> {
        self.checkouts_at(session, folder)
            .map_err(|e| RecordError(Box::new(e)))
    }
}
