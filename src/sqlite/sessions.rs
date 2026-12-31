//! Stores and retrieves sessions and coordinates changes to their launches, ownership and state
//! in SQLite.

/// Rows of the session tables and their conversion to the session model.
pub(super) mod rows;

use std::path::Path;

use chrono::{DateTime, Utc};
use diesel::{
    CombineDsl, ExpressionMethods, JoinOnDsl, NullableExpressionMethods, OptionalExtension,
    QueryDsl, RunQueryDsl, SelectableHelper,
    dsl::auto_type,
    expression_methods::SqliteExpressionMethods,
    result::Error as DieselError,
    sqlite::{Sqlite, SqliteConnection},
    upsert::excluded,
};
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store, StrExt as _,
    rows::ReferenceColumns,
    schema::{
        callers, item_requests, launches, session_links, session_resumes, sessions,
        tracker_references, worktree_claims,
    },
    upgrade::Stores,
};
use crate::domain::{
    item::assignment::Assignment,
    message::{Message, ports::SendError},
    session::{
        self, AdoptError, Claim, ClaimOwner, ClaimPath, EndReason, Handle, Launch, LaunchEnded,
        Link, Resume, Role, Session, TakeOverError, Wrapper, ports::Processes,
    },
    tracker::Reference,
};
use crate::folders::NotUnicodeError;
use rows::{HandleColumns, LaunchStateColumns, NewLaunch, NewSession};

/// A record could not be written.
#[derive(Debug, Error)]
pub enum WriteError {
    /// A path cannot be stored.
    #[error(transparent)]
    Path(NotUnicodeError),
    /// The database refused or failed the write.
    #[error(transparent)]
    Storage(StorageError),
}

/// That a tab, the `tj` process that runs its client, had a conversation open at `came_at`.
struct Stay {
    tab: i64,
    tab_started_at: String,
    came_at: DateTime<Utc>,
}

impl Stay {
    /// Whether it was in the tab of the `tj` process `tab`.
    fn is_in(&self, tab: Wrapper) -> bool {
        self.tab == i64::from(tab.pid()) && self.tab_started_at == tab.started_at().stamp()
    }
}

impl WriteError {
    fn storage(error: DieselError) -> Self {
        Self::Storage(StorageError::from(error))
    }
}

/// A conversation could not be registered in its current host.
#[derive(Debug, Error)]
pub enum RegisterError {
    /// The existing conversation could not be restored.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The conversation or its claims could not be saved.
    #[error(transparent)]
    Write(#[from] WriteError),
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

/// A session's link to an item could not be changed from what the caller read.
#[derive(Debug, Error)]
pub enum RelinkError {
    /// The item has another owner than the caller read.
    #[error("{0} changed owner meanwhile: run this again")]
    OwnerChanged(Reference),
    /// The link could not be changed.
    #[error(transparent)]
    Link(LinkError),
}

/// An item could not be given to a session.
#[derive(Debug, Error)]
pub enum AssignError {
    /// Another session owns it.
    #[error("{item} is owned by session {owner}")]
    Owned {
        /// The item.
        item: Reference,
        /// The session that owns it.
        owner: Handle,
    },
    /// The new owner has no record.
    #[error("session {0} is not registered")]
    NotRegistered(Handle),
    /// What the owner is told could not be stored.
    #[error("cannot store what the owner is told")]
    Tell(#[source] SendError),
    /// The recorded sessions could not be read.
    #[error("cannot read the recorded sessions")]
    Read(#[source] ReadError),
    /// The ownership could not be recorded.
    #[error("cannot record the item's owner")]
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

impl LinkedItem {
    /// The session that owns the item. Giving it to one takes it from another, so there is at
    /// most one.
    pub fn owner(&self) -> Option<Handle> {
        self.sessions
            .iter()
            .find(|(_, role)| *role == Role::owner())
            .map(|(session, _)| *session)
    }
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
            self.map(|h| h.client().as_str()),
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
                    .filter(sessions::host.eq(handle.client().as_str()))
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
        found
            .into_iter()
            .map(|row| {
                let links: Vec<rows::Link> = session_links::table
                    .inner_join(tracker_references::table)
                    .filter(session_links::session.eq(row.id()))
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
        found.pop().map(Launch::try_from).transpose()
    }

    /// The conversation that `conversation` was made as a copy of, if it was.
    fn original(&mut self, conversation: Handle) -> Result<Option<Handle>, ReadError> {
        let original: Option<String> = launches::table
            .inner_join(sessions::table)
            .filter(sessions::host.eq(conversation.client().as_str()))
            .filter(sessions::native_id.eq(conversation.native_id().to_string()))
            .filter(launches::copy_of.is_not_null())
            .select(launches::copy_of.assume_not_null())
            .first(self.0)
            .optional()?;
        original
            .map(|original| Handle::parse(&original))
            .transpose()
            .map_err(|e| ReadError::invalid("copy_of", e))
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
            ))
            .execute(self.0)?;
        Ok(())
    }

    /// Move only the claims belonging to the previous binding, including unmanaged sessions.
    fn transfer_claims(
        &mut self,
        session: Handle,
        source: Option<TypedUuid<Launch>>,
        destination: Option<TypedUuid<Launch>>,
    ) -> Result<(), StorageError> {
        let (host, native_id) = Some(session).columns();
        diesel::update(worktree_claims::table)
            .filter(
                worktree_claims::session
                    .nullable()
                    .eq(session_row(host, native_id)),
            )
            .filter(worktree_claims::launch_id.is(source.map(|id| id.to_string())))
            .set(worktree_claims::launch_id.eq(destination.map(|id| id.to_string())))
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

    fn claim_at(&mut self, path: &ClaimPath) -> Result<Option<Claim>, ReadError> {
        let mut found: Vec<rows::Claim> = worktree_claims::table
            .inner_join(sessions::table)
            .filter(worktree_claims::path.eq(path.as_str()))
            .select(rows::Claim::as_select())
            .load(self.0)?;
        found.pop().map(Claim::try_from).transpose()
    }

    fn claims(&mut self, owner: &ClaimOwner) -> Result<Vec<Claim>, ReadError> {
        let found: Vec<rows::Claim> = worktree_claims::table
            .inner_join(sessions::table)
            .filter(sessions::host.eq(owner.session.client().as_str()))
            .filter(sessions::native_id.eq(owner.session.native_id().to_string()))
            .filter(worktree_claims::launch_id.is(owner.launch.map(|id| id.to_string())))
            .order_by(worktree_claims::path)
            .select(rows::Claim::as_select())
            .load(self.0)?;
        found.into_iter().map(Claim::try_from).collect()
    }

    /// Record a claim unless its path is already claimed. Returns whether it was added.
    pub(super) fn insert_claim(&mut self, claim: &Claim) -> Result<bool, StorageError> {
        let owner = claim.owner();
        let (host, native_id) = Some(owner.session).columns();
        let added = diesel::insert_into(worktree_claims::table)
            .values((
                worktree_claims::path.eq(claim.path().as_str()),
                worktree_claims::session.eq(session_row(host, native_id).assume_not_null()),
                worktree_claims::launch_id.eq(owner.launch.map(|id| id.to_string())),
                worktree_claims::claimed_at.eq(claim.claimed_at().stamp()),
            ))
            .on_conflict(worktree_claims::path)
            .do_nothing()
            .execute(self.0)?;
        Ok(added == 1)
    }

    fn delete_claim(&mut self, path: &ClaimPath) -> Result<(), StorageError> {
        diesel::delete(worktree_claims::table)
            .filter(worktree_claims::path.eq(path.as_str()))
            .execute(self.0)?;
        Ok(())
    }

    /// Leave `item` with no owner. A session that owned it stays linked as a former one.
    pub(super) fn disown(&mut self, item: &Reference) -> Result<(), StorageError> {
        let reference = self.0.reference_id(item)?;
        diesel::update(session_links::table)
            .filter(session_links::reference.eq(reference))
            .filter(session_links::role.eq(Role::OWNER))
            .set(session_links::role.eq(Role::former_owner().as_str()))
            .execute(self.0)?;
        Ok(())
    }

    /// Leave `item`, whose work is done, with no owner, and withdraw what TJ was still to tell the
    /// session that owned it.
    pub(super) fn finish_item(&mut self, item: &Reference) -> Result<(), StorageError> {
        // An owner that can't be read doesn't keep the item from finishing.
        if let Ok(Some(owner)) = self.owner(item) {
            self.withdraw_assignment(item, owner)?;
        }
        self.disown(item)
    }

    /// Link the session `handle` to each of `items` as its owner, and return those that another
    /// session owns, which stay its own.
    pub(super) fn own(
        &mut self,
        handle: Handle,
        items: &[Reference],
        now: DateTime<Utc>,
    ) -> Result<Vec<Reference>, LinkError> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let mut session = self
            .session(handle)
            .map_err(LinkError::Read)?
            .ok_or(LinkError::NotRegistered(handle))?;
        let mut kept = Vec::new();
        for item in items {
            let owner = self.owner(item).map_err(LinkError::Read)?;
            if owner.is_none_or(|owner| owner == handle) {
                session.link(item.clone(), Role::owner(), now);
            } else {
                kept.push(item.clone());
            }
        }
        self.save_session(&session).map_err(LinkError::Write)?;
        Ok(kept)
    }

    /// Link the recorded session `handle` to `item`, or change its role on it.
    fn link(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        now: DateTime<Utc>,
    ) -> Result<Session, LinkError> {
        let former = self.owner(&item).map_err(LinkError::Read)?;
        if let Some(former) = former
            && (former == handle) != (role == Role::owner())
        {
            self.withdraw_assignment(&item, former)
                .map_err(|e| LinkError::Write(WriteError::Storage(e)))?;
        }
        if role == Role::owner() {
            self.disown(&item)
                .map_err(|e| LinkError::Write(WriteError::Storage(e)))?;
        }
        let mut session = self
            .session(handle)
            .map_err(LinkError::Read)?
            .ok_or(LinkError::NotRegistered(handle))?;
        session.link(item, role, now);
        self.save_session(&session).map_err(LinkError::Write)?;
        Ok(session)
    }

    /// The session that owns `item`.
    fn owner(&mut self, item: &Reference) -> Result<Option<Handle>, ReadError> {
        Ok(self
            .items()?
            .into_iter()
            .find(|linked| linked.item == *item)
            .and_then(|linked| linked.owner()))
    }

    /// Withdraw what TJ was still to tell `former` of `item`, which it no longer owns.
    fn withdraw_assignment(
        &mut self,
        item: &Reference,
        former: Handle,
    ) -> Result<(), StorageError> {
        let request: Option<String> = item_requests::table
            .inner_join(
                tracker_references::table.on(tracker_references::id.eq(item_requests::reference)),
            )
            .filter(tracker_references::provider.eq(item.provider().as_str()))
            .filter(tracker_references::scope.eq(item.scope().as_str()))
            .filter(tracker_references::native_id.eq(item.native_id().as_str()))
            .select(item_requests::id.assume_not_null())
            .first(self.0)
            .optional()?;
        // TJ tells only of the items it filed itself, under the request's ID.
        if let Some(request) = request.and_then(|id| id.parse().ok()) {
            self.withdraw(Assignment::message_id(request, former))?;
        }
        Ok(())
    }

    /// Whether `message` tells its session of an item that TJ filed for it and that it no longer
    /// owns.
    pub(super) fn tells_of_a_lost_item(&mut self, message: &Message) -> Result<bool, DieselError> {
        let filed: Vec<(String, ReferenceColumns)> = item_requests::table
            .inner_join(
                tracker_references::table.on(tracker_references::id.eq(item_requests::reference)),
            )
            .select((
                item_requests::id.assume_not_null(),
                ReferenceColumns::as_select(),
            ))
            .load(self.0)?;
        // The message's ID is made from the request's, which is the only way back to the item.
        let item = filed.into_iter().find_map(|(request, item)| {
            let request = request.parse().ok()?;
            (Assignment::message_id(request, message.recipient()) == message.id())
                .then(|| Option::<Reference>::try_from(item).ok().flatten())
                .flatten()
        });
        // An owner that can't be read doesn't take the message from its session.
        Ok(item.is_some_and(|item| {
            self.owner(&item)
                .is_ok_and(|owner| owner != Some(message.recipient()))
        }))
    }

    /// The latest launch not recorded as ended whose client the `tj` with the process ID `tj`
    /// runs.
    pub(super) fn running_launch(&mut self, tj: u32) -> Result<Option<Launch>, ReadError> {
        launches::table
            .left_join(tracker_references::table)
            .left_join(sessions::table)
            .filter(launches::wrapper_pid.eq(i64::from(tj)))
            .filter(launches::ended_at.is_null())
            .order_by(launches::id.desc())
            .select(rows::Launch::as_select())
            .first(self.0)
            .optional()?
            .map(Launch::try_from)
            .transpose()
    }

    /// As [`Store::had`].
    pub(super) fn had(&mut self, tab: Wrapper) -> Result<Vec<Handle>, ReadError> {
        let (pid, started) = (i64::from(tab.pid()), tab.started_at().stamp());
        let called = callers::table
            .filter(callers::tab.eq(pid))
            .filter(callers::tab_started_at.eq(&started))
            .select((callers::host, callers::native_id));
        let opened = launches::table
            .inner_join(sessions::table.on(launches::session.eq(sessions::id.nullable())))
            .filter(launches::wrapper_pid.eq(pid))
            .filter(launches::wrapper_started_at.eq(&started))
            .select((sessions::host, sessions::native_id));
        let ever: Vec<(String, String)> = called.union(opened).load(self.0)?;
        let mut had = Vec::new();
        for (host, native_id) in &ever {
            let conversation = HandleColumns::parse(host, native_id)?;
            if let Some(last) = self.last_stay(conversation)?
                && last.is_in(tab)
            {
                had.push((last.came_at, conversation));
            }
        }
        had.sort_by_key(|(came_at, _)| *came_at);
        Ok(had.into_iter().map(|(_, had)| had).collect())
    }

    /// The last time a tab is known to have had `conversation` open.
    fn last_stay(&mut self, conversation: Handle) -> Result<Option<Stay>, ReadError> {
        let stays = self.stays(conversation)?;
        Ok(stays.into_iter().max_by_key(|stay| stay.came_at))
    }

    /// Each tab that is known to have had `conversation` open. A launch whose client never opened
    /// had nothing.
    fn stays(&mut self, conversation: Handle) -> Result<Vec<Stay>, ReadError> {
        let host = conversation.client().as_str();
        let native_id = conversation.native_id().to_string();
        let called = callers::table
            .filter(callers::host.eq(host))
            .filter(callers::native_id.eq(&native_id))
            .select((callers::tab, callers::tab_started_at, callers::came_at));
        let opened = launches::table
            .inner_join(sessions::table.on(launches::session.eq(sessions::id.nullable())))
            .filter(sessions::host.eq(host))
            .filter(sessions::native_id.eq(&native_id))
            .filter(launches::end_reason.is_not(EndReason::not_started().as_str().to_owned()))
            .select((
                launches::wrapper_pid,
                launches::wrapper_started_at,
                launches::created_at,
            ));
        let stays: Vec<(i64, String, String)> = called.union(opened).load(self.0)?;
        stays
            .into_iter()
            .map(|(tab, tab_started_at, came_at)| {
                Ok(Stay {
                    tab,
                    tab_started_at,
                    came_at: came_at.time("came_at")?,
                })
            })
            .collect()
    }

    /// The running launches whose conversation isn't known yet, oldest first.
    fn unnamed_launches(&mut self) -> Result<Vec<Launch>, ReadError> {
        launches::table
            .left_join(tracker_references::table)
            .left_join(sessions::table)
            .filter(launches::session.is_null())
            .filter(launches::ended_at.is_null())
            .order_by(launches::id)
            .select(rows::Launch::as_select())
            .load(self.0)?
            .into_iter()
            .map(Launch::try_from)
            .collect()
    }

    /// Every launch that hasn't recorded its end, oldest first.
    fn open_launches(&mut self) -> Result<Vec<Launch>, ReadError> {
        launches::table
            .left_join(tracker_references::table)
            .left_join(sessions::table)
            .filter(launches::ended_at.is_null())
            .order_by(launches::id)
            .select(rows::Launch::as_select())
            .load(self.0)?
            .into_iter()
            .map(Launch::try_from)
            .collect()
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

impl session::ports::Ownership for Store {
    type ReadError = ReadError;
    type WriteError = RelinkError;

    fn item_owner(&mut self, item: &Reference) -> Result<Option<Handle>, ReadError> {
        Store::item_owner(self, item)
    }

    fn session(&mut self, handle: Handle) -> Result<Option<Session>, ReadError> {
        Store::session(self, handle)
    }

    fn record_role(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        expected: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<(), RelinkError> {
        self.relink(handle, item, role, expected, now).map(|_| ())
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
                let write = |e| OpenError::Write(WriteError::Storage(e));
                tables
                    .transfer_claims(handle, resume.as_ref().map(|r| r.source), Some(launch.id()))
                    .map_err(write)?;
                if let Some(resume) = resume
                    && let Some(mut previous) =
                        tables.launch(resume.source).map_err(OpenError::Read)?
                {
                    previous.detach();
                    tables.save_launch(&previous).map_err(write)?;
                    tables.record_resume(&resume).map_err(write)?;
                }
                Ok(Opened {
                    launch,
                    session: Some(session),
                })
            },
        )
    }

    /// Record the native session a launch started once its id is known, as for a new Codex
    /// thread. A session another launch already owns is never moved by this.
    pub fn bind_launch(
        &mut self,
        id: TypedUuid<Launch>,
        handle: Handle,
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
                launch.bind(handle)?;
                let session = match tables.session(handle).map_err(BindError::Read)? {
                    Some(mut current) => {
                        current.adopt(&launch, processes)?;
                        tables
                            .transfer_claims(handle, None, Some(id))
                            .map_err(|e| BindError::Write(WriteError::Storage(e)))?;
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

    /// Record that a launch's terminal finished, ending the session it still owns.
    pub fn end_launch(
        &mut self,
        id: TypedUuid<Launch>,
        reason: &EndReason,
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
                Ok(Ended { launch, session })
            },
        )
    }

    /// Link a recorded session to a tracker item, or change its role on that item, only while
    /// `owner`, or no session, still owns the item.
    pub fn relink(
        &mut self,
        handle: Handle,
        item: Reference,
        role: Role,
        owner: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<Session, RelinkError> {
        self.connection.write(
            |e| RelinkError::Link(LinkError::Write(WriteError::storage(e))),
            |tx| {
                let mut tables = Tables(tx);
                let found = tables
                    .owner(&item)
                    .map_err(|e| RelinkError::Link(LinkError::Read(e)))?;
                if found != owner {
                    return Err(RelinkError::OwnerChanged(item));
                }
                tables
                    .link(handle, item, role, now)
                    .map_err(RelinkError::Link)
            },
        )
    }

    /// Give a filed item to the session `assignment` names and store what TJ tells that session and
    /// has it judge, all or none, and say whether a message was stored now. An item that session
    /// already owns is left as it is, so a repeat, whoever makes it, tells the owner nothing more.
    /// An item another session owns is refused.
    pub fn assign(
        &mut self,
        assignment: &Assignment,
        now: DateTime<Utc>,
    ) -> Result<bool, AssignError> {
        self.connection.write(
            |e| AssignError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
                match tables.owner(assignment.item()).map_err(AssignError::Read)? {
                    Some(owner) if owner == assignment.owner() => return Ok(false),
                    Some(owner) => {
                        return Err(AssignError::Owned {
                            item: assignment.item().clone(),
                            owner,
                        });
                    }
                    None => {}
                }
                let mut session = tables
                    .session(assignment.owner())
                    .map_err(AssignError::Read)?
                    .ok_or(AssignError::NotRegistered(assignment.owner()))?;
                session.link(assignment.item().clone(), Role::owner(), now);
                tables.save_session(&session).map_err(AssignError::Write)?;
                if let Some(judgement) = assignment.judgement() {
                    tables
                        .add_judgement(judgement)
                        .map_err(|e| AssignError::Write(WriteError::storage(e)))?;
                }
                match assignment.message() {
                    Some(message) => {
                        // It may have had the item before, and is told of having it again.
                        tables
                            .forget(message.id())
                            .map_err(|e| AssignError::Write(WriteError::storage(e)))?;
                        tables.tell_once(message).map_err(AssignError::Tell)
                    }
                    None => Ok(false),
                }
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

    /// Discover a conversation or fill in its missing host when it identifies itself.
    /// A conversation resumed in an app keeps its links and title. The previous launch
    /// stays ended and no longer owns the conversation.
    pub fn register_in_host(
        &mut self,
        handle: Handle,
        cwd: &Path,
        host: Option<&session::Host>,
        now: DateTime<Utc>,
    ) -> Result<(), RegisterError> {
        self.connection.write(
            |e| RegisterError::Write(WriteError::storage(e)),
            |tx| {
                let mut tables = Tables(tx);
                let inserted = tables.insert_session(
                    &Session::discover(handle, cwd.to_path_buf(), now).in_host(host.cloned()),
                )?;
                if !inserted
                    && let Some(host) = host
                    && let Some(mut current) = tables.session(handle)?
                {
                    if let Some(previous) = current.resume_in_host(cwd, host) {
                        tables
                            .transfer_claims(handle, Some(previous), None)
                            .map_err(WriteError::Storage)?;
                    }
                    tables.save_session(&current)?;
                }
                Ok(())
            },
        )
    }

    /// Claim an existing worktree for an active session and its exact launch binding.
    /// Repeating a claim by the same owner keeps the original claim time.
    pub fn claim(
        &mut self,
        owner: &ClaimOwner,
        path: &ClaimPath,
        now: DateTime<Utc>,
    ) -> Result<Claim, ClaimError> {
        self.connection.write(
            |e| ClaimError::Write(StorageError::from(e)),
            |tx| {
                let mut tables = Tables(tx);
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
                Ok(claim)
            },
        )
    }

    /// Release the owner's claim. Releasing an absent claim succeeds; another owner's is refused.
    pub fn release(&mut self, owner: &ClaimOwner, path: &ClaimPath) -> Result<(), ReleaseError> {
        self.connection.write(
            |e| ReleaseError::Write(StorageError::from(e)),
            |tx| {
                let mut tables = Tables(tx);
                if let Some(existing) = tables.claim_at(path).map_err(ReleaseError::Read)? {
                    if existing.owner() != owner {
                        return Err(ReleaseError::Claimed(Box::new(existing)));
                    }
                    tables.delete_claim(path).map_err(ReleaseError::Write)?;
                }
                Ok(())
            },
        )
    }

    /// Worktrees owned by exactly this session and launch, by path.
    pub fn claims(&mut self, owner: &ClaimOwner) -> Result<Vec<Claim>, ReadError> {
        Tables(&mut self.connection).claims(owner)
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

    /// The conversations that `conversation` descends from as a copy, the nearest first.
    pub fn originals(&mut self, conversation: Handle) -> Result<Vec<Handle>, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            let mut tables = Tables(tx);
            let mut originals = Vec::new();
            let mut last = conversation;
            // A copy is newer than its original, so this ends.
            while let Some(original) = tables.original(last)? {
                originals.push(original);
                last = original;
            }
            Ok(originals)
        })
    }

    /// The session that owns `item`.
    pub fn item_owner(&mut self, item: &Reference) -> Result<Option<Handle>, ReadError> {
        self.connection
            .read(ReadError::from, |tx| Tables(tx).owner(item))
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

    /// Note that the tab of the `tj` process `tab` has `conversation` open at `now`.
    pub fn note_caller(
        &mut self,
        tab: Wrapper,
        conversation: Handle,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        diesel::insert_into(callers::table)
            .values((
                callers::tab.eq(i64::from(tab.pid())),
                callers::tab_started_at.eq(tab.started_at().stamp()),
                callers::host.eq(conversation.client().as_str()),
                callers::native_id.eq(conversation.native_id().to_string()),
                callers::came_at.eq(now.stamp()),
            ))
            .on_conflict((
                callers::tab,
                callers::tab_started_at,
                callers::host,
                callers::native_id,
            ))
            .do_update()
            .set(callers::came_at.eq(excluded(callers::came_at)))
            .execute(&mut self.connection)?;
        Ok(())
    }

    /// Whether the tab of the `tj` process `tab` has ever had `conversation` open: a launch there
    /// opened with it, before a restart too, or it called TJ from there.
    pub fn has_had(&mut self, tab: Wrapper, conversation: Handle) -> Result<bool, ReadError> {
        let stays = Tables(&mut self.connection).stays(conversation)?;
        Ok(stays.iter().any(|stay| stay.is_in(tab)))
    }

    /// Whether that tab has had `conversation` open, and no other tab has since.
    pub fn had_last(&mut self, tab: Wrapper, conversation: Handle) -> Result<bool, ReadError> {
        let last = Tables(&mut self.connection).last_stay(conversation)?;
        Ok(last.is_some_and(|last| last.is_in(tab)))
    }

    /// Each conversation that tab has had open, and no other tab has since, the one it had last
    /// at the end.
    pub fn had(&mut self, tab: Wrapper) -> Result<Vec<Handle>, ReadError> {
        Tables(&mut self.connection).had(tab)
    }

    /// Every launch that hasn't recorded its end and was recorded before the store was last
    /// updated from an earlier build's, oldest first: none when it never was. An older build
    /// can't record a launch's end once its store is sealed.
    pub fn launches_before_update(&mut self) -> Result<Vec<Launch>, ReadError> {
        let Some(updated) = Stores::new(&self.state).updated_at()? else {
            return Ok(Vec::new());
        };
        let mut launches = Tables(&mut self.connection).open_launches()?;
        launches.retain(|launch| launch.created_at() < updated);
        Ok(launches)
    }

    /// Every launch that hasn't recorded its end, oldest first.
    pub fn open_launches(&mut self) -> Result<Vec<Launch>, ReadError> {
        Tables(&mut self.connection).open_launches()
    }

    /// Every tracker item that has linked sessions.
    pub fn items(&mut self) -> Result<Vec<LinkedItem>, ReadError> {
        Tables(&mut self.connection).items()
    }

    /// The launches not recorded as ended whose conversation isn't known yet, such as a new Codex
    /// session's until its screen exits, oldest first.
    pub fn unnamed_launches(&mut self) -> Result<Vec<Launch>, ReadError> {
        Tables(&mut self.connection).unnamed_launches()
    }

    /// One recorded launch.
    pub fn launch(&mut self, id: TypedUuid<Launch>) -> Result<Option<Launch>, ReadError> {
        Tables(&mut self.connection).launch(id)
    }
}

impl Store {
    /// Which standards are already in the history a resumed or forked conversation inherits.
    pub(crate) fn standards_seen(&mut self, handle: Handle) -> Result<Option<Vec<u8>>, ReadError> {
        use super::schema::session_standards as seen;
        Ok(seen::table
            .find((handle.client().as_str(), handle.native_id().to_string()))
            .select(seen::digest)
            .first(&mut self.connection)
            .optional()?)
    }

    /// Keep only the confirmed fingerprint. An unanswered replacement makes history uncertain.
    pub(crate) fn record_standards(
        &mut self,
        handle: Handle,
        digest: Option<&[u8]>,
    ) -> Result<(), StorageError> {
        use super::schema::session_standards as seen;
        self.connection.write(StorageError::from, |tx| {
            let Some(digest) = digest else {
                diesel::delete(
                    seen::table.find((handle.client().as_str(), handle.native_id().to_string())),
                )
                .execute(tx)?;
                return Ok(());
            };
            diesel::insert_into(seen::table)
                .values((
                    seen::host.eq(handle.client().as_str()),
                    seen::native_id.eq(handle.native_id().to_string()),
                    seen::digest.eq(digest),
                ))
                .on_conflict((seen::host, seen::native_id))
                .do_update()
                .set(seen::digest.eq(digest))
                .execute(tx)?;
            Ok(())
        })
    }

    /// Move only the conversation this relay still owns, atomically with its launch.
    pub(crate) fn move_chat(
        &mut self,
        id: TypedUuid<Launch>,
        owner: session::Wrapper,
        cwd: &Path,
        worktree: Option<&Path>,
        resume: Option<uuid::Uuid>,
        host: Option<&session::Host>,
    ) -> Result<(), StorageError> {
        use crate::folders::PathExt as _;
        let cwd = cwd.text().map_err(|e| StorageError::Constraint(e.into()))?;
        let root = worktree
            .map(|p| p.text())
            .transpose()
            .map_err(|e| StorageError::Constraint(e.into()))?;
        self.connection.write(StorageError::from, |tx| {
            let moved = diesel::update(
                launches::table
                    .filter(launches::launch_id.eq(id.to_string()))
                    .filter(launches::wrapper_pid.eq(i64::from(owner.pid())))
                    .filter(launches::wrapper_started_at.eq(owner.started_at().stamp()))
                    .filter(launches::open.eq(true)),
            )
            .set((launches::cwd.eq(cwd), launches::worktree.eq(root)))
            .execute(tx)?;
            let bound = diesel::update(
                sessions::table
                    .filter(sessions::launch_id.eq(id.to_string()))
                    .filter(sessions::ended_at.is_null()),
            )
            .set((sessions::cwd.eq(cwd), sessions::worktree.eq(root)))
            .execute(tx)?;
            if moved != 1 || bound != 1 {
                return Err(StorageError::Constraint("chat is no longer open".into()));
            }
            if let Some(prepared) = resume {
                use super::schema::loaded;
                diesel::delete(loaded::table.filter(loaded::launch.eq(id.to_string())))
                    .execute(tx)?;
                diesel::update(
                    loaded::table
                        .filter(loaded::launch.eq(prepared.to_string()))
                        .filter(loaded::process.eq(i64::from(owner.pid())))
                        .filter(loaded::started.eq(owner.started_at().timestamp())),
                )
                .set(loaded::launch.eq(id.to_string()))
                .execute(tx)?;
            }
            if let Some(host) = host {
                diesel::update(launches::table.filter(launches::launch_id.eq(id.to_string())))
                    .set((
                        launches::terminal_kind.eq(host.kind()),
                        launches::terminal_id.eq(host.id()),
                    ))
                    .execute(tx)?;
                diesel::update(sessions::table.filter(sessions::launch_id.eq(id.to_string())))
                    .set((
                        sessions::terminal_kind.eq(host.kind()),
                        sessions::terminal_id.eq(host.id()),
                    ))
                    .execute(tx)?;
            }
            Ok(())
        })
    }
}
