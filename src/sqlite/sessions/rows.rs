//! Converts SQLite rows to session and launch values and maps those values back to the stored
//! columns.

use std::{
    error::Error,
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use diesel::{
    Insertable, NullableExpressionMethods, Queryable, Selectable, dsl::AssumeNotNull,
    sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use crate::folders::{NotUnicodeError, PathExt as _};
use crate::{
    domain::{
        client::Client,
        session::{
            self, ClaimOwner, ClaimPath, EndReason, Handle, Host, LaunchState, Placement, Role,
            Saved, State, Title, Wrapper,
        },
        tracker::Reference,
    },
    sqlite::{
        DateTimeExt, Malformed, ReadError, StrExt,
        rows::{MISSING_ROW, ReferenceColumns},
        schema::{launches, session_links, sessions, worktree_claims},
    },
};

/// A native session handle stored as host and UUID columns, which are NULL together when an
/// outer join finds no session. Selected from a joined `sessions`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct HandleColumns {
    #[diesel(select_expression = sessions::host.nullable())]
    host: Option<String>,
    #[diesel(select_expression = sessions::native_id.nullable())]
    native_id: Option<String>,
}

impl HandleColumns {
    /// Whether no session was found.
    pub(in crate::sqlite) fn is_absent(&self) -> bool {
        self.host.is_none()
    }

    /// The handle stored as `host` and `native_id`.
    pub(super) fn parse(host: &str, native_id: &str) -> Result<Handle, ReadError> {
        Ok(Handle::new(
            Client::parse(host).map_err(|e| ReadError::invalid("host", e))?,
            Uuid::parse_str(native_id).map_err(|e| ReadError::invalid("native_id", e))?,
        ))
    }

    /// The session's handle, which must be present.
    pub(in crate::sqlite) fn require(self) -> Result<Handle, ReadError> {
        Option::<Handle>::try_from(self)?.ok_or_else(|| ReadError::invalid("session", MISSING_ROW))
    }
}

impl TryFrom<HandleColumns> for Option<Handle> {
    type Error = ReadError;

    fn try_from(columns: HandleColumns) -> Result<Self, Self::Error> {
        let (Some(host), Some(native_id)) = (columns.host, columns.native_id) else {
            return Ok(None);
        };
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
        closing_requested_at: Option<&str>,
        ended_at: Option<&str>,
        end_reason: Option<String>,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            closing_requested_at: closing_requested_at
                .map(|at| at.time("closing_requested_at"))
                .transpose()?,
            ended_at: ended_at.map(|at| at.time("ended_at")).transpose()?,
            end_reason,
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
            _ => Err(ReadError::invalid(
                "lifecycle",
                Malformed("a stored lifecycle must be running, closing or ended with a reason"),
            )),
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
            State::Closing { requested_at } if columns.open => {
                LaunchState::Closing { requested_at }
            }
            State::Closing { requested_at } => LaunchState::ClosingDetached { requested_at },
            // An ended launch's tab cannot hold its session.
            State::Ended { at, reason } => LaunchState::Ended { at, reason },
        })
    }
}

impl From<&LaunchState> for LaunchStateColumns {
    fn from(state: &LaunchState) -> Self {
        let lifecycle = match state {
            LaunchState::Open | LaunchState::Detached => StateColumns::running(),
            LaunchState::Closing { requested_at }
            | LaunchState::ClosingDetached { requested_at } => {
                StateColumns::from(&State::Closing {
                    requested_at: *requested_at,
                })
            }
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

/// A nullable `column`'s text, parsed when present.
fn optional<T, E: Error + Send + Sync + 'static>(
    text: Option<&str>,
    column: &'static str,
    parse: impl FnOnce(&str) -> Result<T, E>,
) -> Result<Option<T>, ReadError> {
    text.map(parse)
        .transpose()
        .map_err(|e| ReadError::invalid(column, e))
}

/// A row of `sessions`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Session {
    #[diesel(
        select_expression = sessions::id.assume_not_null(),
        select_expression_type = AssumeNotNull<sessions::id>
    )]
    id: i64,
    host: String,
    native_id: String,
    cwd: String,
    worktree: Option<String>,
    terminal_kind: Option<String>,
    terminal_id: Option<String>,
    title: Option<String>,
    parent: Option<String>,
    wrapper_pid: Option<i64>,
    wrapper_started_at: Option<String>,
    launch_id: Option<String>,
    started_at: String,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
}

impl Session {
    /// The row id.
    pub(in crate::sqlite) fn id(&self) -> i64 {
        self.id
    }
}

/// A recorded session and its links.
impl TryFrom<(Session, Vec<Link>)> for session::Session {
    type Error = ReadError;

    fn try_from((row, links): (Session, Vec<Link>)) -> Result<Self, Self::Error> {
        let wrapper = match (row.wrapper_pid, row.wrapper_started_at) {
            (Some(pid), Some(started_at)) => Some(Wrapper::new(
                u32::try_from(pid).map_err(|e| ReadError::invalid("wrapper_pid", e))?,
                started_at.time("wrapper_started_at")?,
            )),
            (None, None) => None,
            _ => {
                return Err(ReadError::invalid(
                    "wrapper",
                    Malformed("a wrapper's PID and start time must be stored together"),
                ));
            }
        };
        let state = StateColumns::read(
            row.closing_requested_at.as_deref(),
            row.ended_at.as_deref(),
            row.end_reason,
        )?;
        let saved = Saved {
            handle: HandleColumns::parse(&row.host, &row.native_id)?,
            worktree: row.worktree.map(PathBuf::from),
            host: optional(row.terminal_kind.as_deref(), "terminal_kind", |kind| {
                Host::new(kind, row.terminal_id.as_deref())
            })?,
            title: optional(row.title.as_deref(), "title", Title::parse)?,
            parent: optional(row.parent.as_deref(), "parent", Handle::parse)?,
            cwd: PathBuf::from(row.cwd),
            wrapper,
            launch: optional(row.launch_id.as_deref(), "launch_id", TypedUuid::from_str)?,
            started_at: row.started_at.time("started_at")?,
            state: State::try_from(state)?,
            links: links
                .into_iter()
                .map(session::Link::try_from)
                .collect::<Result<_, _>>()?,
        };
        session::Session::restore(saved).map_err(|e| ReadError::invalid("session_links", e))
    }
}

/// A row of `session_links` with its tracker reference.
#[derive(Queryable, Selectable)]
#[diesel(table_name = session_links, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Link {
    #[diesel(embed)]
    item: ReferenceColumns,
    role: String,
    linked_at: String,
}

impl TryFrom<Link> for session::Link {
    type Error = ReadError;

    fn try_from(row: Link) -> Result<Self, Self::Error> {
        let linked_at = row.linked_at.time("linked_at")?;
        let item = Option::<Reference>::try_from(row.item)?
            .ok_or_else(|| ReadError::invalid("tracker reference", MISSING_ROW))?;
        Ok(session::Link::restore(
            item,
            Role::parse(&row.role).map_err(|e| ReadError::invalid("role", e))?,
            linked_at,
        ))
    }
}

/// A row of `launches` with its tracker reference and session.
#[derive(Queryable, Selectable)]
#[diesel(table_name = launches, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Launch {
    /// The `launch_id` column, which identifies the launch.
    #[diesel(column_name = launch_id)]
    id: String,
    host: String,
    cwd: String,
    worktree: Option<String>,
    terminal_kind: Option<String>,
    terminal_id: Option<String>,
    title: Option<String>,
    parent: Option<String>,
    copy_of: Option<String>,
    wrapper_pid: i64,
    wrapper_started_at: String,
    reference: Option<i64>,
    #[diesel(embed)]
    item: ReferenceColumns,
    created_at: String,
    session: Option<i64>,
    #[diesel(embed)]
    handle: HandleColumns,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
    open: bool,
}

impl TryFrom<Launch> for session::Launch {
    type Error = ReadError;

    fn try_from(row: Launch) -> Result<Self, Self::Error> {
        let wrapper = Wrapper::new(
            u32::try_from(row.wrapper_pid).map_err(|e| ReadError::invalid("wrapper_pid", e))?,
            row.wrapper_started_at.time("wrapper_started_at")?,
        );
        let state = LaunchStateColumns {
            lifecycle: StateColumns::read(
                row.closing_requested_at.as_deref(),
                row.ended_at.as_deref(),
                row.end_reason,
            )?,
            open: row.open,
        };
        let created_at = row.created_at.time("created_at")?;
        let item = match (row.reference, row.item.is_absent()) {
            (None, _) => None,
            (Some(_), false) => Option::<Reference>::try_from(row.item)?,
            (Some(_), true) => return Err(ReadError::invalid("reference", MISSING_ROW)),
        };
        let session = match (row.session, row.handle.is_absent()) {
            (None, _) => None,
            (Some(_), false) => Option::<Handle>::try_from(row.handle)?,
            (Some(_), true) => return Err(ReadError::invalid("session", MISSING_ROW)),
        };
        let placement = Placement {
            client: Client::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?,
            worktree: row.worktree.map(PathBuf::from),
            host: optional(row.terminal_kind.as_deref(), "terminal_kind", |kind| {
                Host::new(kind, row.terminal_id.as_deref())
            })?,
            title: optional(row.title.as_deref(), "title", Title::parse)?,
            parent: optional(row.parent.as_deref(), "parent", Handle::parse)?,
            copy_of: optional(row.copy_of.as_deref(), "copy_of", Handle::parse)?,
            cwd: PathBuf::from(row.cwd),
            item,
        };
        session::Launch::restore(
            TypedUuid::from_str(&row.id).map_err(|e| ReadError::invalid("launch_id", e))?,
            placement,
            wrapper,
            created_at,
            session,
            LaunchState::try_from(state)?,
        )
        .map_err(|e| ReadError::invalid("session", e))
    }
}

/// A row of `worktree_claims` with its owning session.
#[derive(Queryable, Selectable)]
#[diesel(table_name = worktree_claims, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Claim {
    path: String,
    launch_id: Option<String>,
    claimed_at: String,
    #[diesel(embed)]
    session: HandleColumns,
}

impl TryFrom<Claim> for session::Claim {
    type Error = ReadError;

    fn try_from(row: Claim) -> Result<Self, Self::Error> {
        let claimed_at = row.claimed_at.time("claimed_at")?;
        Ok(session::Claim::new(
            ClaimPath::new(Path::new(&row.path)).map_err(|e| ReadError::invalid("path", e))?,
            ClaimOwner {
                session: row.session.require()?,
                launch: optional(row.launch_id.as_deref(), "launch_id", TypedUuid::from_str)?,
            },
            claimed_at,
        ))
    }
}

/// A session's `sessions` row as `tj` writes it.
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
    type Error = NotUnicodeError;

    fn try_from(session: &'a session::Session) -> Result<Self, Self::Error> {
        let handle = session.id();
        let state = StateColumns::from(session.state());
        Ok(Self {
            host: handle.client().as_str(),
            native_id: handle.native_id().to_string(),
            cwd: session.cwd().text()?,
            worktree: session.worktree().map(Path::text).transpose()?,
            terminal_kind: session.host().map(Host::kind),
            terminal_id: session.host().and_then(Host::id),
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

/// A launch's `launches` row as `tj` writes it, apart from its session, which is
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
    copy_of: Option<String>,
    created_at: String,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
    open: bool,
}

impl<'a> NewLaunch<'a> {
    /// The row for `launch`, whose tracker item has the row id `reference`.
    pub(in crate::sqlite) fn new(
        launch: &'a session::Launch,
        reference: Option<i64>,
    ) -> Result<Self, NotUnicodeError> {
        let placement = launch.placement();
        let state = LaunchStateColumns::from(launch.state());
        Ok(Self {
            launch_id: launch.id().to_string(),
            host: placement.client.as_str(),
            title: placement.title.as_ref().map(Title::as_str),
            cwd: placement.cwd.text()?,
            worktree: placement.worktree.as_deref().map(Path::text).transpose()?,
            terminal_kind: placement.host.as_ref().map(Host::kind),
            terminal_id: placement.host.as_ref().and_then(Host::id),
            wrapper_pid: i64::from(launch.wrapper().pid()),
            wrapper_started_at: launch.wrapper().started_at().stamp(),
            reference,
            parent: placement.parent.map(|p| p.to_string()),
            copy_of: placement.copy_of.map(|original| original.to_string()),
            created_at: launch.created_at().stamp(),
            closing_requested_at: state.lifecycle.closing_requested_at.map(|t| t.stamp()),
            ended_at: state.lifecycle.ended_at.map(|t| t.stamp()),
            end_reason: state.lifecycle.end_reason,
            open: state.open,
        })
    }
}
