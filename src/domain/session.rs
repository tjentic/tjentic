//! Tracks a conversation's identity, host, ownership and state across launches and resumes.

/// A copy of a conversation, made for one task.
pub mod fork;
/// The operating-system boundary the session area needs.
pub mod ports;
pub mod restart;
pub mod service;
/// What a conversation's turns used, as its client counts it.
pub mod spent;

use std::{
    ffi::OsString,
    fmt,
    path::{Component, Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;
use uuid::Uuid;

use super::{
    client::{self, Client},
    lane,
    note::Briefing,
    plugin::{Identity, Managed, replica::Replica},
    slug::{self, Slug},
    standards::{Skills, coverage::Listed},
    tracker::Reference,
};
use ports::{ProcessTableError, Processes};

/// A native conversation: `client:uuid`, where the client assigned the UUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handle {
    client: Client,
    native_id: Uuid,
}

/// The text is not `client:uuid` for a client TJ drives.
#[derive(Debug, Error)]
pub enum HandleError {
    /// The text has no `client:` prefix.
    #[error("`{0}` is not `client:session-id`")]
    Shape(String),
    /// The client is not Claude or Codex.
    #[error(transparent)]
    Client(#[from] client::ParseError),
    /// The native id is not a UUID.
    #[error("`{0}` is not a native session UUID")]
    Id(String),
}

impl Handle {
    /// Identify one native conversation.
    pub fn new(client: Client, native_id: Uuid) -> Self {
        Self { client, native_id }
    }

    /// Parse `client:uuid`.
    pub fn parse(text: &str) -> Result<Self, HandleError> {
        let (client, id) = text
            .split_once(':')
            .ok_or_else(|| HandleError::Shape(text.to_owned()))?;
        let client = Client::parse(client)?;
        let native_id = Uuid::parse_str(id).map_err(|_| HandleError::Id(id.to_owned()))?;
        Ok(Self { client, native_id })
    }

    /// The client that owns the conversation.
    pub fn client(self) -> Client {
        self.client
    }

    /// The client's conversation UUID.
    pub fn native_id(self) -> Uuid {
        self.native_id
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.client.as_str(), self.native_id)
    }
}

/// A title by which people address a session.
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

    /// The role of a session whose item another session now owns.
    pub fn former_owner() -> Self {
        Self(Slug::parse("former-owner").expect("former-owner is a valid role"))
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

/// Why a session or launch ended, such as `closed` or `not-started`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EndReason(Slug);

impl EndReason {
    /// An app stopped its agent without declaring the conversation closed.
    pub fn relay_stopped() -> Self {
        Self::parse("relay-stopped").expect("the relay stop reason is a valid slug")
    }

    /// The client never opened.
    pub fn not_started() -> Self {
        Self::parse("not-started").expect("the reason is a valid slug")
    }

    /// Accept any lowercase reason.
    pub fn parse(text: &str) -> Result<Self, slug::ParseError> {
        Slug::parse(text).map(Self)
    }

    /// Borrow the reason.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// The host of a session, such as a terminal tab or an app thread.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Host {
    kind: Slug,
    id: Option<String>,
}

impl Host {
    /// A host kind such as `kitty` or `t3` and an optional tab, pane or thread ID.
    pub fn new(kind: &str, id: Option<&str>) -> Result<Self, slug::ParseError> {
        Ok(Self {
            kind: Slug::parse(kind)?,
            id: id.map(str::to_owned),
        })
    }

    /// The host kind.
    pub fn kind(&self) -> &str {
        self.kind.as_str()
    }

    /// The tab, pane or app thread ID.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
}

/// Recorded start times are compared at this precision, so a reused PID is not the same process.
const SAME_PROCESS: TimeDelta = TimeDelta::seconds(2);

/// The TJ process responsible for a launch, identified by PID and start time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Wrapper {
    pid: u32,
    started_at: DateTime<Utc>,
}

impl Wrapper {
    /// Identify a running process.
    pub fn new(pid: u32, started_at: DateTime<Utc>) -> Self {
        Self { pid, started_at }
    }

    /// Identify a live process from the process table.
    pub fn running(
        pid: u32,
        processes: &impl Processes,
    ) -> Result<Option<Self>, ProcessTableError> {
        Ok(processes
            .started_at(pid)?
            .map(|started_at| Self::new(pid, started_at)))
    }

    /// The process id.
    pub fn pid(self) -> u32 {
        self.pid
    }

    /// When the process started.
    pub fn started_at(self) -> DateTime<Utc> {
        self.started_at
    }

    /// Whether this exact process still runs; a reused PID with another start time does not count.
    pub fn is_running(self, processes: &impl Processes) -> Result<bool, ProcessTableError> {
        Ok(processes
            .started_at(self.pid)?
            .is_some_and(|started| (started - self.started_at).abs() <= SAME_PROCESS))
    }
}

/// A process group a session started: its leader's process ID, which is the group's, when the
/// leader started, and on Unix the session the group is in. On Windows, where the group is a
/// job, the leader is the job's first process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Group {
    leader: u32,
    started_at: DateTime<Utc>,
    session: Option<u32>,
}

/// What the process table says of a recorded group, by its leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Standing {
    /// The leader that started it still runs, so the group is this one.
    Led,
    /// The leader has gone since the machine last booted. Members may remain, and the ID still
    /// names their group, since POSIX never reuses an ID that names a process group, while a
    /// member is in the group's session; if none is, the group has emptied and the ID may name
    /// another's.
    Leaderless,
    /// The group is gone and its ID may be someone else's: a process that started at another
    /// time has the leader's ID, or the machine has booted since the leader started.
    Reused,
}

impl Group {
    /// The group led by the process `leader`, which started at `started_at`, in the Unix
    /// session `session`.
    pub fn new(leader: u32, started_at: DateTime<Utc>, session: Option<u32>) -> Self {
        Self {
            leader,
            started_at,
            session,
        }
    }

    /// The leader's process ID, which is the group's.
    pub fn leader(self) -> u32 {
        self.leader
    }

    /// When the leader started.
    pub fn started_at(self) -> DateTime<Utc> {
        self.started_at
    }

    /// The Unix session the group is in, which each of its members shares; `None` on Windows.
    pub fn session(self) -> Option<u32> {
        self.session
    }

    /// Whether this group is still there to signal, given when the process now holding the
    /// leader's ID started, or `None` when no process holds it, and when the machine last booted,
    /// if known.
    pub fn standing(
        self,
        leader_started_at: Option<DateTime<Utc>>,
        booted_at: Option<DateTime<Utc>>,
    ) -> Standing {
        if booted_at.is_some_and(|booted| self.started_at + SAME_PROCESS < booted) {
            return Standing::Reused;
        }
        match leader_started_at {
            None => Standing::Leaderless,
            Some(started) if (started - self.started_at).abs() <= SAME_PROCESS => Standing::Led,
            Some(_) => Standing::Reused,
        }
    }

    /// Whether this group's session process `owner` has died, so the group is to be ended. A
    /// session process whose ID no process holds has died. One whose ID a process that started
    /// at another time holds has died too, unless the clock was stepped, which shifts every start
    /// time the process table gives: so the group counts only where its own leader shows it is
    /// still the session's, and is otherwise kept until the ID is free.
    pub fn is_orphaned(
        self,
        owner: Wrapper,
        processes: &impl Processes,
        booted_at: Option<DateTime<Utc>>,
    ) -> Result<bool, ProcessTableError> {
        if owner.is_running(processes)? {
            return Ok(false);
        }
        if processes.started_at(owner.pid())?.is_none() {
            return Ok(true);
        }
        let leader = processes.started_at(self.leader)?;
        Ok(self.standing(leader, booted_at) == Standing::Led)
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
        /// Why it ended.
        reason: EndReason,
    },
}

/// A launch's recorded lifecycle. Whether its wrapper is alive is read from the OS, never stored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LaunchState {
    /// The launch held the session when its wrapper last reported.
    Open,
    /// The launch no longer holds the session.
    Detached,
    /// Asked to close while it held the session.
    Closing {
        /// When closing was requested.
        requested_at: DateTime<Utc>,
    },
    /// The launch no longer holds the session and has a pending close request.
    ClosingDetached {
        /// When closing was requested.
        requested_at: DateTime<Utc>,
    },
    /// The wrapper finished.
    Ended {
        /// When it ended.
        at: DateTime<Utc>,
        /// Why it ended.
        reason: EndReason,
    },
}

impl LaunchState {
    /// Whether the launch holds its session.
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open | Self::Closing { .. })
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
    /// The client for this launch.
    pub client: Client,
    /// The client's working directory.
    pub cwd: PathBuf,
    /// The Git worktree root containing `cwd`, if any.
    pub worktree: Option<PathBuf>,
    /// The terminal tab or app thread, when known.
    pub host: Option<Host>,
    /// The session title.
    pub title: Option<Title>,
    /// The tracker item the session works on, linked as owner.
    pub item: Option<Reference>,
    /// The session that started this one.
    pub parent: Option<Handle>,
    /// The conversation it opens a copy of.
    pub copy_of: Option<Handle>,
}

/// A client launch recorded before the client assigns a conversation ID.
#[derive(Debug, Clone)]
pub struct Launch {
    id: TypedUuid<Launch>,
    placement: Placement,
    wrapper: Wrapper,
    created_at: DateTime<Utc>,
    session: Option<Handle>,
    state: LaunchState,
}

/// The launch has already ended.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("launch {0} has already ended")]
pub struct LaunchEnded(pub TypedUuid<Launch>);

/// A launch cannot record this native session.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BindError {
    /// The session belongs to a different client from the one the launch started.
    #[error("launch {launch} runs {expected}, not {actual}", actual = .actual.as_str(), expected = .expected.as_str())]
    Client {
        /// The launch.
        launch: TypedUuid<Launch>,
        /// The launch's client.
        expected: Client,
        /// The session's client.
        actual: Client,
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
    /// What names the launch `id` in the conversation it opens, which tells that conversation
    /// from every other.
    pub fn label(id: TypedUuid<Self>) -> String {
        format!("TJ managed launch {id}")
    }

    /// Record a launch in the selected host.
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
        }
    }

    /// Rebuild a saved launch, binding its session with the same checks as [`Launch::bind`].
    pub(crate) fn restore(
        id: TypedUuid<Launch>,
        placement: Placement,
        wrapper: Wrapper,
        created_at: DateTime<Utc>,
        session: Option<Handle>,
        state: LaunchState,
    ) -> Result<Self, BindError> {
        let mut launch = Self {
            id,
            placement,
            wrapper,
            created_at,
            session: None,
            state,
        };
        if let Some(session) = session {
            launch.bind(session)?;
        }
        Ok(launch)
    }

    /// Record the native session this launch started. Recording the same session again is a
    /// retry and succeeds.
    pub fn bind(&mut self, session: Handle) -> Result<(), BindError> {
        if session.client() != self.placement.client {
            return Err(BindError::Client {
                launch: self.id,
                expected: self.placement.client,
                actual: session.client(),
            });
        }
        match self.session {
            Some(bound) if bound != session => Err(BindError::Bound {
                launch: self.id,
                bound,
            }),
            _ => {
                self.session = Some(session);
                Ok(())
            }
        }
    }

    /// Record that the wrapper finished.
    pub fn end(&mut self, reason: EndReason, now: DateTime<Utc>) -> Result<(), LaunchEnded> {
        if let LaunchState::Ended { .. } = self.state {
            return Err(LaunchEnded(self.id));
        }
        self.state = LaunchState::Ended { at: now, reason };
        Ok(())
    }

    /// Release the session to a later launch if this one still holds it.
    pub fn detach(&mut self) {
        self.state = match self.state {
            LaunchState::Open => LaunchState::Detached,
            LaunchState::Closing { requested_at } => LaunchState::ClosingDetached { requested_at },
            ref unchanged @ (LaunchState::Detached
            | LaunchState::ClosingDetached { .. }
            | LaunchState::Ended { .. }) => unchanged.clone(),
        };
    }

    /// Whether the request repeats the same wrapper, client and session binding.
    pub fn is_repeated_by(&self, request: &Launch, session: Option<Handle>) -> bool {
        self.wrapper == request.wrapper
            && self.placement.client == request.placement.client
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

    /// The process responsible for this launch.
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
    /// The launch runs a different client from the session's.
    #[error("launch {launch} runs {actual}, not {expected}", actual = .actual.as_str(), expected = .expected.as_str())]
    Client {
        /// The launch.
        launch: TypedUuid<Launch>,
        /// The session's client.
        expected: Client,
        /// The launch's client.
        actual: Client,
    },
    /// A closing session must finish closing first.
    #[error("session {0} is closing")]
    Closing(Handle),
    /// The previous wrapper for this session is still running.
    #[error("session {session} is already open in TJ process {pid}")]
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

/// A session's saved values, unchecked until [`Session::restore`] rebuilds the session from them.
pub(crate) struct Saved {
    pub(crate) handle: Handle,
    pub(crate) cwd: PathBuf,
    pub(crate) worktree: Option<PathBuf>,
    pub(crate) host: Option<Host>,
    pub(crate) wrapper: Option<Wrapper>,
    pub(crate) title: Option<Title>,
    pub(crate) parent: Option<Handle>,
    pub(crate) launch: Option<TypedUuid<Launch>>,
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) state: State,
    pub(crate) links: Vec<Link>,
}

/// A native conversation, where it last ran under TJ, and the tracker items it is linked to.
#[derive(Debug, Clone)]
pub struct Session {
    handle: Handle,
    cwd: PathBuf,
    worktree: Option<PathBuf>,
    host: Option<Host>,
    wrapper: Option<Wrapper>,
    title: Option<Title>,
    parent: Option<Handle>,
    launch: Option<TypedUuid<Launch>>,
    started_at: DateTime<Utc>,
    state: State,
    links: Vec<Link>,
}

impl Session {
    /// Record a conversation first opened by `launch`, linking the launch's item as owner.
    pub fn begin(handle: Handle, launch: &Launch, now: DateTime<Utc>) -> Self {
        let mut session = Self {
            handle,
            cwd: launch.placement.cwd.clone(),
            worktree: launch.placement.worktree.clone(),
            host: launch.placement.host.clone(),
            wrapper: Some(launch.wrapper),
            title: launch.placement.title.clone(),
            parent: launch.placement.parent,
            launch: Some(launch.id),
            started_at: now,
            state: State::Active,
            links: Vec::new(),
        };
        if let Some(item) = &launch.placement.item {
            session.link_if_absent(item.clone(), Role::owner(), now);
        }
        session
    }

    /// Record a conversation its client saved outside TJ, so it can be linked before any launch.
    pub fn discover(handle: Handle, cwd: PathBuf, now: DateTime<Utc>) -> Self {
        Self {
            handle,
            cwd,
            worktree: None,
            host: None,
            wrapper: None,
            title: None,
            parent: None,
            launch: None,
            started_at: now,
            state: State::Active,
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
            host: saved.host,
            wrapper: saved.wrapper,
            title: saved.title,
            parent: saved.parent,
            launch: saved.launch,
            started_at: saved.started_at,
            state: saved.state,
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
    /// The session adopts the launch's location, host, wrapper, title (when set) and parent,
    /// becomes active again and keeps its start time and links. Returns the receipt naming the
    /// previous launch, whose worktree claims the caller transfers in the same transaction.
    pub fn take_over(
        &mut self,
        launch: &Launch,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Option<Resume>, TakeOverError> {
        if launch.placement.client != self.handle.client {
            return Err(TakeOverError::Client {
                launch: launch.id,
                expected: self.handle.client,
                actual: launch.placement.client,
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
        self.host.clone_from(&launch.placement.host);
        self.wrapper = Some(launch.wrapper);
        if launch.placement.title.is_some() {
            self.title.clone_from(&launch.placement.title);
        }
        self.parent = launch.placement.parent;
        self.state = State::Active;
        if let Some(item) = &launch.placement.item {
            self.link_if_absent(item.clone(), Role::owner(), now);
        }
        Ok(source.map(|source| Resume {
            session: self.handle,
            source,
            destination: launch.id,
        }))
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

    /// The tracker items the session owns, in the order it was linked to them.
    pub fn owned(&self) -> impl Iterator<Item = &Reference> {
        self.links
            .iter()
            .filter(|link| *link.role() == Role::owner())
            .map(Link::item)
    }

    /// The tracker items the session owns or once owned, in the order it was linked to them.
    pub fn ever_owned(&self) -> impl Iterator<Item = &Reference> {
        self.links
            .iter()
            .filter(|link| [Role::owner(), Role::former_owner()].contains(link.role()))
            .map(Link::item)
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
    pub fn end(&mut self, reason: EndReason, now: DateTime<Utc>) -> Result<(), AlreadyEnded> {
        if let State::Ended { .. } = self.state {
            return Err(AlreadyEnded(self.handle));
        }
        self.state = State::Ended { at: now, reason };
        Ok(())
    }

    /// End the session with `launch` when that launch still owns it and has ended. Returns
    /// whether the session ended now.
    pub fn end_with(&mut self, launch: &Launch) -> bool {
        let LaunchState::Ended { at, reason } = &launch.state else {
            return false;
        };
        if self.launch.as_ref() != Some(&launch.id) || matches!(self.state, State::Ended { .. }) {
            return false;
        }
        self.state = State::Ended {
            at: *at,
            reason: reason.clone(),
        };
        true
    }

    /// Whether the recorded launch still holds the session after its wrapper stopped running.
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

    /// Whether this session and its exact launch may own a worktree now.
    pub fn may_claim(&self, launch: Option<&Launch>) -> bool {
        self.state == State::Active
            && self.launch == launch.map(Launch::id)
            && launch.is_none_or(|launch| {
                launch.placement.client == self.handle.client
                    && launch.session == Some(self.handle)
                    && matches!(launch.state, LaunchState::Open | LaunchState::Detached)
            })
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

    /// Follow a conversation that identifies itself in an app. A live wrapper still
    /// controls its placement. Return the ended launch whose claims now follow the session.
    pub(crate) fn resume_in_host(&mut self, cwd: &Path, host: &Host) -> Option<TypedUuid<Launch>> {
        match self.state {
            State::Closing { .. } => return None,
            // A command may run in a subfolder without moving the conversation.
            State::Active if self.host.as_ref() == Some(host) => return None,
            State::Active if self.wrapper.is_some() => {
                self.host.get_or_insert_with(|| host.clone());
                return None;
            }
            State::Active => {}
            State::Ended { .. } => {
                self.wrapper = None;
                self.state = State::Active;
            }
        }
        self.host = Some(host.clone());
        if self.cwd != cwd {
            self.cwd = cwd.to_path_buf();
            self.worktree = None;
        }
        self.launch.take()
    }

    /// Remember the host of a newly discovered conversation.
    pub(crate) fn in_host(mut self, host: Option<Host>) -> Self {
        self.host = host;
        self
    }

    /// The recorded tab or app thread.
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    /// The TJ process that last owned the session.
    pub fn wrapper(&self) -> Option<Wrapper> {
        self.wrapper
    }

    /// The session title.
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

    /// Whether the app may still hold this conversation after its relay stopped.
    pub fn detached_from_relay(&self) -> bool {
        self.host().is_some()
            && matches!(self.state(), State::Ended { reason, .. } if reason == &EndReason::relay_stopped())
    }

    /// Linked tracker items, oldest first.
    pub fn links(&self) -> &[Link] {
        &self.links
    }
}

/// A canonical absolute directory path claimed as a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClaimPath(String);

/// A claim path must be absolute UTF-8 text with no parent components.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("worktree path must be an absolute UTF-8 path without parent components")]
pub struct ClaimPathError;

impl ClaimPath {
    /// Accept an already canonical directory path.
    pub fn new(path: &Path) -> Result<Self, ClaimPathError> {
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return Err(ClaimPathError);
        }
        path.to_str()
            .map(|text| Self(text.to_owned()))
            .ok_or(ClaimPathError)
    }

    /// Borrow the stored path.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who owns a worktree: a session, under one exact launch or unmanaged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClaimOwner {
    /// The owning session.
    pub session: Handle,
    /// The launch that owns it, or `None` for unmanaged ownership.
    pub launch: Option<TypedUuid<Launch>>,
}

/// A worktree owned by one session until that owner releases it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Claim {
    path: ClaimPath,
    owner: ClaimOwner,
    claimed_at: DateTime<Utc>,
}

impl Claim {
    /// Record that `owner` now owns `path`.
    pub fn new(path: ClaimPath, owner: ClaimOwner, claimed_at: DateTime<Utc>) -> Self {
        Self {
            path,
            owner,
            claimed_at,
        }
    }

    /// The claimed directory.
    pub fn path(&self) -> &ClaimPath {
        &self.path
    }

    /// The owner.
    pub fn owner(&self) -> &ClaimOwner {
        &self.owner
    }

    /// When it was first claimed.
    pub fn claimed_at(&self) -> DateTime<Utc> {
        self.claimed_at
    }
}

/// Which conversation a launch opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Conversation {
    /// A new one, which the driver names if its client takes a name before it starts.
    New,
    /// This saved one, in its recorded folder.
    Resume(Handle),
    /// A copy of this one, with its history and permissions, which it leaves as it is.
    Fork(Handle),
}

impl Conversation {
    /// The one it is a copy of.
    pub(crate) fn original(self) -> Option<Handle> {
        match self {
            Self::Fork(original) => Some(original),
            Self::New | Self::Resume(_) => None,
        }
    }
}

/// What a launch opens a client's own screen with: the conversation, the folder it starts in,
/// and what TJ loads into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The launch it is, which a client that names its conversation itself is told, so the
    /// conversation can be bound to it.
    pub launch: TypedUuid<Launch>,
    /// The conversation it opens.
    pub conversation: Conversation,
    /// The folder the client starts in: the one `tj` started in, or on resume the session's
    /// recorded folder.
    pub folder: PathBuf,
    /// Each plugin it loads, held at its pin where this client loads it.
    pub plugins: Vec<Replica>,
    /// Which of the client's own plugins it turns off for those.
    pub managed: Managed,
    /// Whether trust in the repository covers these plugins' hooks: its default branch, or this
    /// clone, declares their marketplace.
    pub vouched: bool,
    /// The text of the selected plugins' always-on skills, which goes into TJ's instructions.
    /// Every other skill reaches the session, and its subagents, through the client's own
    /// skill list.
    pub always_on: Skills,
    /// The selected plugins' other skills. TJ's hook puts one in front of an agent before a step it
    /// covers, and gives the agent back one it opened after a compaction.
    pub listed: Vec<Listed>,
    /// Whether its repository refuses code whose lane nobody judged, for which it gets TJ's hook
    /// though no skill is listed.
    pub judges_code: bool,
    /// At most how many characters Claude's skill list spends on the selected plugins' skills,
    /// each skill's name and the most of its description Claude may list.
    pub listing: usize,
    /// The plugins of other marketplaces that the clone's personal layer selects, which TJ
    /// neither pins nor loads: each client adds their always-on skills to TJ's instructions, and
    /// what the others cover to TJ's hook, from its own install of them.
    pub personal: Vec<Identity>,
    /// The memory notes it starts with, and what the check of them found; `None` when TJ can't
    /// tell where they are.
    pub notes: Option<Briefing>,
    /// The model family and effort a delegation's lane gives it; `None` keeps the client's
    /// default.
    pub setting: Option<lane::Setting>,
    /// What TJ calls the session, if it names it.
    pub title: Option<Title>,
    /// Whether TJ also gave the session's tab that title, which the client then leaves alone.
    pub tab_named: bool,
    /// The first prompt, which the client submits as it opens, as a handoff's assignment.
    pub prompt: Option<String>,
    /// A folder of this launch's own, for files the screen reads, which TJ removes once the
    /// launch ends.
    pub scratch: PathBuf,
}

/// A client's own screen, ready to start in [`Start::folder`]: the program, its arguments and
/// what it adds to the environment. TJ removes every client's session markers before it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The client's program.
    pub program: PathBuf,
    /// Its arguments.
    pub arguments: Vec<OsString>,
    /// Variables it sets for the client, over those TJ was started with.
    pub environment: Vec<(OsString, OsString)>,
    /// The conversation it opens, when the driver named it before the start: a resumed one, or
    /// a new one whose ID the driver chose. `None` for a new one the client names itself, which
    /// is bound to the launch once known.
    pub conversation: Option<Handle>,
}

/// Who runs a command: the client and conversation whose session it runs in, if any, and the Git
/// worktree of the folder it runs from. `main` builds one, once, from the markers each client
/// sets in every process it starts, so no command reads them itself. Outside a session it has no
/// client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    client: Option<Client>,
    conversation: Option<Uuid>,
}

/// The markers don't say which one client is calling.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CallerError {
    /// Both clients' markers are set, so one client was started inside the other without TJ,
    /// which would have removed the parent's.
    #[error(
        "both {claude} and {codex} are set, so a client was started inside the other without TJ; \
         start it with tj claude or tj codex",
        codex = Caller::CODEX_THREAD
    )]
    BothClients {
        /// The Claude marker that is set.
        claude: &'static str,
    },
    /// A marker that names the conversation doesn't hold a conversation ID.
    #[error("{variable} is {value:?}, which isn't a conversation ID")]
    Conversation {
        /// The marker.
        variable: &'static str,
        /// What it holds.
        value: String,
    },
}

impl Caller {
    /// The conversation a client identified in a tool request.
    pub fn from_handle(handle: Handle) -> Self {
        Self {
            client: Some(handle.client()),
            conversation: Some(handle.native_id()),
        }
    }

    /// The ID of the Claude Code conversation a process runs in.
    pub const CLAUDE_SESSION: &str = "CLAUDE_CODE_SESSION_ID";
    /// `1` in every process Claude Code starts.
    pub const CLAUDE_CODE: &str = "CLAUDECODE";
    /// The ID of the Codex thread a process runs in.
    pub const CODEX_THREAD: &str = "CODEX_THREAD_ID";
    /// Every client's markers, which TJ removes from each client it starts, so a TJ session
    /// carries only its own.
    pub const MARKERS: [&str; 3] = [Self::CLAUDE_SESSION, Self::CLAUDE_CODE, Self::CODEX_THREAD];

    /// The caller the markers name, where `variable` gives each marker's value. An empty marker
    /// counts as unset.
    pub fn new(variable: impl Fn(&str) -> Option<String>) -> Result<Self, CallerError> {
        let set = |name| variable(name).filter(|value| !value.is_empty());
        let claude_session = set(Self::CLAUDE_SESSION);
        let claude_code = set(Self::CLAUDE_CODE).is_some_and(|value| value == "1");
        let codex_thread = set(Self::CODEX_THREAD);
        let (client, conversation) = match (claude_session, claude_code, codex_thread) {
            (Some(_), _, Some(_)) => {
                return Err(CallerError::BothClients {
                    claude: Self::CLAUDE_SESSION,
                });
            }
            (None, true, Some(_)) => {
                return Err(CallerError::BothClients {
                    claude: Self::CLAUDE_CODE,
                });
            }
            (Some(id), _, None) => (
                Some(Client::Claude),
                Some(Self::conversation_id(Self::CLAUDE_SESSION, id)?),
            ),
            (None, true, None) => (Some(Client::Claude), None),
            (None, false, Some(id)) => (
                Some(Client::Codex),
                Some(Self::conversation_id(Self::CODEX_THREAD, id)?),
            ),
            (None, false, None) => (None, None),
        };
        Ok(Self {
            client,
            conversation,
        })
    }

    fn conversation_id(variable: &'static str, value: String) -> Result<Uuid, CallerError> {
        Uuid::parse_str(&value).map_err(|_| CallerError::Conversation { variable, value })
    }

    /// The client whose session runs the command, or `None` from a plain shell.
    pub fn client(&self) -> Option<Client> {
        self.client
    }

    /// The conversation that runs the command, when its client names it.
    pub fn conversation(&self) -> Option<Handle> {
        Some(Handle::new(self.client?, self.conversation?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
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

    #[test]
    fn a_recorded_group_is_signalled_only_while_its_leader_s_id_is_not_another_process_s() {
        let group = Group::new(4242, at(10), Some(4000));
        let booted = Some(at(5));
        assert_eq!(group.standing(Some(at(10)), booted), Standing::Led);
        // The process table's start times are whole seconds.
        assert_eq!(group.standing(Some(at(11)), booted), Standing::Led);
        assert_eq!(group.standing(None, booted), Standing::Leaderless);
        assert_eq!(group.standing(None, None), Standing::Leaderless);
        assert_eq!(group.standing(Some(at(40)), booted), Standing::Reused);
        assert_eq!(group.standing(Some(at(1)), booted), Standing::Reused);
        // A group recorded before the machine last booted is gone, whoever has its ID now.
        assert_eq!(group.standing(None, Some(at(50))), Standing::Reused);
        assert_eq!(group.standing(Some(at(10)), Some(at(50))), Standing::Reused);
    }

    fn handle() -> Handle {
        Handle::parse("claude:019a0000-0000-7000-8000-000000000001").unwrap()
    }

    fn item(id: &str) -> Reference {
        Reference::new("github", "github.com/a/b", id).unwrap()
    }

    #[test]
    fn a_saved_session_that_links_an_item_twice_is_refused() {
        let restored = |ids: &[&str]| {
            Session::restore(Saved {
                handle: handle(),
                cwd: "/work".into(),
                worktree: None,
                host: None,
                wrapper: None,
                title: None,
                parent: None,
                launch: None,
                started_at: at(0),
                state: State::Active,
                links: ids
                    .iter()
                    .map(|id| Link::restore(item(id), Role::owner(), at(0)))
                    .collect(),
            })
            .map(|session| session.links().len())
        };
        assert_eq!(restored(&["1", "2"]), Ok(2));
        assert_eq!(restored(&["1", "2", "1"]), Err(LinkedTwice(item("1"))));
    }

    /// The launch id a test calls `label`.
    fn launch_id(label: &str) -> TypedUuid<Launch> {
        TypedUuid::from_untyped_uuid(Uuid::new_v5(&Uuid::NAMESPACE_OID, label.as_bytes()))
    }

    fn launch(id: &str, pid: u32, item_id: Option<&str>) -> Launch {
        Launch::start(
            launch_id(id),
            Placement {
                client: Client::Claude,
                cwd: format!("/work/{id}").into(),
                worktree: None,
                host: None,
                title: Some(Title::parse(id).unwrap()),
                item: item_id.map(item),
                parent: None,
                copy_of: None,
            },
            Wrapper::new(pid, at(0)),
            at(0),
        )
    }

    #[test]
    fn handle_requires_a_supported_client_and_a_uuid() {
        let parsed = handle();
        assert_eq!(parsed.client(), Client::Claude);
        assert_eq!(
            parsed.to_string(),
            "claude:019a0000-0000-7000-8000-000000000001"
        );
        assert!(Handle::parse("claude").is_err());
        assert!(Handle::parse("claude:abc").is_err());
        assert!(Handle::parse("gemini:019a0000-0000-7000-8000-000000000001").is_err());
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
    fn a_reused_pid_or_stopped_wrapper_allows_takeover_and_keeps_links() {
        let mut session = Session::begin(handle(), &launch("a", 7, Some("1")), at(0));
        session
            .end(EndReason::parse("closed").unwrap(), at(1))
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
    fn takeover_requires_a_session_that_is_not_closing_and_a_matching_client() {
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
        codex.placement.client = Client::Codex;
        assert!(matches!(
            session.take_over(&codex, &none, at(2)),
            Err(TakeOverError::Client { .. })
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
    fn a_detached_closing_launch_is_still_closing() {
        let base = launch("a", 7, None);
        let mut closing = Launch::restore(
            base.id(),
            base.placement().clone(),
            base.wrapper(),
            base.created_at(),
            None,
            LaunchState::Closing {
                requested_at: at(1),
            },
        )
        .unwrap();
        assert!(closing.state().is_open());
        closing.detach();
        assert_eq!(
            closing.state(),
            &LaunchState::ClosingDetached {
                requested_at: at(1),
            }
        );
        assert!(!closing.state().is_open());
    }

    #[test]
    fn a_launch_binds_one_session_of_its_own_client() {
        let mut started = launch("a", 7, None);
        started.bind(handle()).unwrap();
        started.bind(handle()).unwrap();
        let other = Handle::parse("claude:019a0000-0000-7000-8000-000000000002").unwrap();
        assert!(matches!(
            started.bind(other),
            Err(BindError::Bound { bound, .. }) if bound == handle()
        ));
        let codex = Handle::parse("codex:019a0000-0000-7000-8000-000000000003").unwrap();
        assert!(matches!(
            launch("b", 8, None).bind(codex),
            Err(BindError::Client { .. })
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
            .end(EndReason::parse("closed").unwrap(), at(1))
            .unwrap();
        ended.detach();
        assert!(matches!(ended.state(), LaunchState::Ended { .. }));
        assert!(!owned.is_interrupted(&ended, &stopped).unwrap());
        assert!(
            ended
                .end(EndReason::parse("closed").unwrap(), at(2))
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
            .end(EndReason::parse("closed").unwrap(), at(5))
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
            .end(EndReason::parse("closed").unwrap(), at(1))
            .unwrap();
        assert!(!session.end_with(&other));
        first
            .end(EndReason::parse("closed").unwrap(), at(2))
            .unwrap();
        assert!(session.end_with(&first));
        assert!(!session.end_with(&first));
    }

    #[test]
    fn titles_need_visible_text() {
        assert!(Title::parse("  ").is_err());
    }

    #[test]
    fn claim_paths_are_absolute_without_parent_components() {
        assert!(ClaimPath::new(Path::new("relative")).is_err());
        assert!(ClaimPath::new(Path::new("/a/../b")).is_err());
    }

    /// `Caller`, from each set of markers.
    mod caller {
        use super::super::*;

        const ID: &str = "019a0000-0000-7000-8000-000000000001";

        fn caller(markers: &[(&str, &str)]) -> Result<Caller, CallerError> {
            Caller::new(|name| {
                markers
                    .iter()
                    .find(|(each, _)| *each == name)
                    .map(|(_, value)| (*value).to_owned())
            })
        }

        fn handle(client: Client) -> Handle {
            Handle::new(client, Uuid::parse_str(ID).unwrap())
        }

        #[test]
        fn no_marker_is_a_plain_shell() {
            for markers in [&[][..], &[("CLAUDECODE", ""), ("CODEX_THREAD_ID", "")]] {
                let shell = caller(markers).unwrap();

                assert_eq!(shell.client(), None);
                assert_eq!(shell.conversation(), None);
            }
        }

        #[test]
        fn claudes_markers_name_claude_and_its_session() {
            for markers in [
                &[("CLAUDE_CODE_SESSION_ID", ID), ("CLAUDECODE", "1")][..],
                &[("CLAUDE_CODE_SESSION_ID", ID)],
            ] {
                let claude = caller(markers).unwrap();

                assert_eq!(claude.client(), Some(Client::Claude));
                assert_eq!(claude.conversation(), Some(handle(Client::Claude)));
            }
        }

        #[test]
        fn claudecode_alone_names_claude_without_a_conversation() {
            let claude = caller(&[("CLAUDECODE", "1")]).unwrap();

            assert_eq!(claude.client(), Some(Client::Claude));
            assert_eq!(claude.conversation(), None);
        }

        #[test]
        fn codexs_marker_names_codex_and_its_thread() {
            let codex = caller(&[("CODEX_THREAD_ID", ID)]).unwrap();

            assert_eq!(codex.client(), Some(Client::Codex));
            assert_eq!(codex.conversation(), Some(handle(Client::Codex)));
        }

        #[test]
        fn both_clients_markers_are_refused_naming_both() {
            for (markers, claude) in [
                (
                    &[("CLAUDE_CODE_SESSION_ID", ID), ("CODEX_THREAD_ID", ID)][..],
                    "CLAUDE_CODE_SESSION_ID",
                ),
                (
                    &[("CLAUDECODE", "1"), ("CODEX_THREAD_ID", ID)],
                    "CLAUDECODE",
                ),
            ] {
                let error = caller(markers).unwrap_err();

                assert_eq!(error, CallerError::BothClients { claude });
                assert_eq!(
                    error.to_string(),
                    format!(
                        "both {claude} and CODEX_THREAD_ID are set, so a client was started inside \
                         the other without TJ; start it with tj claude or tj codex"
                    )
                );
            }
        }

        #[test]
        fn a_marker_that_isnt_a_conversation_id_is_refused_by_name() {
            for variable in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"] {
                let error = caller(&[(variable, "not-an-id")]).unwrap_err();

                assert_eq!(
                    error.to_string(),
                    format!("{variable} is \"not-an-id\", which isn't a conversation ID")
                );
            }
        }
    }
}
