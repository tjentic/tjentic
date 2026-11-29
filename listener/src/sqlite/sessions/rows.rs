use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use rusqlite::Row;
use thiserror::Error;
use uuid::Uuid;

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
        ReadError, RowExt,
        rows::{MissingRow, ReferenceColumns},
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

/// A native session handle stored as host and UUID columns under one prefix.
pub(in crate::sqlite) struct HandleColumns {
    host: String,
    native_id: String,
}

impl HandleColumns {
    /// Read `{prefix}host` and `{prefix}native_id`, which are absent together.
    pub(in crate::sqlite) fn read(row: &Row<'_>, prefix: &str) -> Result<Option<Self>, ReadError> {
        let host: Option<String> = row.column(&format!("{prefix}host"))?;
        host.map(|host| {
            Ok(Self {
                host,
                native_id: row.column(&format!("{prefix}native_id"))?,
            })
        })
        .transpose()
    }

    /// Read `{prefix}host` and `{prefix}native_id`, which must be present.
    pub(in crate::sqlite) fn require(row: &Row<'_>, prefix: &str) -> Result<Self, ReadError> {
        Self::read(row, prefix)?.ok_or_else(|| ReadError::invalid("session", MissingRow))
    }
}

impl TryFrom<HandleColumns> for Handle {
    type Error = ReadError;

    fn try_from(columns: HandleColumns) -> Result<Self, Self::Error> {
        Ok(Handle::new(
            Host::parse(&columns.host).map_err(|e| ReadError::invalid("host", e))?,
            Uuid::parse_str(&columns.native_id).map_err(|e| ReadError::invalid("native_id", e))?,
        ))
    }
}

/// A lifecycle stored as close-request and end columns.
pub(in crate::sqlite) struct StateColumns {
    pub(in crate::sqlite) closing_requested_at: Option<DateTime<Utc>>,
    pub(in crate::sqlite) ended_at: Option<DateTime<Utc>>,
    pub(in crate::sqlite) end_reason: Option<String>,
}

impl StateColumns {
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            closing_requested_at: row.optional_time("closing_requested_at")?,
            ended_at: row.optional_time("ended_at")?,
            end_reason: row.column("end_reason")?,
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

impl LaunchStateColumns {
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            lifecycle: StateColumns::read(row)?,
            open: row.column("open")?,
        })
    }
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
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            cwd: row.column("cwd")?,
            worktree: row.column("worktree")?,
            terminal_kind: row.column("terminal_kind")?,
            terminal_id: row.column("terminal_id")?,
            title: row.column("title")?,
            parent: row.column("parent")?,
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
    fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            pid: row.column("wrapper_pid")?,
            started_at: row.optional_time("wrapper_started_at")?,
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

/// A row of `sessions`, with its links once they are read.
pub(in crate::sqlite) struct Session {
    pub(in crate::sqlite) id: i64,
    handle: HandleColumns,
    place: PlaceColumns,
    wrapper: WrapperColumns,
    launch_id: Option<String>,
    started_at: DateTime<Utc>,
    state: StateColumns,
    links: Vec<Link>,
}

impl Session {
    /// Read a row selected with the columns of `sessions`.
    pub(in crate::sqlite) fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            id: row.column("id")?,
            handle: HandleColumns::require(row, "")?,
            place: PlaceColumns::read(row)?,
            wrapper: WrapperColumns::read(row)?,
            launch_id: row.column("launch_id")?,
            started_at: row.time("started_at")?,
            state: StateColumns::read(row)?,
            links: Vec::new(),
        })
    }

    /// Attach the session's links.
    pub(in crate::sqlite) fn with_links(self, links: Vec<Link>) -> Self {
        Self { links, ..self }
    }
}

impl TryFrom<Session> for session::Session {
    type Error = ReadError;

    fn try_from(row: Session) -> Result<Self, Self::Error> {
        let saved = Saved {
            handle: Handle::try_from(row.handle)?,
            worktree: row.place.worktree(),
            terminal: row.place.terminal()?,
            title: row.place.title()?,
            parent: row.place.parent()?,
            cwd: PathBuf::from(row.place.cwd),
            wrapper: Option::<Wrapper>::try_from(row.wrapper)?,
            launch: row
                .launch_id
                .as_deref()
                .map(TypedUuid::from_str)
                .transpose()
                .map_err(|e| ReadError::invalid("launch_id", e))?,
            started_at: row.started_at,
            state: State::try_from(row.state)?,
            links: row
                .links
                .into_iter()
                .map(session::Link::try_from)
                .collect::<Result<_, _>>()?,
        };
        session::Session::restore(saved).map_err(|e| ReadError::invalid("session_links", e))
    }
}

/// A row of `session_links` joined to its tracker reference as `item_*` columns.
pub(in crate::sqlite) struct Link {
    item: Option<ReferenceColumns>,
    role: String,
    linked_at: DateTime<Utc>,
}

impl Link {
    /// Read a link with its `role`, `linked_at` and `item_*` reference columns.
    pub(in crate::sqlite) fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            item: ReferenceColumns::read(row, "item_")?,
            role: row.column("role")?,
            linked_at: row.time("linked_at")?,
        })
    }
}

impl Link {
    /// Whether the link names a tracker reference that has no row.
    pub(in crate::sqlite) fn misses_item(&self) -> bool {
        self.item.is_none()
    }
}

impl TryFrom<Link> for session::Link {
    type Error = ReadError;

    fn try_from(row: Link) -> Result<Self, Self::Error> {
        Ok(session::Link::restore(
            row.item
                .ok_or_else(|| ReadError::invalid("tracker reference", MissingRow))?
                .try_into()?,
            Role::parse(&row.role).map_err(|e| ReadError::invalid("role", e))?,
            row.linked_at,
        ))
    }
}

/// A row of `launches` joined to its tracker reference as `item_*` and its session as
/// `session_*` columns.
pub(in crate::sqlite) struct Launch {
    /// The `launch_id` column, which identifies the launch.
    id: String,
    host: String,
    place: PlaceColumns,
    wrapper: WrapperColumns,
    reference: Option<i64>,
    item: Option<ReferenceColumns>,
    created_at: DateTime<Utc>,
    origin: String,
    session: Option<i64>,
    handle: Option<HandleColumns>,
    state: LaunchStateColumns,
}

impl Launch {
    /// Read a row selected with the columns of `launches` and the joined `item_*` and
    /// `session_*` columns.
    pub(in crate::sqlite) fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            id: row.column("launch_id")?,
            host: row.column("host")?,
            place: PlaceColumns::read(row)?,
            wrapper: WrapperColumns::read(row)?,
            reference: row.column("reference")?,
            item: ReferenceColumns::read(row, "item_")?,
            created_at: row.time("created_at")?,
            origin: row.column("origin")?,
            session: row.column("session")?,
            handle: HandleColumns::read(row, "session_")?,
            state: LaunchStateColumns::read(row)?,
        })
    }

    /// Whether the launch names a tracker reference that has no row.
    pub(in crate::sqlite) fn misses_item(&self) -> bool {
        self.reference.is_some() && self.item.is_none()
    }

    /// Whether the launch names a session that has no row.
    pub(in crate::sqlite) fn misses_session(&self) -> bool {
        self.session.is_some() && self.handle.is_none()
    }
}

impl TryFrom<Launch> for session::Launch {
    type Error = ReadError;

    fn try_from(row: Launch) -> Result<Self, Self::Error> {
        let item = match (row.reference, row.item) {
            (None, _) => None,
            (Some(_), Some(columns)) => Some(Reference::try_from(columns)?),
            (Some(_), None) => return Err(ReadError::invalid("reference", MissingRow)),
        };
        let session = match (row.session, row.handle) {
            (None, _) => None,
            (Some(_), Some(columns)) => Some(Handle::try_from(columns)?),
            (Some(_), None) => return Err(ReadError::invalid("session", MissingRow)),
        };
        let placement = Placement {
            host: Host::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?,
            worktree: row.place.worktree(),
            terminal: row.place.terminal()?,
            title: row.place.title()?,
            parent: row.place.parent()?,
            cwd: PathBuf::from(row.place.cwd),
            item,
        };
        let wrapper = Option::<Wrapper>::try_from(row.wrapper)?
            .ok_or_else(|| ReadError::invalid("wrapper", WrapperError))?;
        session::Launch::restore(
            TypedUuid::from_str(&row.id).map_err(|e| ReadError::invalid("launch_id", e))?,
            placement,
            wrapper,
            row.created_at,
            Origin::parse(&row.origin).map_err(|e| ReadError::invalid("origin", e))?,
            session,
            LaunchState::try_from(row.state)?,
        )
        .map_err(|e| ReadError::invalid("session", e))
    }
}

/// A row of `worktree_claims` with its owning session as `session_*` columns.
pub(in crate::sqlite) struct Claim {
    path: String,
    session: Option<HandleColumns>,
    launch_id: Option<String>,
    claimed_at: DateTime<Utc>,
}

impl Claim {
    /// Read a claim's `path`, `launch_id`, `claimed_at` and `session_*` columns.
    pub(in crate::sqlite) fn read(row: &Row<'_>) -> Result<Self, ReadError> {
        Ok(Self {
            path: row.column("path")?,
            session: HandleColumns::read(row, "session_")?,
            launch_id: row.column("launch_id")?,
            claimed_at: row.time("claimed_at")?,
        })
    }

    /// Whether the claim names a session that has no row.
    pub(in crate::sqlite) fn misses_session(&self) -> bool {
        self.session.is_none()
    }
}

impl TryFrom<Claim> for session::Claim {
    type Error = ReadError;

    fn try_from(row: Claim) -> Result<Self, Self::Error> {
        Ok(session::Claim::new(
            ClaimPath::new(Path::new(&row.path)).map_err(|e| ReadError::invalid("path", e))?,
            ClaimOwner {
                session: row
                    .session
                    .ok_or_else(|| ReadError::invalid("session", MissingRow))?
                    .try_into()?,
                launch: row
                    .launch_id
                    .as_deref()
                    .map(TypedUuid::from_str)
                    .transpose()
                    .map_err(|e| ReadError::invalid("launch_id", e))?,
            },
            row.claimed_at,
        ))
    }
}
