/// How a launch ended, and what that makes its tab.
pub mod ending;
/// The operating-system boundary the session area needs.
pub mod ports;
/// Reopening the sessions a form of `tj recover` chooses.
pub mod service;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;
use uuid::Uuid;

use super::{
    owner::{Host, HostError},
    slug::{self, Slug},
    tracker::Reference,
};
use ending::{Cause, Ending, Stop, Tab};
use ports::{ProcessTableError, Processes};

/// A native conversation: `host:uuid`, where the host assigned the UUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handle {
    host: Host,
    native_id: Uuid,
}

/// The text is not `host:uuid` for a supported native host.
#[derive(Debug, Error)]
pub enum HandleError {
    /// The text has no `host:` prefix.
    #[error("`{0}` is not `host:session-id`")]
    Shape(String),
    /// The host is not Claude or Codex.
    #[error(transparent)]
    Host(#[from] HostError),
    /// The native id is not a UUID.
    #[error("`{0}` is not a native session UUID")]
    Id(String),
}

impl Handle {
    /// Identify one native conversation.
    pub fn new(host: Host, native_id: Uuid) -> Self {
        Self { host, native_id }
    }

    /// Parse `host:uuid`.
    pub fn parse(text: &str) -> Result<Self, HandleError> {
        let (host, id) = text
            .split_once(':')
            .ok_or_else(|| HandleError::Shape(text.to_owned()))?;
        let host = Host::parse(host)?;
        let native_id = Uuid::parse_str(id).map_err(|_| HandleError::Id(id.to_owned()))?;
        Ok(Self { host, native_id })
    }

    /// The native host that owns the conversation.
    pub fn host(self) -> Host {
        self.host
    }

    /// The host's conversation UUID.
    pub fn native_id(self) -> Uuid {
        self.native_id
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host.as_str(), self.native_id)
    }
}

/// A tab title by which people address a session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Title(String);

/// A title must have visible text.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a title must have visible text")]
pub struct TitleError;

impl Title {
    /// Accept text with at least one visible character.
    pub fn parse(text: &str) -> Result<Self, TitleError> {
        if text.trim().is_empty() {
            Err(TitleError)
        } else {
            Ok(Self(text.to_owned()))
        }
    }

    /// Borrow the title.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A session's advisory role on a tracker item, such as `owner` or `reviewer`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Role(Slug);

impl Role {
    /// The role a launch's item link receives.
    pub const OWNER: &str = "owner";

    /// The default role.
    pub fn owner() -> Self {
        Self(Slug::parse(Self::OWNER).expect("owner is a valid role"))
    }

    /// Accept any lowercase role name.
    pub fn parse(text: &str) -> Result<Self, slug::ParseError> {
        Slug::parse(text).map(Self)
    }

    /// Borrow the role name.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// The terminal tab or pane a session runs in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Terminal {
    kind: Slug,
    id: Option<String>,
}

impl Terminal {
    /// A terminal kind such as `kitty` or `windows-terminal`, and its tab id.
    pub fn new(kind: &str, id: Option<&str>) -> Result<Self, slug::ParseError> {
        Ok(Self {
            kind: Slug::parse(kind)?,
            id: id.map(str::to_owned),
        })
    }

    /// The terminal kind.
    pub fn kind(&self) -> &str {
        self.kind.as_str()
    }

    /// The tab or pane id.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
}

/// Recorded start times are compared at this precision, so a reused PID is not the same process.
const SAME_PROCESS: TimeDelta = TimeDelta::seconds(2);

/// When a process started on Linux: the boot it started in, and the clock ticks after that boot
/// at which it started. A change to the system clock moves neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Boot {
    id: Uuid,
    ticks: u64,
}

impl Boot {
    /// The boot's ID, as the kernel reports it, and the process's start in ticks after it.
    pub fn new(id: Uuid, ticks: u64) -> Self {
        Self { id, ticks }
    }

    /// The boot's ID.
    pub fn id(self) -> Uuid {
        self.id
    }

    /// The process's start, in clock ticks after the boot.
    pub fn ticks(self) -> u64 {
        self.ticks
    }
}

/// The TJ process that owns a launch's terminal, identified by PID and when it started.
///
/// On Linux it also carries the [`Boot`] it started in, which identifies it across a change to
/// the system clock. Elsewhere, and for a launch recorded before boots were, its start time
/// identifies it; on Windows that is the process's creation time, which a clock change doesn't
/// move either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Wrapper {
    pid: u32,
    started_at: DateTime<Utc>,
    boot: Option<Boot>,
}

impl Wrapper {
    /// Identify a process by its PID, start time and, on Linux, its boot.
    pub fn new(pid: u32, started_at: DateTime<Utc>, boot: Option<Boot>) -> Self {
        Self {
            pid,
            started_at,
            boot,
        }
    }

    /// Identify a live process from the process table.
    pub fn running(
        pid: u32,
        processes: &impl Processes,
    ) -> Result<Option<Self>, ProcessTableError> {
        let Some(started_at) = processes.started_at(pid)? else {
            return Ok(None);
        };
        Ok(Some(Self::new(pid, started_at, processes.boot(pid)?)))
    }

    /// The process id.
    pub fn pid(self) -> u32 {
        self.pid
    }

    /// When the process started, by the system clock when it was recorded.
    pub fn started_at(self) -> DateTime<Utc> {
        self.started_at
    }

    /// The boot the process started in, recorded on Linux.
    pub fn boot(self) -> Option<Boot> {
        self.boot
    }

    /// Whether this exact process still runs; a reused PID with another start does not count.
    /// A recorded boot decides when the process table reports one, so a clock change since can't
    /// make a running process look stopped.
    pub fn is_running(self, processes: &impl Processes) -> Result<bool, ProcessTableError> {
        let Some(started) = processes.started_at(self.pid)? else {
            return Ok(false);
        };
        if let Some(recorded) = self.boot
            && let Some(seen) = processes.boot(self.pid)?
        {
            return Ok(recorded == seen);
        }
        Ok((started - self.started_at).abs() <= SAME_PROCESS)
    }

    /// This wrapper with its boot recorded, if this exact process still runs, matched by its PID
    /// and recorded start time. For a wrapper recorded before boots were.
    pub fn identified(self, processes: &impl Processes) -> Result<Option<Self>, ProcessTableError> {
        if self.boot.is_some() {
            return Ok(Some(self));
        }
        if !self.is_running(processes)? {
            return Ok(None);
        }
        Ok(Some(Self {
            boot: processes.boot(self.pid)?,
            ..self
        }))
    }
}

/// A session's recorded lifecycle. Whether a process is alive is read from the OS, never stored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    /// Running or able to run.
    Active,
    /// Asked to close; a closing owner cannot be taken over.
    Closing {
        /// When closing was requested.
        requested_at: DateTime<Utc>,
    },
    /// Finished.
    Ended {
        /// When it ended.
        at: DateTime<Utc>,
        /// How it ended.
        ending: Ending,
    },
}

/// A launch's recorded lifecycle. Whether its wrapper is alive is read from the OS, never stored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LaunchState {
    /// Its terminal tab held the session when the wrapper last reported.
    Open,
    /// Running, but its tab no longer holds the session: a later launch took the session over.
    Detached,
    /// Asked to close.
    Closing {
        /// When closing was requested.
        requested_at: DateTime<Utc>,
        /// Whether its tab still held the session.
        open: bool,
    },
    /// The tab and its wrapper finished.
    Ended {
        /// When it ended.
        at: DateTime<Utc>,
        /// How it ended.
        ending: Ending,
    },
}

impl LaunchState {
    /// Whether the launch's tab holds its session.
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open | Self::Closing { open: true, .. })
    }
}

/// A session's link to a tracker item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    item: Reference,
    role: Role,
    linked_at: DateTime<Utc>,
}

impl Link {
    pub(crate) fn restore(item: Reference, role: Role, linked_at: DateTime<Utc>) -> Self {
        Self {
            item,
            role,
            linked_at,
        }
    }

    /// The linked tracker item.
    pub fn item(&self) -> &Reference {
        &self.item
    }

    /// The session's advisory role.
    pub fn role(&self) -> &Role {
        &self.role
    }

    /// When the link was first made.
    pub fn linked_at(&self) -> DateTime<Utc> {
        self.linked_at
    }
}

/// Where a launch runs and what it carries into the session it binds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Placement {
    /// The native host started in the tab.
    pub host: Host,
    /// The directory the native host runs in.
    pub cwd: PathBuf,
    /// The Git worktree root containing `cwd`, if any.
    pub worktree: Option<PathBuf>,
    /// The terminal tab, when known.
    pub terminal: Option<Terminal>,
    /// The tab title.
    pub title: Option<Title>,
    /// The tracker item the session works on, linked as owner.
    pub item: Option<Reference>,
    /// The session that started this one.
    pub parent: Option<Handle>,
}

/// A terminal a launcher started for a native host, recorded before the host may assign a
/// session id.
#[derive(Debug, Clone)]
pub struct Launch {
    id: TypedUuid<Launch>,
    placement: Placement,
    wrapper: Wrapper,
    created_at: DateTime<Utc>,
    session: Option<Handle>,
    state: LaunchState,
    cutover: bool,
    branch: Option<String>,
    client_started_at: Option<DateTime<Utc>>,
}

/// A launch's saved values, unchecked until [`Launch::restore`] rebuilds the launch from them.
pub(crate) struct SavedLaunch {
    pub(crate) id: TypedUuid<Launch>,
    pub(crate) placement: Placement,
    pub(crate) wrapper: Wrapper,
    pub(crate) created_at: DateTime<Utc>,
    /// The session the launch bound, and the branch its folder held then.
    pub(crate) bound: Option<(Handle, Option<String>)>,
    pub(crate) state: LaunchState,
    pub(crate) cutover: bool,
    pub(crate) client_started_at: Option<DateTime<Utc>>,
}

/// The launch has already ended.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("launch {0} has already ended")]
pub struct LaunchEnded(pub TypedUuid<Launch>);

/// A launch cannot record this native session.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BindError {
    /// The session belongs to another host than the one the launch started.
    #[error("launch {launch} runs {expected}, not {actual}", actual = .actual.as_str(), expected = .expected.as_str())]
    Host {
        /// The launch.
        launch: TypedUuid<Launch>,
        /// The launch's host.
        expected: Host,
        /// The session's host.
        actual: Host,
    },
    /// The launch already started another session.
    #[error("launch {launch} is already bound to session {bound}")]
    Bound {
        /// The launch.
        launch: TypedUuid<Launch>,
        /// The session it started.
        bound: Handle,
    },
}

/// A launcher names each launch with a fresh UUID.
impl TypedUuidKind for Launch {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("launch");
        TAG
    }
}

impl Launch {
    /// Record a terminal whose tab is now open.
    pub fn start(
        id: TypedUuid<Launch>,
        placement: Placement,
        wrapper: Wrapper,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            placement,
            wrapper,
            created_at: now,
            session: None,
            state: LaunchState::Open,
            cutover: false,
            branch: None,
            client_started_at: None,
        }
    }

    /// Rebuild a saved launch, binding its session and the branch recorded with it with the same
    /// checks as [`Launch::bind`]. A `cutover` launch was still unended when TJ began recording
    /// endings.
    pub(crate) fn restore(saved: SavedLaunch) -> Result<Self, BindError> {
        let mut launch = Self {
            id: saved.id,
            placement: saved.placement,
            wrapper: saved.wrapper,
            created_at: saved.created_at,
            session: None,
            state: saved.state,
            cutover: saved.cutover,
            branch: None,
            client_started_at: saved.client_started_at,
        };
        if let Some((session, branch)) = saved.bound {
            launch.bind(session, branch)?;
        }
        Ok(launch)
    }

    /// Record the native session this launch started, and `branch`, the branch its folder holds
    /// now, for `tj recover --open` to compare with the folder's branch. Recording the same
    /// session again is a retry and succeeds, keeping the branch recorded first.
    pub fn bind(&mut self, session: Handle, branch: Option<String>) -> Result<(), BindError> {
        if session.host() != self.placement.host {
            return Err(BindError::Host {
                launch: self.id,
                expected: self.placement.host,
                actual: session.host(),
            });
        }
        match self.session {
            Some(bound) if bound != session => Err(BindError::Bound {
                launch: self.id,
                bound,
            }),
            Some(_) => Ok(()),
            None => {
                self.session = Some(session);
                self.branch = branch;
                Ok(())
            }
        }
    }

    /// Record that the tab and its wrapper finished.
    pub fn end(&mut self, ending: Ending, now: DateTime<Utc>) -> Result<(), LaunchEnded> {
        if let LaunchState::Ended { .. } = self.state {
            return Err(LaunchEnded(self.id));
        }
        self.state = LaunchState::Ended { at: now, ending };
        Ok(())
    }

    /// Record that the launcher started the client, after its standards check and the client's
    /// own start. Marking it again keeps the first time.
    pub fn mark_client_started(&mut self, now: DateTime<Utc>) -> Result<(), LaunchEnded> {
        if let LaunchState::Ended { .. } = self.state {
            return Err(LaunchEnded(self.id));
        }
        self.client_started_at.get_or_insert(now);
        Ok(())
    }

    /// Record that a later launch took over this launch's session; its tab no longer holds it.
    pub fn detach(&mut self) {
        match self.state {
            LaunchState::Open => self.state = LaunchState::Detached,
            LaunchState::Closing { ref mut open, .. } => *open = false,
            LaunchState::Detached | LaunchState::Ended { .. } => {}
        }
    }

    /// Whether `request` repeats this launch: the same wrapper and host, binding `session`.
    pub fn is_repeated_by(&self, request: &Launch, session: Option<Handle>) -> bool {
        self.wrapper == request.wrapper
            && self.placement.host == request.placement.host
            && self.session == session
    }

    /// The id the launcher chose before any native session id was known.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// Where the launch runs.
    pub fn placement(&self) -> &Placement {
        &self.placement
    }

    /// The process that owns the tab.
    pub fn wrapper(&self) -> Wrapper {
        self.wrapper
    }

    /// When the launcher recorded the launch.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    /// The native session bound to the launch, once known.
    pub fn session(&self) -> Option<Handle> {
        self.session
    }

    /// The recorded lifecycle.
    pub fn state(&self) -> &LaunchState {
        &self.state
    }

    /// The branch its folder held when it bound: `None` before then, or when the folder was no
    /// checkout or its `HEAD` was detached.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// When the launcher marked the client started: `None` until its standards check and the
    /// client's own start have passed, and for a launch from before the mark was recorded.
    pub fn client_started_at(&self) -> Option<DateTime<Utc>> {
        self.client_started_at
    }

    /// Whether the launch's client counts as started: unless it ended `not-started`. A launch
    /// from before TJ marked the start has no mark, and one lost in a crash has no ending
    /// either, so neither says it never started.
    pub fn did_start(&self) -> bool {
        !self.never_started()
    }

    /// Whether the launch ended before its client started, as `tj recover --resume` ends one
    /// that fails to start.
    pub fn never_started(&self) -> bool {
        matches!(
            self.state,
            LaunchState::Ended {
                ending: Ending::Recorded(Cause::NotStarted),
                ..
            }
        )
    }

    /// Whether the launch was still unended when TJ began recording endings, so its old launcher
    /// ends it.
    pub fn is_cutover(&self) -> bool {
        self.cutover
    }

    /// What this launch makes its session's tab, or `None` for a client that never started,
    /// whose launch leaves the tab to the launch before it. An unended launch whose wrapper is
    /// gone is [`Stop::Lost`], derived at each read and never stored, so a wrong read is put
    /// right by the next one.
    pub fn tab(&self, processes: &impl Processes) -> Result<Option<Tab>, ProcessTableError> {
        Ok(match &self.state {
            LaunchState::Ended { ending, .. } => ending.tab(self.cutover),
            _ if self.wrapper.is_running(processes)? => Some(Tab::Open),
            _ => Some(Tab::Stopped(Stop::Lost)),
        })
    }
}

/// One guarded takeover of a session from one launch to the next.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Resume {
    /// The session that moved.
    pub session: Handle,
    /// The launch that held it.
    pub source: TypedUuid<Launch>,
    /// The launch that took it over.
    pub destination: TypedUuid<Launch>,
}

/// The session has already ended.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("session {0} has already ended")]
pub struct AlreadyEnded(pub Handle);

/// A new launch cannot take over the session.
#[derive(Debug, Error)]
pub enum TakeOverError {
    /// The launch runs another host.
    #[error("launch {launch} runs {actual}, not {expected}", actual = .actual.as_str(), expected = .expected.as_str())]
    Host {
        /// The launch.
        launch: TypedUuid<Launch>,
        /// The session's host.
        expected: Host,
        /// The launch's host.
        actual: Host,
    },
    /// A closing session must finish closing first.
    #[error("session {0} is closing")]
    Closing(Handle),
    /// The previous TJ terminal for this session is still running.
    #[error(
        "session {session} is already open in TJ process {pid}; if you just closed its tab, try \
         again in a few seconds"
    )]
    Busy {
        /// The session.
        session: Handle,
        /// The running wrapper's PID.
        pid: u32,
    },
    /// Whether the previous wrapper still runs is unknown.
    #[error("cannot tell whether session {0} is still open in TJ")]
    Liveness(Handle, #[source] ProcessTableError),
}

/// A launch cannot adopt the session it started.
#[derive(Debug, Error)]
pub enum AdoptError {
    /// Another launch already owns the session; adopting never moves it.
    #[error("session {session} is already bound to launch {owner}")]
    Owned {
        /// The session.
        session: Handle,
        /// The launch that owns it.
        owner: TypedUuid<Launch>,
    },
    /// The launch cannot take the session over.
    #[error(transparent)]
    TakeOver(#[from] TakeOverError),
}

/// A saved session links the same tracker item more than once.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("tracker item {0} is linked more than once")]
pub struct LinkedTwice(pub Reference);

/// Whether a session's work is finished, as the store records it. Only the store's upgrade and
/// its stored values set it: nothing in TJ yet records a session's work, or its outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Work {
    /// Recorded before TJ recorded work, and ended before then: never reopened by itself.
    Unknown,
    /// Recorded since, with no work of its own.
    Untracked,
    /// It has work of its own, and no outcome holds.
    Unfinished,
    /// An outcome holds.
    Finished,
}

impl Work {
    /// A recorded name, or `None` for a name this build doesn't know.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "unknown" => Self::Unknown,
            "untracked" => Self::Untracked,
            "unfinished" => Self::Unfinished,
            "finished" => Self::Finished,
            _ => return None,
        })
    }

    /// The name the store records it by.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Untracked => "untracked",
            Self::Unfinished => "unfinished",
            Self::Finished => "finished",
        }
    }
}

/// Which sessions a form of `tj recover` reopens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Recovery {
    /// Every session whose tab stopped while open, except one with finished or unknown work.
    Open,
}

impl Recovery {
    /// Whether this form can reopen `session` at all, by what doesn't depend on its launches: a
    /// top-level session whose work is neither finished nor unknown.
    pub fn admits(self, session: &Session) -> bool {
        let Self::Open = self;
        session.parent.is_none() && matches!(session.work, Work::Untracked | Work::Unfinished)
    }
}

/// A session's saved values, unchecked until [`Session::restore`] rebuilds the session from them.
pub(crate) struct Saved {
    pub(crate) handle: Handle,
    pub(crate) cwd: PathBuf,
    pub(crate) worktree: Option<PathBuf>,
    pub(crate) terminal: Option<Terminal>,
    pub(crate) wrapper: Option<Wrapper>,
    pub(crate) title: Option<Title>,
    pub(crate) parent: Option<Handle>,
    pub(crate) launch: Option<TypedUuid<Launch>>,
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) state: State,
    pub(crate) work: Work,
    pub(crate) links: Vec<Link>,
}

/// A native conversation, where it last ran under TJ, and the tracker items it is linked to.
#[derive(Debug, Clone)]
pub struct Session {
    handle: Handle,
    cwd: PathBuf,
    worktree: Option<PathBuf>,
    terminal: Option<Terminal>,
    wrapper: Option<Wrapper>,
    title: Option<Title>,
    parent: Option<Handle>,
    launch: Option<TypedUuid<Launch>>,
    started_at: DateTime<Utc>,
    state: State,
    work: Work,
    links: Vec<Link>,
}

impl Session {
    /// Record a conversation first opened by `launch`, linking the launch's item as owner.
    pub fn begin(handle: Handle, launch: &Launch, now: DateTime<Utc>) -> Self {
        let mut session = Self {
            handle,
            cwd: launch.placement.cwd.clone(),
            worktree: launch.placement.worktree.clone(),
            terminal: launch.placement.terminal.clone(),
            wrapper: Some(launch.wrapper),
            title: launch.placement.title.clone(),
            parent: launch.placement.parent,
            launch: Some(launch.id),
            started_at: now,
            state: State::Active,
            work: Work::Untracked,
            links: Vec::new(),
        };
        if let Some(item) = &launch.placement.item {
            session.link_if_absent(item.clone(), Role::owner(), now);
        }
        session
    }

    /// Record a conversation its host saved outside TJ, so it can be linked before any launch.
    pub fn discover(handle: Handle, cwd: PathBuf, now: DateTime<Utc>) -> Self {
        Self {
            handle,
            cwd,
            worktree: None,
            terminal: None,
            wrapper: None,
            title: None,
            parent: None,
            launch: None,
            started_at: now,
            state: State::Active,
            work: Work::Untracked,
            links: Vec::new(),
        }
    }

    /// Record a conversation that `launch` started but whose id was known only afterwards, as
    /// for a new Codex thread. It ends with the launch if the launch already ended.
    pub fn started_by(handle: Handle, launch: &Launch) -> Self {
        let mut session = Self::begin(handle, launch, launch.created_at);
        session.end_with(launch);
        session
    }

    /// Rebuild a saved session. Each item may be linked once, as [`Session::link`] keeps it.
    pub(crate) fn restore(saved: Saved) -> Result<Self, LinkedTwice> {
        let mut session = Self {
            handle: saved.handle,
            cwd: saved.cwd,
            worktree: saved.worktree,
            terminal: saved.terminal,
            wrapper: saved.wrapper,
            title: saved.title,
            parent: saved.parent,
            launch: saved.launch,
            started_at: saved.started_at,
            state: saved.state,
            work: saved.work,
            links: Vec::with_capacity(saved.links.len()),
        };
        for link in saved.links {
            let item = link.item.clone();
            if !session.link_if_absent(link.item, link.role, link.linked_at) {
                return Err(LinkedTwice(item));
            }
        }
        Ok(session)
    }

    /// Whether `launch` already owns this session with the same wrapper: an exact retry.
    pub fn is_bound_to(&self, launch: &Launch) -> bool {
        self.launch.as_ref() == Some(&launch.id)
            && self.wrapper == Some(launch.wrapper)
            && launch.session == Some(self.handle)
    }

    /// Move the conversation into a new TJ launch after its previous wrapper stopped.
    ///
    /// The session adopts the launch's location, terminal, wrapper, title (when set) and parent,
    /// becomes active again and keeps its start time and links. Returns the receipt naming the
    /// previous launch, which the caller marks detached in the same transaction.
    pub fn take_over(
        &mut self,
        launch: &Launch,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Option<Resume>, TakeOverError> {
        if launch.placement.host != self.handle.host {
            return Err(TakeOverError::Host {
                launch: launch.id,
                expected: self.handle.host,
                actual: launch.placement.host,
            });
        }
        if let State::Closing { .. } = self.state {
            return Err(TakeOverError::Closing(self.handle));
        }
        // An ended session's wrapper saw its native process exit; only an active one can be busy.
        if let Some(previous) = self.wrapper
            && self.state == State::Active
            && self.launch.as_ref() != Some(&launch.id)
            && previous
                .is_running(processes)
                .map_err(|e| TakeOverError::Liveness(self.handle, e))?
        {
            return Err(TakeOverError::Busy {
                session: self.handle,
                pid: previous.pid,
            });
        }
        let source = self.launch.replace(launch.id);
        self.cwd.clone_from(&launch.placement.cwd);
        self.worktree.clone_from(&launch.placement.worktree);
        self.terminal.clone_from(&launch.placement.terminal);
        self.wrapper = Some(launch.wrapper);
        if launch.placement.title.is_some() {
            self.title.clone_from(&launch.placement.title);
        }
        self.parent = launch.placement.parent;
        self.state = State::Active;
        self.resumed();
        if let Some(item) = &launch.placement.item {
            self.link_if_absent(item.clone(), Role::owner(), now);
        }
        Ok(source.map(|source| Resume {
            session: self.handle,
            source,
            destination: launch.id,
        }))
    }

    /// A launch bound to the session: work recorded before TJ recorded work, which is never
    /// reopened by itself, is tracked from now on, as a resume is the first thing to record of
    /// it. Work of any other kind stays as it is.
    pub fn resumed(&mut self) {
        if self.work == Work::Unknown {
            self.work = Work::Untracked;
        }
    }

    /// Move a conversation recorded without a launch, such as one found outside TJ, into the
    /// launch that started it. A session another launch owns is never moved.
    pub fn adopt(&mut self, launch: &Launch, processes: &impl Processes) -> Result<(), AdoptError> {
        if let Some(owner) = &self.launch {
            return Err(AdoptError::Owned {
                session: self.handle,
                owner: *owner,
            });
        }
        self.take_over(launch, processes, launch.created_at)?;
        self.end_with(launch);
        Ok(())
    }

    /// Link a tracker item, or change the role of an existing link.
    pub fn link(&mut self, item: Reference, role: Role, now: DateTime<Utc>) {
        match self.links.iter_mut().find(|link| link.item == item) {
            Some(link) => link.role = role,
            None => self.links.push(Link {
                item,
                role,
                linked_at: now,
            }),
        }
    }

    /// Link a tracker item unless it is already linked, keeping an existing link's role.
    /// Returns whether a link was added.
    pub fn link_if_absent(
        &mut self,
        item: Reference,
        role: Role,
        linked_at: DateTime<Utc>,
    ) -> bool {
        if self.links.iter().any(|link| link.item == item) {
            return false;
        }
        self.links.push(Link {
            item,
            role,
            linked_at,
        });
        true
    }

    /// Record that the session stopped.
    pub fn end(&mut self, ending: Ending, now: DateTime<Utc>) -> Result<(), AlreadyEnded> {
        if let State::Ended { .. } = self.state {
            return Err(AlreadyEnded(self.handle));
        }
        self.state = State::Ended { at: now, ending };
        Ok(())
    }

    /// End the session with `launch` when that launch still owns it and has ended. Returns
    /// whether the session ended now.
    pub fn end_with(&mut self, launch: &Launch) -> bool {
        let LaunchState::Ended { at, ending } = &launch.state else {
            return false;
        };
        if self.launch.as_ref() != Some(&launch.id) || matches!(self.state, State::Ended { .. }) {
            return false;
        }
        self.state = State::Ended {
            at: *at,
            ending: ending.clone(),
        };
        true
    }

    /// Whether this session's last TJ terminal stopped without recording its end, as after the
    /// computer shut down: `launch`, its recorded launch, still holds the tab, but the session's
    /// wrapper no longer runs.
    pub fn is_interrupted(
        &self,
        launch: &Launch,
        processes: &impl Processes,
    ) -> Result<bool, ProcessTableError> {
        let Some(wrapper) = self.wrapper else {
            return Ok(false);
        };
        if self.launch.as_ref() != Some(&launch.id) || launch.state != LaunchState::Open {
            return Ok(false);
        }
        Ok(!wrapper.is_running(processes)?)
    }

    /// The native conversation.
    pub fn id(&self) -> Handle {
        self.handle
    }

    /// Where the session last ran under TJ.
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// The Git worktree root containing `cwd`, if recorded.
    pub fn worktree(&self) -> Option<&Path> {
        self.worktree.as_deref()
    }

    /// The folder the session ran in as a checkout: its worktree root where one is recorded, and
    /// otherwise its directory.
    pub fn root(&self) -> &Path {
        self.worktree().unwrap_or_else(|| self.cwd())
    }

    /// The terminal tab.
    pub fn terminal(&self) -> Option<&Terminal> {
        self.terminal.as_ref()
    }

    /// The TJ process that last owned the session.
    pub fn wrapper(&self) -> Option<Wrapper> {
        self.wrapper
    }

    /// The tab title.
    pub fn title(&self) -> Option<&Title> {
        self.title.as_ref()
    }

    /// The session that started this one.
    pub fn parent(&self) -> Option<Handle> {
        self.parent
    }

    /// The launch that currently owns the session.
    pub fn launch(&self) -> Option<TypedUuid<Launch>> {
        self.launch
    }

    /// When TJ first recorded the session.
    pub fn started_at(&self) -> DateTime<Utc> {
        self.started_at
    }

    /// The recorded lifecycle.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Linked tracker items, oldest first.
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// Whether the session's work is finished.
    pub fn work(&self) -> Work {
        self.work
    }

    /// The session's tab, from `launches`, the launches that bound it, newest first: the first
    /// launch that started decides, because a launch whose client never started leaves the tab
    /// to the one before it. `None` when no launch started.
    pub fn tab(
        &self,
        launches: &[Launch],
        processes: &impl Processes,
    ) -> Result<Option<Tab>, ProcessTableError> {
        for launch in launches {
            if let Some(tab) = launch.tab(processes)? {
                return Ok(Some(tab));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use ending::Closer;
    use newtype_uuid::GenericUuid;
    use std::collections::HashMap;

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 8, 12, 0, second).unwrap()
    }

    struct Table(HashMap<u32, DateTime<Utc>>);

    impl Processes for Table {
        fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(self.0.get(&pid).copied())
        }
    }

    fn handle() -> Handle {
        Handle::parse("claude:019a0000-0000-7000-8000-000000000001").unwrap()
    }

    fn item(id: &str) -> Reference {
        Reference::new("github", "github.com/a/b", id).unwrap()
    }

    /// The launch id a test calls `label`.
    fn launch_id(label: &str) -> TypedUuid<Launch> {
        TypedUuid::from_untyped_uuid(Uuid::new_v5(&Uuid::NAMESPACE_OID, label.as_bytes()))
    }

    fn launch(id: &str, pid: u32, item_id: Option<&str>) -> Launch {
        Launch::start(
            launch_id(id),
            Placement {
                host: Host::Claude,
                cwd: format!("/work/{id}").into(),
                worktree: None,
                terminal: None,
                title: Some(Title::parse(id).unwrap()),
                item: item_id.map(item),
                parent: None,
            },
            Wrapper::new(pid, at(0), None),
            at(0),
        )
    }

    #[test]
    fn handle_requires_a_supported_host_and_a_uuid() {
        let parsed = handle();
        assert_eq!(parsed.host(), Host::Claude);
        assert_eq!(
            parsed.to_string(),
            "claude:019a0000-0000-7000-8000-000000000001"
        );
        assert!(Handle::parse("claude").is_err());
        assert!(Handle::parse("claude:abc").is_err());
        assert!(Handle::parse("gemini:019a0000-0000-7000-8000-000000000001").is_err());
    }

    #[test]
    fn a_tab_is_decided_by_the_newest_launch_that_started() {
        let session = Session::begin(handle(), &launch("a", 1, None), at(0));
        let mut hung_up = launch("a", 1, None);
        hung_up.end(Ending::Recorded(Cause::HungUp), at(1)).unwrap();
        let mut never_started = launch("b", 2, None);
        never_started
            .end(Ending::Recorded(Cause::NotStarted), at(2))
            .unwrap();
        let none = Table(HashMap::new());
        assert_eq!(
            session
                .tab(&[never_started.clone(), hung_up], &none)
                .unwrap(),
            Some(Tab::Stopped(Stop::HungUp))
        );
        assert_eq!(session.tab(&[never_started], &none).unwrap(), None);
        assert_eq!(session.tab(&[], &none).unwrap(), None);
    }

    #[test]
    fn a_running_launch_is_open_and_one_whose_process_is_gone_is_lost() {
        let session = Session::begin(handle(), &launch("a", 7, None), at(0));
        let running = Table(HashMap::from([(7, at(0))]));
        let gone = Table(HashMap::new());
        let launches = [launch("a", 7, None)];
        assert_eq!(session.tab(&launches, &running).unwrap(), Some(Tab::Open));
        assert_eq!(
            session.tab(&launches, &gone).unwrap(),
            Some(Tab::Stopped(Stop::Lost))
        );
    }

    #[test]
    fn open_admits_top_level_sessions_whose_work_is_neither_finished_nor_unknown() {
        let saved = |work, parent| Saved {
            handle: handle(),
            cwd: "/work".into(),
            worktree: None,
            terminal: None,
            wrapper: None,
            title: None,
            parent,
            launch: None,
            started_at: at(0),
            state: State::Active,
            work,
            links: Vec::new(),
        };
        let admitted =
            |work, parent| Recovery::Open.admits(&Session::restore(saved(work, parent)).unwrap());
        assert!(admitted(Work::Untracked, None));
        assert!(admitted(Work::Unfinished, None));
        assert!(!admitted(Work::Finished, None));
        assert!(!admitted(Work::Unknown, None));
        let parent = Handle::parse("claude:019a0000-0000-7000-8000-000000000002").unwrap();
        assert!(!admitted(Work::Untracked, Some(parent)));
        assert_eq!(Work::named("unfinished"), Some(Work::Unfinished));
        assert_eq!(Work::named("done"), None);
    }

    #[test]
    fn relinking_an_item_updates_its_role_only() {
        let mut session = Session::begin(handle(), &launch("a", 1, None), at(0));
        session.link(item("1"), Role::parse("owner").unwrap(), at(1));
        session.link(item("1"), Role::parse("reviewer").unwrap(), at(2));
        assert_eq!(session.links().len(), 1);
        assert_eq!(session.links()[0].role().as_str(), "reviewer");
        assert_eq!(session.links()[0].linked_at(), at(1));
    }

    #[test]
    fn linking_if_absent_keeps_an_existing_role() {
        let mut session = Session::discover(handle(), "/work".into(), at(0));
        assert!(session.link_if_absent(item("1"), Role::parse("reviewer").unwrap(), at(1)));
        assert!(!session.link_if_absent(item("1"), Role::owner(), at(2)));
        assert_eq!(session.links()[0].role().as_str(), "reviewer");
    }

    #[test]
    fn a_running_previous_wrapper_refuses_a_second_launch() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        let processes = Table(HashMap::from([(7, at(1))]));
        let error = session
            .take_over(&launch("b", 8, None), &processes, at(2))
            .unwrap_err();
        assert!(matches!(error, TakeOverError::Busy { pid: 7, .. }));
        assert_eq!(session.launch().unwrap(), launch_id("a"));
    }

    #[test]
    fn a_cleanly_ended_session_can_reopen_from_a_still_running_wrapper() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        session
            .end(Ending::Unrecorded("closed".to_owned()), at(1))
            .unwrap();
        let running = Table(HashMap::from([(7, at(0))]));
        assert!(
            session
                .take_over(&launch("b", 7, None), &running, at(2))
                .is_ok()
        );
        assert_eq!(session.state(), &State::Active);
    }

    #[test]
    fn a_reused_pid_or_stopped_wrapper_allows_takeover_and_keeps_links() {
        let mut session = Session::begin(handle(), &launch("a", 7, Some("1")), at(0));
        session
            .end(Ending::Unrecorded("closed".to_owned()), at(1))
            .unwrap();
        let reused = Table(HashMap::from([(7, at(30))]));
        let resume = session
            .take_over(&launch("b", 8, Some("2")), &reused, at(40))
            .unwrap()
            .unwrap();
        assert_eq!(resume.source, launch_id("a"));
        assert_eq!(resume.destination, launch_id("b"));
        assert_eq!(resume.session, handle());
        assert_eq!(session.state(), &State::Active);
        assert_eq!(session.cwd(), Path::new("/work/b"));
        assert_eq!(session.started_at(), at(0));
        let linked: Vec<_> = session
            .links()
            .iter()
            .map(|l| l.item().to_string())
            .collect();
        assert_eq!(
            linked,
            ["github:github.com/a/b:1", "github:github.com/a/b:2"]
        );
    }

    #[test]
    fn a_session_found_outside_tj_is_taken_over_without_a_receipt() {
        let mut session = Session::discover(handle(), "/native".into(), at(0));
        let none = Table(HashMap::new());
        let resume = session
            .take_over(&launch("a", 7, None), &none, at(1))
            .unwrap();
        assert!(resume.is_none());
        assert_eq!(session.launch().unwrap(), launch_id("a"));
        assert_eq!(session.cwd(), Path::new("/work/a"));
    }

    #[test]
    fn a_closing_session_or_another_host_cannot_be_taken_over() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        session.state = State::Closing {
            requested_at: at(1),
        };
        let none = Table(HashMap::new());
        assert!(matches!(
            session.take_over(&launch("b", 8, None), &none, at(2)),
            Err(TakeOverError::Closing(_))
        ));
        session.state = State::Active;
        let mut codex = launch("c", 9, None);
        codex.placement.host = Host::Codex;
        assert!(matches!(
            session.take_over(&codex, &none, at(2)),
            Err(TakeOverError::Host { .. })
        ));
    }

    struct Unreadable;

    impl Processes for Unreadable {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Err(ProcessTableError(Box::new(std::io::Error::other("denied"))))
        }
    }

    #[test]
    fn unknown_liveness_never_counts_as_stopped() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        assert!(matches!(
            session.take_over(&launch("b", 8, None), &Unreadable, at(2)),
            Err(TakeOverError::Liveness(..))
        ));
        assert_eq!(session.launch().unwrap(), launch_id("a"));
        assert!(
            session
                .is_interrupted(&launch("a", 7, None), &Unreadable)
                .is_err()
        );
    }

    #[test]
    fn a_launch_keeps_the_first_time_its_client_started_and_refuses_one_after_its_end() {
        let mut started = launch("a", 7, None);
        assert_eq!(started.client_started_at(), None);
        started.mark_client_started(at(1)).unwrap();
        started.mark_client_started(at(5)).unwrap();
        assert_eq!(started.client_started_at(), Some(at(1)));
        started.end(Ending::Recorded(Cause::Quit), at(6)).unwrap();
        assert_eq!(
            started.mark_client_started(at(7)),
            Err(LaunchEnded(launch_id("a")))
        );
        assert_eq!(started.client_started_at(), Some(at(1)));
    }

    #[test]
    fn detaching_a_closing_launch_clears_only_its_open_marker() {
        let base = launch("a", 7, None);
        let mut closing = Launch::restore(SavedLaunch {
            id: base.id(),
            placement: base.placement().clone(),
            wrapper: base.wrapper(),
            created_at: base.created_at(),
            bound: None,
            state: LaunchState::Closing {
                requested_at: at(1),
                open: true,
            },
            cutover: false,
            client_started_at: None,
        })
        .unwrap();
        assert!(closing.state().is_open());
        closing.detach();
        assert_eq!(
            closing.state(),
            &LaunchState::Closing {
                requested_at: at(1),
                open: false
            }
        );
        assert!(!closing.state().is_open());
    }

    #[test]
    fn a_launch_binds_one_session_of_its_own_host() {
        let mut started = launch("a", 7, None);
        started.bind(handle(), Some("main".to_owned())).unwrap();
        started.bind(handle(), Some("later".to_owned())).unwrap();
        assert_eq!(started.branch(), Some("main"));
        let other = Handle::parse("claude:019a0000-0000-7000-8000-000000000002").unwrap();
        assert!(matches!(
            started.bind(other, None),
            Err(BindError::Bound { bound, .. }) if bound == handle()
        ));
        let codex = Handle::parse("codex:019a0000-0000-7000-8000-000000000003").unwrap();
        assert!(matches!(
            launch("b", 8, None).bind(codex, None),
            Err(BindError::Host { .. })
        ));
    }

    #[test]
    fn only_an_open_launch_with_a_stopped_wrapper_is_interrupted() {
        let stopped = Table(HashMap::new());
        let running = Table(HashMap::from([(7, at(0))]));
        let mut open = launch("a", 7, None);
        let session = Session::begin(handle(), &open, at(0));
        assert!(session.is_interrupted(&open, &stopped).unwrap());
        assert!(!session.is_interrupted(&open, &running).unwrap());
        assert!(
            !session
                .is_interrupted(&launch("c", 9, None), &stopped)
                .unwrap(),
            "only the session's recorded launch counts"
        );
        open.detach();
        assert_eq!(open.state(), &LaunchState::Detached);
        assert!(!session.is_interrupted(&open, &stopped).unwrap());
        let mut ended = launch("b", 8, None);
        let owned = Session::begin(handle(), &ended, at(0));
        ended
            .end(Ending::Unrecorded("closed".to_owned()), at(1))
            .unwrap();
        ended.detach();
        assert!(matches!(ended.state(), LaunchState::Ended { .. }));
        assert!(!owned.is_interrupted(&ended, &stopped).unwrap());
        assert!(
            ended
                .end(Ending::Unrecorded("closed".to_owned()), at(2))
                .is_err()
        );
    }

    #[test]
    fn adopting_never_moves_a_session_another_launch_owns() {
        let none = Table(HashMap::new());
        let mut owned = Session::begin(handle(), &launch("a", 7, None), at(0));
        assert!(matches!(
            owned.adopt(&launch("b", 8, None), &none),
            Err(AdoptError::Owned { owner, .. }) if owner == launch_id("a")
        ));
        let mut found = Session::discover(handle(), "/native".into(), at(0));
        let mut ended = launch("b", 8, None);
        ended
            .end(Ending::Unrecorded("closed".to_owned()), at(5))
            .unwrap();
        found.adopt(&ended, &none).unwrap();
        assert_eq!(found.launch().unwrap(), launch_id("b"));
        assert!(matches!(found.state(), State::Ended { at: when, .. } if *when == at(5)));
    }

    #[test]
    fn a_session_ends_only_with_the_launch_that_owns_it() {
        let mut first = launch("a", 7, None);
        let mut session = Session::started_by(handle(), &first);
        assert_eq!(session.state(), &State::Active);
        let mut other = launch("b", 8, None);
        other
            .end(Ending::Unrecorded("closed".to_owned()), at(1))
            .unwrap();
        assert!(!session.end_with(&other));
        first
            .end(Ending::Unrecorded("closed".to_owned()), at(2))
            .unwrap();
        assert!(session.end_with(&first));
        assert!(!session.end_with(&first));
    }

    #[test]
    fn titles_need_visible_text_and_launch_ids_a_uuid() {
        assert!(Title::parse("  ").is_err());
        assert!("one".parse::<TypedUuid<Launch>>().is_err());
        assert!("".parse::<TypedUuid<Launch>>().is_err());
    }

    /// A process table that also reports each process's boot, as Linux's does.
    struct Booted(HashMap<u32, (DateTime<Utc>, Boot)>);

    impl Processes for Booted {
        fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(self.0.get(&pid).map(|(started, _)| *started))
        }

        fn boot(&self, pid: u32) -> Result<Option<Boot>, ProcessTableError> {
            Ok(self.0.get(&pid).map(|(_, boot)| *boot))
        }
    }

    fn boot(ticks: u64) -> Boot {
        Boot::new(Uuid::from_u128(1), ticks)
    }

    #[test]
    fn a_recorded_boot_survives_a_clock_step_and_tells_a_reused_pid_apart() {
        let wrapper = Wrapper::new(7, at(0), Some(boot(100)));
        let stepped = Booted(HashMap::from([(
            7,
            (at(0) + TimeDelta::hours(1), boot(100)),
        )]));
        assert!(wrapper.is_running(&stepped).unwrap());
        let reused = Booted(HashMap::from([(7, (at(0), boot(900)))]));
        assert!(!wrapper.is_running(&reused).unwrap());
        let rebooted = Booted(HashMap::from([(
            7,
            (at(0), Boot::new(Uuid::from_u128(2), 100)),
        )]));
        assert!(!wrapper.is_running(&rebooted).unwrap());
    }

    #[test]
    fn a_wrapper_recorded_before_boots_gains_its_boot_only_if_it_still_runs() {
        let legacy = Wrapper::new(7, at(0), None);
        let running = Booted(HashMap::from([(7, (at(1), boot(100)))]));
        assert_eq!(
            legacy.identified(&running).unwrap().unwrap().boot(),
            Some(boot(100))
        );
        let reused = Booted(HashMap::from([(
            7,
            (at(0) + TimeDelta::minutes(5), boot(900)),
        )]));
        assert!(legacy.identified(&reused).unwrap().is_none());
        assert!(
            legacy
                .identified(&Booted(HashMap::new()))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_unended_launch_is_open_while_its_wrapper_runs_and_lost_after() {
        let open = launch("a", 7, None);
        let running = Table(HashMap::from([(7, at(0))]));
        assert_eq!(open.tab(&running).unwrap(), Some(Tab::Open));
        let gone = Table(HashMap::new());
        assert_eq!(open.tab(&gone).unwrap(), Some(Tab::Stopped(Stop::Lost)));
        assert!(open.tab(&Unreadable).is_err());
        let mut ended = launch("b", 7, None);
        ended.end(Ending::Recorded(Cause::Quit), at(1)).unwrap();
        assert_eq!(ended.tab(&running).unwrap(), Some(Tab::Closed(Closer::You)));
    }

    #[test]
    fn a_cutover_launch_ended_closed_stopped_while_open() {
        let base = launch("a", 7, None);
        let restore = |cutover| {
            Launch::restore(SavedLaunch {
                id: base.id(),
                placement: base.placement().clone(),
                wrapper: base.wrapper(),
                created_at: base.created_at(),
                bound: None,
                state: LaunchState::Ended {
                    at: at(1),
                    ending: Ending::read("closed"),
                },
                cutover,
                client_started_at: None,
            })
            .unwrap()
        };
        let none = Table(HashMap::new());
        assert_eq!(
            restore(true).tab(&none).unwrap(),
            Some(Tab::Stopped(Stop::Cutover))
        );
        assert_eq!(restore(false).tab(&none).unwrap(), Some(Tab::Unknown));
    }
}
