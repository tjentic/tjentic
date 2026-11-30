use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use diesel::{
    Insertable, NullableExpressionMethods, Queryable, QueryableByName, Selectable,
    sql_types::{Nullable, Text},
    sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{PathEncodingError, PathExt};
use crate::{
    domain::{
        owner::Host,
        session::{
            self, ClaimOwner, ClaimPath, EndReason, Handle, LaunchState, Origin, Placement, Role,
            Saved, State, Terminal, Title, Wrapper,
        },
        tracker::Reference,
    },
    sqlite::{
        DateTimeExt, ReadError,
        rows::{MissingRow, ReferenceColumns},
        schema::{launches, session_links, sessions, worktree_claims},
        stored::Stored,
    },
};

/// A lifecycle is stored with both a close request and an end, or an end without its reason.
#[derive(Debug, Error)]
#[error("a stored lifecycle must be running, closing or ended with a reason")]
struct LifecycleError;

/// A wrapper's PID and start time are stored together or not at all.
#[derive(Debug, Error)]
#[error("a wrapper's PID and start time must be stored together")]
struct WrapperError;

/// A native session handle stored as host and UUID columns, which are NULL together when an
/// outer join finds no session. Selected from a joined `sessions`, or by the names
/// `session_host` and `session_native_id`.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct HandleColumns {
    #[diesel(
        select_expression = sessions::host.nullable(),
        column_name = session_host,
        sql_type = Nullable<Text>
    )]
    host: Stored<Option<String>>,
    #[diesel(
        select_expression = sessions::native_id.nullable(),
        column_name = session_native_id,
        sql_type = Nullable<Text>
    )]
    native_id: Stored<Option<String>>,
}

impl HandleColumns {
    /// Whether no session was found.
    pub(in crate::sqlite) fn is_absent(&self) -> bool {
        self.host.is_null()
    }

    /// Check that the columns hold text, or NULL together.
    pub(in crate::sqlite) fn check(&self) -> Result<(), ReadError> {
        self.host.checked("host")?;
        if !self.is_absent() {
            self.native_id.present("native_id")?;
        }
        Ok(())
    }

    /// Check that the columns hold a session's text.
    pub(in crate::sqlite) fn check_present(&self) -> Result<(), ReadError> {
        self.check()?;
        if self.is_absent() {
            return Err(ReadError::invalid("session", MissingRow));
        }
        Ok(())
    }

    /// The handle stored as `host` and `native_id`.
    fn parse(host: &str, native_id: &str) -> Result<Handle, ReadError> {
        Ok(Handle::new(
            Host::parse(host).map_err(|e| ReadError::invalid("host", e))?,
            Uuid::parse_str(native_id).map_err(|e| ReadError::invalid("native_id", e))?,
        ))
    }

    /// The session's handle, which must be present.
    pub(in crate::sqlite) fn require(self) -> Result<Handle, ReadError> {
        Option::<Handle>::try_from(self)?.ok_or_else(|| ReadError::invalid("session", MissingRow))
    }
}

impl TryFrom<HandleColumns> for Option<Handle> {
    type Error = ReadError;

    fn try_from(columns: HandleColumns) -> Result<Self, Self::Error> {
        let Some(host) = columns.host.read("host")? else {
            return Ok(None);
        };
        let native_id = columns.native_id.required("native_id")?;
        HandleColumns::parse(&host, &native_id).map(Some)
    }
}

/// A lifecycle stored as close-request and end columns.
pub(in crate::sqlite) struct StateColumns {
    pub(in crate::sqlite) closing_requested_at: Option<DateTime<Utc>>,
    pub(in crate::sqlite) ended_at: Option<DateTime<Utc>>,
    pub(in crate::sqlite) end_reason: Option<String>,
}

impl StateColumns {
    /// Read the stored close request, end and end reason.
    fn read(
        closing_requested_at: &Stored<Option<String>>,
        ended_at: &Stored<Option<String>>,
        end_reason: &Stored<Option<String>>,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            closing_requested_at: closing_requested_at.optional_time("closing_requested_at")?,
            ended_at: ended_at.optional_time("ended_at")?,
            end_reason: end_reason.checked("end_reason")?.clone(),
        })
    }

    fn running() -> Self {
        Self {
            closing_requested_at: None,
            ended_at: None,
            end_reason: None,
        }
    }
}

impl TryFrom<StateColumns> for State {
    type Error = ReadError;

    fn try_from(columns: StateColumns) -> Result<Self, Self::Error> {
        match (
            columns.closing_requested_at,
            columns.ended_at,
            columns.end_reason,
        ) {
            (None, None, None) => Ok(State::Active),
            (Some(requested_at), None, None) => Ok(State::Closing { requested_at }),
            (None, Some(at), Some(reason)) => Ok(State::Ended {
                at,
                reason: EndReason::parse(&reason)
                    .map_err(|e| ReadError::invalid("end_reason", e))?,
            }),
            _ => Err(ReadError::invalid("lifecycle", LifecycleError)),
        }
    }
}

impl From<&State> for StateColumns {
    fn from(state: &State) -> Self {
        match state {
            State::Active => Self::running(),
            State::Closing { requested_at } => Self {
                closing_requested_at: Some(*requested_at),
                ..Self::running()
            },
            State::Ended { at, reason } => Self {
                ended_at: Some(*at),
                end_reason: Some(reason.as_str().to_owned()),
                ..Self::running()
            },
        }
    }
}

/// A launch's lifecycle: the lifecycle columns and whether its tab holds the session.
pub(in crate::sqlite) struct LaunchStateColumns {
    pub(in crate::sqlite) lifecycle: StateColumns,
    pub(in crate::sqlite) open: bool,
}

impl TryFrom<LaunchStateColumns> for LaunchState {
    type Error = ReadError;

    fn try_from(columns: LaunchStateColumns) -> Result<Self, Self::Error> {
        Ok(match State::try_from(columns.lifecycle)? {
            State::Active if columns.open => LaunchState::Open,
            State::Active => LaunchState::Detached,
            State::Closing { requested_at } => LaunchState::Closing {
                requested_at,
                open: columns.open,
            },
            // An ended launch's tab cannot hold its session; Agent Store could leave the marker set.
            State::Ended { at, reason } => LaunchState::Ended { at, reason },
        })
    }
}

impl From<&LaunchState> for LaunchStateColumns {
    fn from(state: &LaunchState) -> Self {
        let lifecycle = match state {
            LaunchState::Open | LaunchState::Detached => StateColumns::running(),
            LaunchState::Closing { requested_at, .. } => StateColumns::from(&State::Closing {
                requested_at: *requested_at,
            }),
            LaunchState::Ended { at, reason } => StateColumns::from(&State::Ended {
                at: *at,
                reason: reason.clone(),
            }),
        };
        Self {
            lifecycle,
            open: state.is_open(),
        }
    }
}

/// Where a session or launch runs: its directory, worktree, terminal tab and title.
struct PlaceColumns {
    cwd: String,
    worktree: Option<String>,
    terminal_kind: Option<String>,
    terminal_id: Option<String>,
    title: Option<String>,
    parent: Option<String>,
}

impl PlaceColumns {
    /// Read the stored directory, worktree, terminal, title and parent.
    fn read(
        cwd: &Stored<String>,
        worktree: &Stored<Option<String>>,
        terminal_kind: &Stored<Option<String>>,
        terminal_id: &Stored<Option<String>>,
        title: &Stored<Option<String>>,
        parent: &Stored<Option<String>>,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            cwd: cwd.checked("cwd")?.clone(),
            worktree: worktree.checked("worktree")?.clone(),
            terminal_kind: terminal_kind.checked("terminal_kind")?.clone(),
            terminal_id: terminal_id.checked("terminal_id")?.clone(),
            title: title.checked("title")?.clone(),
            parent: parent.checked("parent")?.clone(),
        })
    }

    fn worktree(&self) -> Option<PathBuf> {
        self.worktree.as_deref().map(PathBuf::from)
    }

    fn terminal(&self) -> Result<Option<Terminal>, ReadError> {
        self.terminal_kind
            .as_deref()
            .map(|kind| Terminal::new(kind, self.terminal_id.as_deref()))
            .transpose()
            .map_err(|e| ReadError::invalid("terminal_kind", e))
    }

    fn title(&self) -> Result<Option<Title>, ReadError> {
        self.title
            .as_deref()
            .map(Title::parse)
            .transpose()
            .map_err(|e| ReadError::invalid("title", e))
    }

    fn parent(&self) -> Result<Option<Handle>, ReadError> {
        self.parent
            .as_deref()
            .map(Handle::parse)
            .transpose()
            .map_err(|e| ReadError::invalid("parent", e))
    }
}

/// A wrapper process stored as PID and start-time columns.
struct WrapperColumns {
    pid: Option<i64>,
    started_at: Option<DateTime<Utc>>,
}

impl WrapperColumns {
    /// Read the stored PID and start time.
    fn read(
        pid: &Stored<Option<i64>>,
        started_at: &Stored<Option<String>>,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            pid: *pid.checked("wrapper_pid")?,
            started_at: started_at.optional_time("wrapper_started_at")?,
        })
    }
}

impl TryFrom<WrapperColumns> for Option<Wrapper> {
    type Error = ReadError;

    fn try_from(columns: WrapperColumns) -> Result<Self, Self::Error> {
        match (columns.pid, columns.started_at) {
            (Some(pid), Some(started_at)) => Ok(Some(Wrapper::new(
                u32::try_from(pid).map_err(|e| ReadError::invalid("wrapper_pid", e))?,
                started_at,
            ))),
            (None, None) => Ok(None),
            _ => Err(ReadError::invalid("wrapper", WrapperError)),
        }
    }
}

/// A row of `sessions`. Selected by column names, it also reads Agent Store sessions.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Session {
    id: Stored<i64>,
    host: Stored<String>,
    native_id: Stored<String>,
    cwd: Stored<String>,
    worktree: Stored<Option<String>>,
    terminal_kind: Stored<Option<String>>,
    terminal_id: Stored<Option<String>>,
    title: Stored<Option<String>>,
    parent: Stored<Option<String>>,
    wrapper_pid: Stored<Option<i64>>,
    wrapper_started_at: Stored<Option<String>>,
    launch_id: Stored<Option<String>>,
    started_at: Stored<String>,
    closing_requested_at: Stored<Option<String>>,
    ended_at: Stored<Option<String>>,
    end_reason: Stored<Option<String>>,
}

impl Session {
    /// The row id.
    pub(in crate::sqlite) fn id(&self) -> Result<i64, ReadError> {
        self.id.checked("id").copied()
    }

    fn place(&self) -> Result<PlaceColumns, ReadError> {
        PlaceColumns::read(
            &self.cwd,
            &self.worktree,
            &self.terminal_kind,
            &self.terminal_id,
            &self.title,
            &self.parent,
        )
    }

    fn wrapper(&self) -> Result<WrapperColumns, ReadError> {
        WrapperColumns::read(&self.wrapper_pid, &self.wrapper_started_at)
    }

    fn state(&self) -> Result<StateColumns, ReadError> {
        StateColumns::read(&self.closing_requested_at, &self.ended_at, &self.end_reason)
    }

    /// Check every column, in order, for a value of its type.
    pub(in crate::sqlite) fn check(&self) -> Result<(), ReadError> {
        self.id()?;
        self.host.checked("host")?;
        self.native_id.checked("native_id")?;
        self.place()?;
        self.wrapper()?;
        self.launch_id.checked("launch_id")?;
        self.started_at.time("started_at")?;
        self.state()?;
        Ok(())
    }
}

/// A recorded session and its links.
impl TryFrom<(Session, Vec<Link>)> for session::Session {
    type Error = ReadError;

    fn try_from((row, links): (Session, Vec<Link>)) -> Result<Self, Self::Error> {
        row.check()?;
        for link in &links {
            link.check()?;
        }
        let place = row.place()?;
        let saved = Saved {
            handle: HandleColumns::parse(
                row.host.checked("host")?,
                row.native_id.checked("native_id")?,
            )?,
            worktree: place.worktree(),
            terminal: place.terminal()?,
            title: place.title()?,
            parent: place.parent()?,
            cwd: PathBuf::from(place.cwd),
            wrapper: Option::<Wrapper>::try_from(row.wrapper()?)?,
            launch: row
                .launch_id
                .checked("launch_id")?
                .as_deref()
                .map(TypedUuid::from_str)
                .transpose()
                .map_err(|e| ReadError::invalid("launch_id", e))?,
            started_at: row.started_at.time("started_at")?,
            state: State::try_from(row.state()?)?,
            links: links
                .into_iter()
                .map(session::Link::try_from)
                .collect::<Result<_, _>>()?,
        };
        session::Session::restore(saved).map_err(|e| ReadError::invalid("session_links", e))
    }
}

/// A row of `session_links` with its tracker reference. Selected by column names, it also reads
/// Agent Store links, with the reference as `item_*` columns.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = session_links, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Link {
    #[diesel(embed)]
    item: ReferenceColumns,
    role: Stored<String>,
    linked_at: Stored<String>,
}

impl Link {
    /// Check every column, in order, for a value of its type.
    pub(in crate::sqlite) fn check(&self) -> Result<(), ReadError> {
        self.item.check()?;
        self.role.checked("role")?;
        self.linked_at.time("linked_at")?;
        Ok(())
    }

    /// Whether the link names a tracker reference that has no row.
    pub(in crate::sqlite) fn misses_item(&self) -> bool {
        self.item.is_absent()
    }
}

impl TryFrom<Link> for session::Link {
    type Error = ReadError;

    fn try_from(row: Link) -> Result<Self, Self::Error> {
        row.check()?;
        let linked_at = row.linked_at.time("linked_at")?;
        let item = Option::<Reference>::try_from(row.item)?
            .ok_or_else(|| ReadError::invalid("tracker reference", MissingRow))?;
        Ok(session::Link::restore(
            item,
            Role::parse(&row.role.read("role")?).map_err(|e| ReadError::invalid("role", e))?,
            linked_at,
        ))
    }
}

/// A row of `launches` with its tracker reference and session. Selected by column names, it also
/// reads Agent Store launches, with the reference as `item_*` and the session as `session_*`
/// columns.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = launches, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Launch {
    /// The `launch_id` column, which identifies the launch.
    #[diesel(column_name = launch_id)]
    id: Stored<String>,
    host: Stored<String>,
    cwd: Stored<String>,
    worktree: Stored<Option<String>>,
    terminal_kind: Stored<Option<String>>,
    terminal_id: Stored<Option<String>>,
    title: Stored<Option<String>>,
    parent: Stored<Option<String>>,
    wrapper_pid: Stored<Option<i64>>,
    wrapper_started_at: Stored<Option<String>>,
    reference: Stored<Option<i64>>,
    #[diesel(embed)]
    item: ReferenceColumns,
    created_at: Stored<String>,
    origin: Stored<String>,
    session: Stored<Option<i64>>,
    #[diesel(embed)]
    handle: HandleColumns,
    closing_requested_at: Stored<Option<String>>,
    ended_at: Stored<Option<String>>,
    end_reason: Stored<Option<String>>,
    open: Stored<bool>,
}

impl Launch {
    fn place(&self) -> Result<PlaceColumns, ReadError> {
        PlaceColumns::read(
            &self.cwd,
            &self.worktree,
            &self.terminal_kind,
            &self.terminal_id,
            &self.title,
            &self.parent,
        )
    }

    fn wrapper(&self) -> Result<WrapperColumns, ReadError> {
        WrapperColumns::read(&self.wrapper_pid, &self.wrapper_started_at)
    }

    fn state(&self) -> Result<LaunchStateColumns, ReadError> {
        Ok(LaunchStateColumns {
            lifecycle: StateColumns::read(
                &self.closing_requested_at,
                &self.ended_at,
                &self.end_reason,
            )?,
            open: *self.open.checked("open")?,
        })
    }

    /// Check every column, in order, for a value of its type.
    pub(in crate::sqlite) fn check(&self) -> Result<(), ReadError> {
        self.id.checked("launch_id")?;
        self.host.checked("host")?;
        self.place()?;
        self.wrapper()?;
        self.reference.checked("reference")?;
        self.item.check()?;
        self.created_at.time("created_at")?;
        self.origin.checked("origin")?;
        self.session.checked("session")?;
        self.handle.check()?;
        self.state()?;
        Ok(())
    }

    /// Whether the launch names a tracker reference that has no row.
    pub(in crate::sqlite) fn misses_item(&self) -> bool {
        !self.reference.is_null() && self.item.is_absent()
    }

    /// Whether the launch names a session that has no row.
    pub(in crate::sqlite) fn misses_session(&self) -> bool {
        !self.session.is_null() && self.handle.is_absent()
    }
}

impl TryFrom<Launch> for session::Launch {
    type Error = ReadError;

    fn try_from(row: Launch) -> Result<Self, Self::Error> {
        row.check()?;
        let place = row.place()?;
        let wrapper = row.wrapper()?;
        let state = row.state()?;
        let created_at = row.created_at.time("created_at")?;
        let item = match (row.reference.read("reference")?, row.item.is_absent()) {
            (None, _) => None,
            (Some(_), false) => Option::<Reference>::try_from(row.item)?,
            (Some(_), true) => return Err(ReadError::invalid("reference", MissingRow)),
        };
        let session = match (row.session.read("session")?, row.handle.is_absent()) {
            (None, _) => None,
            (Some(_), false) => Option::<Handle>::try_from(row.handle)?,
            (Some(_), true) => return Err(ReadError::invalid("session", MissingRow)),
        };
        let placement = Placement {
            host: Host::parse(&row.host.read("host")?)
                .map_err(|e| ReadError::invalid("host", e))?,
            worktree: place.worktree(),
            terminal: place.terminal()?,
            title: place.title()?,
            parent: place.parent()?,
            cwd: PathBuf::from(place.cwd),
            item,
        };
        let wrapper = Option::<Wrapper>::try_from(wrapper)?
            .ok_or_else(|| ReadError::invalid("wrapper", WrapperError))?;
        session::Launch::restore(
            TypedUuid::from_str(&row.id.read("launch_id")?)
                .map_err(|e| ReadError::invalid("launch_id", e))?,
            placement,
            wrapper,
            created_at,
            Origin::parse(&row.origin.read("origin")?)
                .map_err(|e| ReadError::invalid("origin", e))?,
            session,
            LaunchState::try_from(state)?,
        )
        .map_err(|e| ReadError::invalid("session", e))
    }
}

/// A row of `worktree_claims` with its owning session. Selected by column names, it also reads
/// Agent Store claims, with the session as `session_*` columns.
#[derive(Queryable, QueryableByName, Selectable)]
#[diesel(table_name = worktree_claims, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Claim {
    path: Stored<String>,
    launch_id: Stored<Option<String>>,
    claimed_at: Stored<String>,
    #[diesel(embed)]
    session: HandleColumns,
}

impl Claim {
    /// Check every column, in order, for a value of its type.
    pub(in crate::sqlite) fn check(&self) -> Result<(), ReadError> {
        self.path.checked("path")?;
        self.session.check()?;
        self.launch_id.checked("launch_id")?;
        self.claimed_at.time("claimed_at")?;
        Ok(())
    }

    /// Whether the claim names a session that has no row.
    pub(in crate::sqlite) fn misses_session(&self) -> bool {
        self.session.is_absent()
    }
}

impl TryFrom<Claim> for session::Claim {
    type Error = ReadError;

    fn try_from(row: Claim) -> Result<Self, Self::Error> {
        row.check()?;
        let claimed_at = row.claimed_at.time("claimed_at")?;
        Ok(session::Claim::new(
            ClaimPath::new(Path::new(&row.path.read("path")?))
                .map_err(|e| ReadError::invalid("path", e))?,
            ClaimOwner {
                session: row.session.require()?,
                launch: row
                    .launch_id
                    .read("launch_id")?
                    .as_deref()
                    .map(TypedUuid::from_str)
                    .transpose()
                    .map_err(|e| ReadError::invalid("launch_id", e))?,
            },
            claimed_at,
        ))
    }
}

/// A session's `sessions` row as the listener writes it.
#[derive(Insertable)]
#[diesel(table_name = sessions)]
pub(in crate::sqlite) struct NewSession<'a> {
    host: &'static str,
    native_id: String,
    cwd: &'a str,
    worktree: Option<&'a str>,
    terminal_kind: Option<&'a str>,
    terminal_id: Option<&'a str>,
    wrapper_pid: Option<i64>,
    wrapper_started_at: Option<String>,
    title: Option<&'a str>,
    parent: Option<String>,
    launch_id: Option<String>,
    started_at: String,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
}

impl<'a> TryFrom<&'a session::Session> for NewSession<'a> {
    type Error = PathEncodingError;

    fn try_from(session: &'a session::Session) -> Result<Self, Self::Error> {
        let handle = session.id();
        let state = StateColumns::from(session.state());
        Ok(Self {
            host: handle.host().as_str(),
            native_id: handle.native_id().to_string(),
            cwd: session.cwd().text()?,
            worktree: session.worktree().map(Path::text).transpose()?,
            terminal_kind: session.terminal().map(Terminal::kind),
            terminal_id: session.terminal().and_then(Terminal::id),
            wrapper_pid: session.wrapper().map(|w| i64::from(w.pid())),
            wrapper_started_at: session.wrapper().map(|w| w.started_at().stamp()),
            title: session.title().map(Title::as_str),
            parent: session.parent().map(|p| p.to_string()),
            launch_id: session.launch().map(|id| id.to_string()),
            started_at: session.started_at().stamp(),
            closing_requested_at: state.closing_requested_at.map(|t| t.stamp()),
            ended_at: state.ended_at.map(|t| t.stamp()),
            end_reason: state.end_reason,
        })
    }
}

/// A launch's `launches` row as the listener writes it, apart from its session, which is
/// written as the id of the session's row.
#[derive(Insertable)]
#[diesel(table_name = launches)]
pub(in crate::sqlite) struct NewLaunch<'a> {
    launch_id: String,
    host: &'static str,
    title: Option<&'a str>,
    cwd: &'a str,
    worktree: Option<&'a str>,
    terminal_kind: Option<&'a str>,
    terminal_id: Option<&'a str>,
    wrapper_pid: i64,
    wrapper_started_at: String,
    reference: Option<i64>,
    parent: Option<String>,
    created_at: String,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
    open: bool,
    origin: &'static str,
}

impl<'a> NewLaunch<'a> {
    /// The row for `launch`, whose tracker item has the row id `reference`.
    pub(in crate::sqlite) fn new(
        launch: &'a session::Launch,
        reference: Option<i64>,
    ) -> Result<Self, PathEncodingError> {
        let placement = launch.placement();
        let state = LaunchStateColumns::from(launch.state());
        Ok(Self {
            launch_id: launch.id().to_string(),
            host: placement.host.as_str(),
            title: placement.title.as_ref().map(Title::as_str),
            cwd: placement.cwd.text()?,
            worktree: placement.worktree.as_deref().map(Path::text).transpose()?,
            terminal_kind: placement.terminal.as_ref().map(Terminal::kind),
            terminal_id: placement.terminal.as_ref().and_then(Terminal::id),
            wrapper_pid: i64::from(launch.wrapper().pid()),
            wrapper_started_at: launch.wrapper().started_at().stamp(),
            reference,
            parent: placement.parent.map(|p| p.to_string()),
            created_at: launch.created_at().stamp(),
            closing_requested_at: state.lifecycle.closing_requested_at.map(|t| t.stamp()),
            ended_at: state.lifecycle.ended_at.map(|t| t.stamp()),
            end_reason: state.lifecycle.end_reason,
            open: state.open,
            origin: launch.origin().as_str(),
        })
    }
}
