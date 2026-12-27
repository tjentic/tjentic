//! Which recorded sessions are still open, checked when a command needs them.

use crate::{
    app,
    domain::{
        client::Client,
        session::{
            Handle, Launch, Session, State as Recorded, Wrapper,
            ports::{ProcessTableError, Processes},
        },
    },
    folders::Folders,
    history::claude::Profile as ClaudeProfile,
    processes::{CodexScreens, Table},
};
use std::collections::HashMap;
use uuid::Uuid;

/// Whether something has a recorded session open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Its `tj` runs, or it runs this command.
    Running,
    /// Its client has it open with no `tj`.
    Outside,
    /// Nothing has it open.
    Closed,
    /// TJ can't tell: its process can't be read, or it is a Codex session no `tj` is recorded for
    /// and a Codex runs that ran when TJ recorded it, or that was opened with `codex resume` and
    /// no session ID.
    Unknown,
}

impl Presence {
    /// How TJ writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Outside => "outside TJ",
            Self::Closed => "closed",
            Self::Unknown => "unknown",
        }
    }
}

/// Live evidence used when a session asks to change an item's owner.
pub trait Activity {
    /// Whether the recorded owner is still open.
    fn presence(&self, owner: &Session, caller: Handle) -> Presence;
    /// Whether one conversation replaced the other on the same screen.
    fn followed(&self, first: &Session, now: Handle) -> bool;
}

impl Activity for Folders {
    fn presence(&self, owner: &Session, caller: Handle) -> Presence {
        Snapshot::read(self, Some(caller)).of(owner)
    }

    /// Whether the screen this command runs in closed `first` to open `now` in its place.
    fn followed(&self, first: &Session, now: Handle) -> bool {
        self.claude().is_ok_and(|profile| {
            ClaudeProfile::new(profile.to_path_buf()).cleared(first, now, &Table)
        })
    }
}

/// What the clients have open at one moment, read once for all the sessions a command shows.
pub struct Snapshot {
    /// The session that runs this command.
    caller: Option<Handle>,
    /// The conversations Claude has open, by its own record, each with whether its process could
    /// be read. `None` when the record couldn't be.
    claude: Option<HashMap<Uuid, bool>>,
    /// The Codex screens, `None` when the process table couldn't be read.
    codex: Option<CodexScreens>,
}

impl Snapshot {
    /// Read what runs now. What can't be read leaves the sessions it would tell of unknown.
    pub fn read(folders: &Folders, caller: Option<Handle>) -> Self {
        Self {
            caller,
            claude: folders
                .claude()
                .ok()
                .and_then(|profile| ClaudeProfile::new(profile.to_path_buf()).open(&Table).ok()),
            codex: Table.codex_screens().ok(),
        }
    }

    /// Whether something has `session` open.
    pub fn of(&self, session: &Session) -> Presence {
        self.with(session, &Table)
    }

    /// A repository listing can skip expensive host checks. Never use its
    /// budget when deciding whether a conversation still owns an item.
    pub fn listed(
        &self,
        session: &Session,
        remaining: &mut std::time::Duration,
        in_repository: impl FnOnce() -> bool,
    ) -> Option<Presence> {
        if self.caller == Some(session.id()) {
            return None;
        }
        let detached = session.detached_from_relay();
        if matches!(session.state(), Recorded::Ended { .. }) {
            // Closed history needs no Git discovery. An open native screen is
            // conclusive even when we can no longer ask the app.
            let local = self.native(session);
            if !detached || local == Some(Presence::Outside) {
                return local.filter(|_| in_repository());
            }
        }
        if !in_repository() {
            return None;
        }
        let presence = if detached {
            if remaining.is_zero() {
                return Some(Presence::Unknown);
            }
            let started = std::time::Instant::now();
            let result = self.of(session);
            *remaining = remaining.saturating_sub(started.elapsed());
            result
        } else {
            self.of(session)
        };
        (presence != Presence::Closed).then_some(presence)
    }

    fn native(&self, session: &Session) -> Option<Presence> {
        let id = session.id().native_id();
        match session.id().client() {
            Client::Claude => match &self.claude {
                Some(open) => open.get(&id).map(|read| {
                    if *read {
                        Presence::Outside
                    } else {
                        Presence::Unknown
                    }
                }),
                None => Some(Presence::Unknown),
            },
            Client::Codex => match &self.codex {
                Some(screens) if screens.name(id) => Some(Presence::Outside),
                Some(_) => None,
                None => Some(Presence::Unknown),
            },
        }
    }

    fn with(&self, session: &Session, processes: &impl Processes) -> Presence {
        if self.caller == Some(session.id()) {
            return Presence::Running;
        }
        let active = *session.state() == Recorded::Active;
        let wrapper = session.wrapper().filter(|_| active);
        let ran = wrapper.map(|wrapper| wrapper.is_running(processes));
        if let Some(Ok(true)) = ran {
            return Presence::Running;
        }
        let open = self.native(session);
        // An idle app can stop its agent without settling the thread.
        if (active || session.detached_from_relay())
            && open != Some(Presence::Outside)
            && let Some(status) = session.terminal().and_then(app::presence)
            && (status != Presence::Closed || (open.is_none() && !matches!(ran, Some(Err(_)))))
        {
            return status;
        }
        // An unnamed Codex process is only a guess. Use it when no app or named
        // client can tell us what happened to this particular conversation.
        if active
            && wrapper.is_none()
            && session.id().client() == Client::Codex
            && open.is_none()
            && self
                .codex
                .as_ref()
                .is_some_and(|screens| screens.may_show(session.started_at()))
        {
            return Presence::Unknown;
        }
        open.unwrap_or(match ran {
            Some(Err(_)) => Presence::Unknown,
            _ => Presence::Closed,
        })
    }

    /// Whether `launch`, whose conversation isn't known yet, still runs.
    pub fn of_launch(launch: &Launch) -> Presence {
        Self::of_wrapper(launch.wrapper(), &Table)
    }

    fn of_wrapper(wrapper: Wrapper, processes: &impl Processes) -> Presence {
        match wrapper.is_running(processes) {
            Ok(true) => Presence::Running,
            Ok(false) => Presence::Closed,
            Err(ProcessTableError(_)) => Presence::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::session::Placement, sqlite::Store};
    use chrono::{DateTime, Utc};
    use newtype_uuid::TypedUuid;
    use std::path::Path;

    /// A process table that can't read any process, as Windows can't one of another account.
    struct Unreadable;

    impl Processes for Unreadable {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Err(ProcessTableError("access is denied".into()))
        }
    }

    /// A process table that holds nothing.
    struct Empty;

    impl Processes for Empty {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(None)
        }
    }

    fn nothing_open() -> Snapshot {
        Snapshot {
            caller: None,
            claude: Some(HashMap::new()),
            codex: Some(CodexScreens::default()),
        }
    }

    /// The Claude session a launch under this process's ID opened in `folder`.
    fn opened(folder: &Path) -> Session {
        let handle = Handle::parse("claude:019a0000-0000-7000-8000-0000000000a1").unwrap();
        let wrapper = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        let placement = Placement {
            client: Client::Claude,
            cwd: folder.to_path_buf(),
            worktree: None,
            terminal: None,
            title: None,
            item: None,
            parent: None,
        };
        let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, Utc::now());
        let mut store = Store::open(folder).unwrap();
        store
            .open_launch(launch, Some(handle), &Table, Utc::now())
            .unwrap();
        store.session(handle).unwrap().unwrap()
    }

    #[test]
    fn a_thread_cannot_close_a_live_launch_or_keep_an_ended_one_open() {
        use crate::domain::session::{EndReason, Terminal};
        let folder = tempfile::tempdir().unwrap();
        // An app with no readable status would otherwise count as unknown.
        let mut session = opened(folder.path()).in_host(Some(Terminal::new("t3", None).unwrap()));
        let snapshot = nothing_open();
        assert_eq!(snapshot.with(&session, &Table), Presence::Running);
        assert_eq!(snapshot.with(&session, &Empty), Presence::Unknown);
        session
            .end(EndReason::parse("closed").unwrap(), Utc::now())
            .unwrap();
        assert_eq!(snapshot.with(&session, &Empty), Presence::Closed);
    }

    #[test]
    fn stopping_the_relay_does_not_settle_the_app_thread() {
        use crate::domain::session::{EndReason, Terminal};
        let folder = tempfile::tempdir().unwrap();
        let mut session = opened(folder.path()).in_host(Some(Terminal::new("t3", None).unwrap()));
        session
            .end(EndReason::parse("relay-stopped").unwrap(), Utc::now())
            .unwrap();
        assert_eq!(nothing_open().with(&session, &Empty), Presence::Unknown);
    }

    #[test]
    fn listing_skips_closed_folders_and_keeps_native_evidence_after_the_budget_runs_out() {
        use crate::domain::session::{EndReason, Terminal};
        let folder = tempfile::tempdir().unwrap();
        let mut closed = opened(folder.path());
        let mut detached = closed
            .clone()
            .in_host(Some(Terminal::new("t3", None).unwrap()));
        closed
            .end(EndReason::parse("closed").unwrap(), Utc::now())
            .unwrap();
        detached
            .end(EndReason::relay_stopped(), Utc::now())
            .unwrap();
        let mut snapshot = nothing_open();
        let mut budget = std::time::Duration::from_secs(5);
        assert_eq!(
            snapshot.listed(&closed, &mut budget, || panic!("unexpected Git lookup")),
            None
        );
        assert_eq!(snapshot.listed(&detached, &mut budget, || false), None);
        assert_eq!(budget, std::time::Duration::from_secs(5));
        budget = std::time::Duration::ZERO;
        assert_eq!(
            snapshot.listed(&detached, &mut budget, || true),
            Some(Presence::Unknown)
        );
        snapshot.claude = Some(HashMap::from([(detached.id().native_id(), true)]));
        assert_eq!(
            snapshot.listed(&detached, &mut budget, || true),
            Some(Presence::Outside)
        );
    }

    #[test]
    fn a_session_whose_process_cannot_be_read_is_unknown_and_stops_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let session = opened(folder.path());
        let snapshot = nothing_open();

        assert_eq!(snapshot.with(&session, &Unreadable), Presence::Unknown);
        let wrapper = session.wrapper().unwrap();
        assert_eq!(
            Snapshot::of_wrapper(wrapper, &Unreadable),
            Presence::Unknown
        );
        assert_eq!(snapshot.with(&session, &Table), Presence::Running);
    }

    #[test]
    fn a_session_claude_has_open_without_tj_is_open_outside_it() {
        let folder = tempfile::tempdir().unwrap();
        let session = opened(folder.path());
        let id = session.id().native_id();
        let claude = |read| Snapshot {
            claude: Some(HashMap::from([(id, read)])),
            ..nothing_open()
        };

        assert_eq!(claude(true).with(&session, &Empty), Presence::Outside);
        assert_eq!(claude(false).with(&session, &Empty), Presence::Unknown);
        assert_eq!(nothing_open().with(&session, &Empty), Presence::Closed);
        let unread = Snapshot {
            claude: None,
            ..nothing_open()
        };
        assert_eq!(unread.with(&session, &Empty), Presence::Unknown);
        let its_own = Snapshot {
            caller: Some(session.id()),
            ..nothing_open()
        };
        assert_eq!(its_own.with(&session, &Empty), Presence::Running);
    }
}
