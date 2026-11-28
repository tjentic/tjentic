use std::{
    fmt,
    path::{Component, Path, PathBuf},
};

use chrono::{DateTime, TimeDelta, Utc};
use thiserror::Error;
use uuid::Uuid;

use super::{
    owner::{Host, HostError},
    slug::{self, Slug, token},
    tracker::Reference,
};

/// A native conversation: `host:uuid`, where the host assigned the UUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handle {
    host: Host,
    id: Uuid,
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
    pub fn new(host: Host, id: Uuid) -> Self {
        Self { host, id }
    }

    /// Parse `host:uuid`.
    pub fn parse(text: &str) -> Result<Self, HandleError> {
        let (host, id) = text
            .split_once(':')
            .ok_or_else(|| HandleError::Shape(text.to_owned()))?;
        let host = Host::parse(host)?;
        let id = Uuid::parse_str(id).map_err(|_| HandleError::Id(id.to_owned()))?;
        Ok(Self { host, id })
    }

    /// The native host that owns the conversation.
    pub fn host(self) -> Host {
        self.host
    }

    /// The host's conversation UUID.
    pub fn id(self) -> Uuid {
        self.id
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host.as_str(), self.id)
    }
}

/// The id a launcher chose for one terminal launch, known before any native session id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LaunchId(String);

/// A launch id must be non-empty text without whitespace.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a launch id: it must be non-empty with no whitespace")]
pub struct LaunchIdError(pub String);

impl LaunchId {
    /// Accept a launcher's id.
    pub fn parse(text: &str) -> Result<Self, LaunchIdError> {
        token(text)
            .map(Self)
            .ok_or_else(|| LaunchIdError(text.to_owned()))
    }

    /// Borrow the id.
    pub fn as_str(&self) -> &str {
        &self.0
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

/// Why a session or launch ended, such as `closed` or `not-started`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EndReason(Slug);

impl EndReason {
    /// Accept any lowercase reason.
    pub fn parse(text: &str) -> Result<Self, slug::ParseError> {
        Slug::parse(text).map(Self)
    }

    /// Borrow the reason.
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

/// The process table could not be read, so liveness is unknown; it never means "stopped".
#[derive(Debug, Error)]
#[error("cannot read the process table")]
pub struct ProcessTableError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Reads the operating system's process table.
pub trait Processes {
    /// When the process with this PID started, or `None` when no such process runs.
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError>;
}

/// The TJ process that owns a launch's terminal, identified by PID and start time.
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

/// Recorded lifecycle only. Whether a process is alive is read from the OS, never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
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

impl State {
    fn end(&mut self, reason: EndReason, now: DateTime<Utc>) -> bool {
        if let Self::Ended { .. } = self {
            return false;
        }
        *self = Self::Ended { at: now, reason };
        true
    }
}

/// A session's link to a tracker item.
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A terminal TJ started for a native host, recorded before the host may assign a session id.
#[derive(Debug, Clone)]
pub struct Launch {
    id: LaunchId,
    placement: Placement,
    wrapper: Wrapper,
    created_at: DateTime<Utc>,
    session: Option<Handle>,
    state: State,
    open: bool,
}

/// The launch has already ended.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("launch {} has already ended", .0.as_str())]
pub struct LaunchEnded(pub LaunchId);

impl Launch {
    /// Record a terminal whose tab is now open.
    pub fn start(id: LaunchId, placement: Placement, wrapper: Wrapper, now: DateTime<Utc>) -> Self {
        Self {
            id,
            placement,
            wrapper,
            created_at: now,
            session: None,
            state: State::Active,
            open: true,
        }
    }

    pub(crate) fn restore(
        id: LaunchId,
        placement: Placement,
        wrapper: Wrapper,
        created_at: DateTime<Utc>,
        session: Option<Handle>,
        state: State,
        open: bool,
    ) -> Self {
        Self {
            id,
            placement,
            wrapper,
            created_at,
            session,
            state,
            open,
        }
    }

    /// Record that the tab and its wrapper finished.
    pub fn end(&mut self, reason: EndReason, now: DateTime<Utc>) -> Result<(), LaunchEnded> {
        self.open = false;
        if self.state.end(reason, now) {
            Ok(())
        } else {
            Err(LaunchEnded(self.id.clone()))
        }
    }

    pub(crate) fn bind(&mut self, session: Handle) {
        self.session = Some(session);
    }

    /// The launcher's id.
    pub fn id(&self) -> &LaunchId {
        &self.id
    }

    /// Where the launch runs.
    pub fn placement(&self) -> &Placement {
        &self.placement
    }

    /// The process that owns the tab.
    pub fn wrapper(&self) -> Wrapper {
        self.wrapper
    }

    /// When TJ recorded the launch.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    /// The native session bound to the launch, once known.
    pub fn session(&self) -> Option<Handle> {
        self.session
    }

    /// The recorded lifecycle.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Whether the tab was open when the wrapper last reported.
    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// The session has already ended.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("session {0} has already ended")]
pub struct AlreadyEnded(pub Handle);

/// A new launch cannot take over the session.
#[derive(Debug, Error)]
pub enum TakeOverError {
    /// The launch runs another host.
    #[error("launch {launch} runs {actual}, not {expected}", launch = .launch.as_str(), actual = .actual.as_str(), expected = .expected.as_str())]
    Host {
        /// The launch.
        launch: LaunchId,
        /// The session's host.
        expected: Host,
        /// The launch's host.
        actual: Host,
    },
    /// A closing session must finish closing first.
    #[error("session {0} is closing")]
    Closing(Handle),
    /// The previous TJ terminal for this session is still running.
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

/// The fields a store adapter restores a session from.
pub(crate) struct SessionParts {
    pub(crate) handle: Handle,
    pub(crate) cwd: PathBuf,
    pub(crate) worktree: Option<PathBuf>,
    pub(crate) terminal: Option<Terminal>,
    pub(crate) wrapper: Option<Wrapper>,
    pub(crate) title: Option<Title>,
    pub(crate) parent: Option<Handle>,
    pub(crate) launch: Option<LaunchId>,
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
    terminal: Option<Terminal>,
    wrapper: Option<Wrapper>,
    title: Option<Title>,
    parent: Option<Handle>,
    launch: Option<LaunchId>,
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
            terminal: launch.placement.terminal.clone(),
            wrapper: Some(launch.wrapper),
            title: launch.placement.title.clone(),
            parent: launch.placement.parent,
            launch: Some(launch.id.clone()),
            started_at: now,
            state: State::Active,
            links: Vec::new(),
        };
        if let Some(item) = &launch.placement.item {
            session.link_if_absent(item.clone(), Role::owner(), now);
        }
        session
    }

    pub(crate) fn restore(parts: SessionParts) -> Self {
        Self {
            handle: parts.handle,
            cwd: parts.cwd,
            worktree: parts.worktree,
            terminal: parts.terminal,
            wrapper: parts.wrapper,
            title: parts.title,
            parent: parts.parent,
            launch: parts.launch,
            started_at: parts.started_at,
            state: parts.state,
            links: parts.links,
        }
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
    /// becomes active again and keeps its start time and links. Returns the previous launch,
    /// whose worktree claims the caller transfers in the same transaction.
    pub fn take_over(
        &mut self,
        launch: &Launch,
        processes: &impl Processes,
        now: DateTime<Utc>,
    ) -> Result<Option<LaunchId>, TakeOverError> {
        if launch.placement.host != self.handle.host {
            return Err(TakeOverError::Host {
                launch: launch.id.clone(),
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
        let source = self.launch.replace(launch.id.clone());
        self.cwd.clone_from(&launch.placement.cwd);
        self.worktree.clone_from(&launch.placement.worktree);
        self.terminal.clone_from(&launch.placement.terminal);
        self.wrapper = Some(launch.wrapper);
        if launch.placement.title.is_some() {
            self.title.clone_from(&launch.placement.title);
        }
        self.parent = launch.placement.parent;
        self.state = State::Active;
        if let Some(item) = &launch.placement.item {
            self.link_if_absent(item.clone(), Role::owner(), now);
        }
        Ok(source)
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

    fn link_if_absent(&mut self, item: Reference, role: Role, now: DateTime<Utc>) {
        if !self.links.iter().any(|link| link.item == item) {
            self.link(item, role, now);
        }
    }

    /// Record that the session stopped.
    pub fn end(&mut self, reason: EndReason, now: DateTime<Utc>) -> Result<(), AlreadyEnded> {
        if self.state.end(reason, now) {
            Ok(())
        } else {
            Err(AlreadyEnded(self.handle))
        }
    }

    /// Whether this session and its exact launch may own a worktree now.
    pub fn may_claim(&self, launch: Option<&Launch>) -> bool {
        self.state == State::Active
            && self.launch.as_ref() == launch.map(Launch::id)
            && launch.is_none_or(|launch| {
                launch.placement.host == self.handle.host
                    && launch.session == Some(self.handle)
                    && launch.state == State::Active
            })
    }

    /// The native conversation.
    pub fn handle(&self) -> Handle {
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
    pub fn launch(&self) -> Option<&LaunchId> {
        self.launch.as_ref()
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
    pub launch: Option<LaunchId>,
}

/// A worktree owned by one session until that owner releases it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    path: ClaimPath,
    owner: ClaimOwner,
    claimed_at: DateTime<Utc>,
}

impl Claim {
    pub(crate) fn restore(path: ClaimPath, owner: ClaimOwner, claimed_at: DateTime<Utc>) -> Self {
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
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

    fn launch(id: &str, pid: u32, item_id: Option<&str>) -> Launch {
        Launch::start(
            LaunchId::parse(id).unwrap(),
            Placement {
                host: Host::Claude,
                cwd: format!("/work/{id}").into(),
                worktree: None,
                terminal: None,
                title: Some(Title::parse(id).unwrap()),
                item: item_id.map(item),
                parent: None,
            },
            Wrapper::new(pid, at(0)),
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
    fn relinking_an_item_updates_its_role_only() {
        let mut session = Session::begin(handle(), &launch("a", 1, None), at(0));
        session.link(item("1"), Role::parse("owner").unwrap(), at(1));
        session.link(item("1"), Role::parse("reviewer").unwrap(), at(2));
        assert_eq!(session.links().len(), 1);
        assert_eq!(session.links()[0].role().as_str(), "reviewer");
        assert_eq!(session.links()[0].linked_at(), at(1));
    }

    #[test]
    fn a_running_previous_wrapper_refuses_a_second_launch() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        let processes = Table(HashMap::from([(7, at(1))]));
        let error = session
            .take_over(&launch("b", 8, None), &processes, at(2))
            .unwrap_err();
        assert!(matches!(error, TakeOverError::Busy { pid: 7, .. }));
        assert_eq!(session.launch().unwrap().as_str(), "a");
    }

    #[test]
    fn a_cleanly_ended_session_can_reopen_from_a_still_running_wrapper() {
        let mut session = Session::begin(handle(), &launch("a", 7, None), at(0));
        session
            .end(EndReason::parse("closed").unwrap(), at(1))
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
            .end(EndReason::parse("closed").unwrap(), at(1))
            .unwrap();
        let reused = Table(HashMap::from([(7, at(30))]));
        let source = session
            .take_over(&launch("b", 8, Some("2")), &reused, at(40))
            .unwrap();
        assert_eq!(source.unwrap().as_str(), "a");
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
        assert_eq!(session.launch().unwrap().as_str(), "a");
    }

    #[test]
    fn titles_need_visible_text_and_launch_ids_no_whitespace() {
        assert!(Title::parse("  ").is_err());
        assert!(LaunchId::parse("a b").is_err());
        assert!(LaunchId::parse("").is_err());
    }

    #[test]
    fn claim_paths_are_absolute_without_parent_components() {
        assert!(ClaimPath::new(Path::new("relative")).is_err());
        assert!(ClaimPath::new(Path::new("/a/../b")).is_err());
    }
}
