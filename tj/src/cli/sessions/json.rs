//! The JSON `tj sessions` prints, which TJentic's Python side reads.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tj_listener::{
    domain::{session, tracker},
    sqlite::{agent_store::ImportReport, sessions::LinkedItem},
};
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct Reference {
    #[serde(rename = "ref")]
    text: String,
    provider: String,
    scope: String,
    native_id: String,
}

impl From<&tracker::Reference> for Reference {
    fn from(item: &tracker::Reference) -> Self {
        Self {
            text: item.to_string(),
            provider: item.provider().as_str().to_owned(),
            scope: item.scope().as_str().to_owned(),
            native_id: item.native_id().as_str().to_owned(),
        }
    }
}

#[derive(Serialize)]
struct Terminal<'a> {
    kind: &'a str,
    id: Option<&'a str>,
}

impl<'a> From<&'a session::Terminal> for Terminal<'a> {
    fn from(terminal: &'a session::Terminal) -> Self {
        Self {
            kind: terminal.kind(),
            id: terminal.id(),
        }
    }
}

#[derive(Serialize)]
struct Wrapper {
    pid: u32,
    started_at: DateTime<Utc>,
}

impl From<session::Wrapper> for Wrapper {
    fn from(wrapper: session::Wrapper) -> Self {
        Self {
            pid: wrapper.pid(),
            started_at: wrapper.started_at(),
        }
    }
}

/// A lifecycle's state name, close request, end time and end reason.
#[derive(Serialize)]
struct Lifecycle<'a> {
    state: &'static str,
    closing_requested_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    end_reason: Option<&'a str>,
}

impl Lifecycle<'_> {
    fn new(state: &'static str) -> Self {
        Self {
            state,
            closing_requested_at: None,
            ended_at: None,
            end_reason: None,
        }
    }
}

impl<'a> From<&'a session::State> for Lifecycle<'a> {
    fn from(state: &'a session::State) -> Self {
        match state {
            session::State::Active => Self::new("active"),
            session::State::Closing { requested_at } => Self {
                closing_requested_at: Some(*requested_at),
                ..Self::new("closing")
            },
            session::State::Ended { at, reason } => Self {
                ended_at: Some(*at),
                end_reason: Some(reason.as_str()),
                ..Self::new("ended")
            },
        }
    }
}

impl<'a> From<&'a session::LaunchState> for Lifecycle<'a> {
    fn from(state: &'a session::LaunchState) -> Self {
        match state {
            session::LaunchState::Open | session::LaunchState::Detached => Self::new("active"),
            session::LaunchState::Closing { requested_at, .. } => Self {
                closing_requested_at: Some(*requested_at),
                ..Self::new("closing")
            },
            session::LaunchState::Ended { at, reason } => Self {
                ended_at: Some(*at),
                end_reason: Some(reason.as_str()),
                ..Self::new("ended")
            },
        }
    }
}

#[derive(Serialize)]
struct Link<'a> {
    item: Reference,
    role: &'a str,
    linked_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub(super) struct Session<'a> {
    #[serde(rename = "session")]
    handle: String,
    host: &'static str,
    native_id: Uuid,
    cwd: &'a Path,
    worktree: Option<&'a Path>,
    terminal: Option<Terminal<'a>>,
    wrapper: Option<Wrapper>,
    title: Option<&'a str>,
    parent: Option<String>,
    launch_id: Option<String>,
    started_at: DateTime<Utc>,
    #[serde(flatten)]
    lifecycle: Lifecycle<'a>,
    links: Vec<Link<'a>>,
}

impl<'a> From<&'a session::Session> for Session<'a> {
    fn from(session: &'a session::Session) -> Self {
        Self {
            handle: session.id().to_string(),
            host: session.id().host().as_str(),
            native_id: session.id().native_id(),
            cwd: session.cwd(),
            worktree: session.worktree(),
            terminal: session.terminal().map(Terminal::from),
            wrapper: session.wrapper().map(Wrapper::from),
            title: session.title().map(session::Title::as_str),
            parent: session.parent().map(|p| p.to_string()),
            launch_id: session.launch().map(|id| id.to_string()),
            started_at: session.started_at(),
            lifecycle: Lifecycle::from(session.state()),
            links: session
                .links()
                .iter()
                .map(|link| Link {
                    item: Reference::from(link.item()),
                    role: link.role().as_str(),
                    linked_at: link.linked_at(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Launch<'a> {
    #[serde(rename = "launch_id")]
    id: String,
    host: &'static str,
    title: Option<&'a str>,
    cwd: &'a Path,
    worktree: Option<&'a Path>,
    terminal: Option<Terminal<'a>>,
    wrapper: Wrapper,
    item: Option<Reference>,
    parent: Option<String>,
    created_at: DateTime<Utc>,
    session: Option<String>,
    #[serde(flatten)]
    lifecycle: Lifecycle<'a>,
    open: bool,
}

impl<'a> From<&'a session::Launch> for Launch<'a> {
    fn from(launch: &'a session::Launch) -> Self {
        let placement = launch.placement();
        Self {
            id: launch.id().to_string(),
            host: placement.host.as_str(),
            title: placement.title.as_ref().map(session::Title::as_str),
            cwd: &placement.cwd,
            worktree: placement.worktree.as_deref(),
            terminal: placement.terminal.as_ref().map(Terminal::from),
            wrapper: Wrapper::from(launch.wrapper()),
            item: placement.item.as_ref().map(Reference::from),
            parent: placement.parent.map(|p| p.to_string()),
            created_at: launch.created_at(),
            session: launch.session().map(|s| s.to_string()),
            lifecycle: Lifecycle::from(launch.state()),
            open: launch.state().is_open(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Claim<'a> {
    path: &'a str,
    session: String,
    launch_id: Option<String>,
    claimed_at: DateTime<Utc>,
}

impl<'a> From<&'a session::Claim> for Claim<'a> {
    fn from(claim: &'a session::Claim) -> Self {
        Self {
            path: claim.path().as_str(),
            session: claim.owner().session.to_string(),
            launch_id: claim.owner().launch.map(|id| id.to_string()),
            claimed_at: claim.claimed_at(),
        }
    }
}

#[derive(Serialize)]
struct SessionRole<'a> {
    session: String,
    role: &'a str,
}

#[derive(Serialize)]
pub(super) struct Item<'a> {
    item: Reference,
    sessions: Vec<SessionRole<'a>>,
}

impl<'a> From<&'a LinkedItem> for Item<'a> {
    fn from(linked: &'a LinkedItem) -> Self {
        Self {
            item: Reference::from(&linked.item),
            sessions: linked
                .sessions
                .iter()
                .map(|(handle, role)| SessionRole {
                    session: handle.to_string(),
                    role: role.as_str(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Import<'a> {
    migrations: &'a [String],
    sessions: usize,
    sessions_present: usize,
    links: usize,
    references: usize,
    launches: usize,
    launches_present: usize,
    claims: usize,
    claims_present: usize,
    resumes: usize,
    backup: Option<&'a str>,
}

impl<'a> From<&'a ImportReport> for Import<'a> {
    fn from(report: &'a ImportReport) -> Self {
        Self {
            migrations: &report.migrations,
            sessions: report.sessions,
            sessions_present: report.sessions_present,
            links: report.links,
            references: report.references,
            launches: report.launches,
            launches_present: report.launches_present,
            claims: report.claims,
            claims_present: report.claims_present,
            resumes: report.resumes,
            backup: report.backup.as_deref(),
        }
    }
}
