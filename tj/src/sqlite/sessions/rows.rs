use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use diesel::{Insertable, NullableExpressionMethods, Queryable, Selectable, sqlite::Sqlite};
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{PathEncodingError, PathExt};
use crate::{
    domain::{
        owner::Host,
        session::{
            self, Boot, Handle, LaunchState, Placement, Role, Saved, SavedLaunch, State, Terminal,
            Title, Work, Wrapper, ending::Ending, ports::Identity,
        },
        tracker::Reference,
    },
    sqlite::{
        DateTimeExt, ReadError,
        rows::{MissingRow, ReferenceColumns},
        schema::{launches, session_links, sessions, worktrees},
        stored::Stored,
    },
};

/// A lifecycle is stored with both a close request and an end, or an end without its reason.
#[derive(Debug, Error)]
#[error("a stored lifecycle must be running, closing or ended with a reason")]
struct LifecycleError;

/// A wrapper's PID and start time are stored together or not at all, and its boot only with them.
#[derive(Debug, Error)]
#[error("a wrapper's PID and start time must be stored together, and its boot only with them")]
struct WrapperError;

/// A session's work is stored with a name TJ doesn't know.
#[derive(Debug, Error)]
#[error("a session's work must be unknown, untracked, unfinished or finished")]
struct WorkError;

/// A native session handle stored as host and UUID columns, which are NULL together when an
/// outer join finds no session. Selected from a joined `sessions`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct HandleColumns {
    #[diesel(select_expression = sessions::host.nullable())]
    host: Stored<Option<String>>,
    #[diesel(select_expression = sessions::native_id.nullable())]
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
            (None, Some(at), Some(ending)) => Ok(State::Ended {
                at,
                ending: Ending::read(&ending),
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
            State::Ended { at, ending } => Self {
                ended_at: Some(*at),
                end_reason: Some(ending.as_str().to_owned()),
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
            // An ended launch's tab cannot hold its session.
            State::Ended { at, ending } => LaunchState::Ended { at, ending },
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
            LaunchState::Ended { at, ending } => StateColumns::from(&State::Ended {
                at: *at,
                ending: ending.clone(),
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

/// A wrapper process stored as PID, start-time and boot columns.
struct WrapperColumns {
    pid: Option<i64>,
    started_at: Option<DateTime<Utc>>,
    boot: Option<Boot>,
}

impl WrapperColumns {
    /// Read the stored PID, start time and boot.
    fn read(
        pid: &Stored<Option<i64>>,
        started_at: &Stored<Option<String>>,
        boot_id: &Stored<Option<String>>,
        start_ticks: &Stored<Option<i64>>,
    ) -> Result<Self, ReadError> {
        let boot = match (
            boot_id.checked("wrapper_boot_id")?,
            start_ticks.checked("wrapper_start_ticks")?,
        ) {
            (Some(id), Some(ticks)) => Some(Boot::new(
                Uuid::parse_str(id).map_err(|e| ReadError::invalid("wrapper_boot_id", e))?,
                u64::try_from(*ticks).map_err(|e| ReadError::invalid("wrapper_start_ticks", e))?,
            )),
            (None, None) => None,
            _ => return Err(ReadError::invalid("wrapper", WrapperError)),
        };
        Ok(Self {
            pid: *pid.checked("wrapper_pid")?,
            started_at: started_at.optional_time("wrapper_started_at")?,
            boot,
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
                columns.boot,
            ))),
            (None, None) if columns.boot.is_none() => Ok(None),
            _ => Err(ReadError::invalid("wrapper", WrapperError)),
        }
    }
}

/// Wrappers as the store's columns hold them.
#[ext(WrapperExt)]
pub(in crate::sqlite) impl Wrapper {
    /// This wrapper's boot as its columns store it: the boot's ID and the start ticks. Ticks
    /// beyond `i64`, which no machine runs long enough to reach, are stored without a boot, so
    /// the start time identifies the wrapper instead.
    fn boot_columns(&self) -> (Option<String>, Option<i64>) {
        self.boot()
            .and_then(|boot| Some((boot.id().to_string(), i64::try_from(boot.ticks()).ok()?)))
            .map_or((None, None), |(id, ticks)| (Some(id), Some(ticks)))
    }
}

/// A row of `sessions`.
#[derive(Queryable, Selectable)]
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
    wrapper_boot_id: Stored<Option<String>>,
    wrapper_start_ticks: Stored<Option<i64>>,
    work: Stored<String>,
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
        WrapperColumns::read(
            &self.wrapper_pid,
            &self.wrapper_started_at,
            &self.wrapper_boot_id,
            &self.wrapper_start_ticks,
        )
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
        self.work()?;
        Ok(())
    }

    fn work(&self) -> Result<Work, ReadError> {
        Work::named(self.work.checked("work")?).ok_or_else(|| ReadError::invalid("work", WorkError))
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
            work: row.work()?,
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

/// A row of `launches` with its tracker reference and session.
#[derive(Queryable, Selectable)]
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
    session: Stored<Option<i64>>,
    #[diesel(embed)]
    handle: HandleColumns,
    closing_requested_at: Stored<Option<String>>,
    ended_at: Stored<Option<String>>,
    end_reason: Stored<Option<String>>,
    open: Stored<bool>,
    wrapper_boot_id: Stored<Option<String>>,
    wrapper_start_ticks: Stored<Option<i64>>,
    cutover: Stored<bool>,
    branch: Stored<Option<String>>,
    client_started_at: Stored<Option<String>>,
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
        WrapperColumns::read(
            &self.wrapper_pid,
            &self.wrapper_started_at,
            &self.wrapper_boot_id,
            &self.wrapper_start_ticks,
        )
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
        self.session.checked("session")?;
        self.handle.check()?;
        self.state()?;
        self.cutover.checked("cutover")?;
        self.branch.checked("branch")?;
        self.client_started_at.optional_time("client_started_at")?;
        Ok(())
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
        let branch = row.branch.read("branch")?;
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
        session::Launch::restore(SavedLaunch {
            id: TypedUuid::from_str(&row.id.read("launch_id")?)
                .map_err(|e| ReadError::invalid("launch_id", e))?,
            placement,
            wrapper,
            created_at,
            bound: session.map(|handle| (handle, branch)),
            state: LaunchState::try_from(state)?,
            cutover: row.cutover.read("cutover")?,
            client_started_at: row.client_started_at.optional_time("client_started_at")?,
        })
        .map_err(|e| ReadError::invalid("session", e))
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
    wrapper_boot_id: Option<String>,
    wrapper_start_ticks: Option<i64>,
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
        let (wrapper_boot_id, wrapper_start_ticks) = session
            .wrapper()
            .map_or((None, None), |wrapper| wrapper.boot_columns());
        Ok(Self {
            host: handle.host().as_str(),
            native_id: handle.native_id().to_string(),
            cwd: session.cwd().text()?,
            worktree: session.worktree().map(Path::text).transpose()?,
            terminal_kind: session.terminal().map(Terminal::kind),
            terminal_id: session.terminal().and_then(Terminal::id),
            wrapper_pid: session.wrapper().map(|w| i64::from(w.pid())),
            wrapper_started_at: session.wrapper().map(|w| w.started_at().stamp()),
            wrapper_boot_id,
            wrapper_start_ticks,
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
    wrapper_boot_id: Option<String>,
    wrapper_start_ticks: Option<i64>,
    reference: Option<i64>,
    parent: Option<String>,
    created_at: String,
    closing_requested_at: Option<String>,
    ended_at: Option<String>,
    end_reason: Option<String>,
    open: bool,
    branch: Option<&'a str>,
}

impl<'a> NewLaunch<'a> {
    /// The row for `launch`, whose tracker item has the row id `reference`.
    pub(in crate::sqlite) fn new(
        launch: &'a session::Launch,
        reference: Option<i64>,
    ) -> Result<Self, PathEncodingError> {
        let placement = launch.placement();
        let state = LaunchStateColumns::from(launch.state());
        let (wrapper_boot_id, wrapper_start_ticks) = launch.wrapper().boot_columns();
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
            wrapper_boot_id,
            wrapper_start_ticks,
            reference,
            parent: placement.parent.map(|p| p.to_string()),
            created_at: launch.created_at().stamp(),
            closing_requested_at: state.lifecycle.closing_requested_at.map(|t| t.stamp()),
            ended_at: state.lifecycle.ended_at.map(|t| t.stamp()),
            end_reason: state.lifecycle.end_reason,
            open: state.open,
            branch: launch.branch(),
        })
    }
}

/// The columns of a `worktrees` row that say which checkout it is and who started in it.
#[derive(Queryable, Selectable)]
#[diesel(table_name = worktrees, check_for_backend(Sqlite))]
pub(in crate::sqlite) struct Checkout {
    id: Stored<Option<i64>>,
    git_dir: Stored<String>,
    git_dir_created_at: Stored<String>,
    common_dir: Stored<String>,
    starter: Stored<Option<i64>>,
}

impl Checkout {
    /// The row's id.
    pub(in crate::sqlite) fn id(&self) -> Result<Option<i64>, ReadError> {
        self.id.checked("id").copied()
    }

    /// The session that started in the checkout.
    pub(in crate::sqlite) fn starter(&self) -> Result<Option<i64>, ReadError> {
        self.starter.checked("starter").copied()
    }

    /// Which worktree it is, by its Git folder and when that was made.
    pub(in crate::sqlite) fn identity(self) -> Result<Identity, ReadError> {
        let created_at =
            DateTime::parse_from_rfc3339(&self.git_dir_created_at.read("git_dir_created_at")?)
                .map(|time| time.with_timezone(&Utc))
                .map_err(|e| ReadError::invalid("git_dir_created_at", e))?;
        Ok(Identity {
            git_dir: self.git_dir.read("git_dir")?.into(),
            common_dir: self.common_dir.read("common_dir")?.into(),
            created_at: Some(created_at),
        })
    }
}
