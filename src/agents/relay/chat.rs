//! Keeps a conversation's plugin leases and handoff claim tied to its session as the app opens
//! or moves it.

use super::{Action, Failure, Prepared, Relay, Result, Settings, digest};
use crate::{
    agents::hook, app, folders::PathExt as _, plugins::revisions::copies,
    session::startup::RecipientClaim,
};
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use uuid::Uuid;

pub(super) struct Chat<'a> {
    pub(super) relay: &'a Relay,
    id: Uuid,
    pub(super) cwd: PathBuf,
    pub(super) settings: Settings,
    /// A shared lock for each plugin copy the client may still read, by the copy's folder.
    locks: BTreeMap<PathBuf, File>,
    /// The fingerprint of the last TJ standards in the client's history. It is empty while they are
    /// uncertain, and `None` where TJ has given it none.
    seen: Option<Vec<u8>>,
    listener: Option<app::socket::Listener>,
    /// The host's own ID for this chat, whose access the listener holds.
    host: Option<String>,
    /// A handoff whose assignment is in the conversation, though the client hasn't worked on it.
    assigned: Option<Uuid>,
    /// The assignment the store has for this conversation, which a failed write leaves behind
    /// `assigned`.
    recorded: Option<Uuid>,
    progress: Progress,
    /// The restart it is due, which its sessions ask for from the listener's thread.
    due: Arc<Mutex<Option<Due>>>,
}

/// A restart a chat is due, by its ID, and who opens its client again.
enum Due {
    /// The app, on another model, with the message it then sends.
    ByApp(Uuid),
    /// Its relay, behind the same chat, once no turn runs.
    ByRelay(Uuid),
    /// Nobody: it was done, or not for the reason given, and the store has yet to record that.
    Over(Uuid, Option<String>),
}

enum Progress {
    New,
    WithHistory,
    Started,
}

impl<'a> Chat<'a> {
    pub(super) fn prepare(
        relay: &'a Relay,
        folder: &Path,
        resume: Option<Uuid>,
        history: Option<Uuid>,
    ) -> Result<Self> {
        let id = Uuid::new_v4();
        // Unwind even a failed preparation. It may have written scratch files or
        // put holds in the store before the installed command lost its pipe.
        let mut chat = Self {
            relay,
            id,
            settings: Settings::default(),
            cwd: folder.to_path_buf(),
            locks: BTreeMap::new(),
            seen: None,
            listener: None,
            host: None,
            assigned: None,
            recorded: None,
            progress: if resume.is_some() || history.is_some() {
                Progress::WithHistory
            } else {
                Progress::New
            },
            due: Arc::default(),
        };
        let reply = relay.request(
            id,
            Action::Prepare {
                folder: folder.into(),
                resume,
                history,
            },
        )?;
        let Prepared {
            seen,
            settings,
            locks,
            cwd,
            assigned,
        } = serde_json::from_value(reply).map_err(|source| relay.installed.unreadable(source))?;
        chat.seen = seen;
        chat.settings = settings;
        chat.cwd = cwd;
        chat.assigned = assigned;
        chat.recorded = assigned;
        for path in locks {
            let file = copies::lease(&relay.installed.state, &path)?;
            file.lock_shared()?;
            if !path.is_dir() {
                return Err("plugin copy disappeared during startup".into());
            }
            chat.locks.insert(path, file);
        }
        Ok(chat)
    }

    pub(super) fn bind(
        &mut self,
        thread: Uuid,
        host: Option<String>,
        access: Option<app::Access>,
    ) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Bind {
                seen: self.seen.clone(),
                thread,
                folder: self.cwd.clone(),
                host: host.clone(),
            },
        )?;
        self.host = host;
        self.listen(access)
    }

    /// What `ask` gives of what TJ's hook knows of this chat, whose conversation is `thread`.
    pub(super) fn hook<T>(&self, thread: Uuid, ask: impl FnOnce(hook::Chat<'_>) -> T) -> T {
        ask(hook::Chat {
            scratch: &self.scratch(),
            state: &self.relay.installed.state,
            conversation: thread,
        })
    }

    /// The folder of its launch, which it keeps when its client opens again.
    fn scratch(&self) -> PathBuf {
        let launches = self.relay.installed.state.join("launches");
        launches.join(self.id.to_string())
    }

    /// Save `contents` as `name` where only this user can read it, until the chat closes.
    pub(super) fn keep(&self, name: &str, contents: &str) -> Result<PathBuf> {
        let folder = self.scratch();
        folder.create_private()?;
        let file = folder.join(name);
        fs::write(&file, contents)?;
        Ok(file)
    }

    /// Take what this chat's sessions ask, with the `access` its app gives now.
    pub(super) fn listen(&mut self, access: Option<app::Access>) -> Result<()> {
        if let Some(listener) = &self.listener {
            listener.replace(access);
        } else {
            let (installed, id) = (self.relay.installed.clone(), self.id);
            let due = Arc::clone(&self.due);
            let listener =
                app::socket::Listener::start(&installed.state.clone(), id, access, move |ask| {
                    let action = match ask {
                        app::Ask::Access => return Err("nothing to read".into()),
                        app::Ask::Open(transfer) => Action::Offer { transfer },
                        app::Ask::GoOn(restart) => Action::GoOn { restart },
                        app::Ask::Restart(restart) => Action::Restart { restart },
                        app::Ask::Start(subagent) => Action::Start { subagent },
                    };
                    let step = serde_json::from_value(installed.request(id, action)?)?;
                    let asked = match (ask, &step) {
                        (app::Ask::GoOn(restart), app::Step::GoOn(go_on))
                            if go_on.changes_model() =>
                        {
                            Some(Due::ByApp(restart))
                        }
                        (app::Ask::Restart(restart), _) => Some(Due::ByRelay(restart)),
                        _ => None,
                    };
                    if asked.is_some() {
                        *due.lock().unwrap_or_else(PoisonError::into_inner) = asked;
                    }
                    Ok(step)
                })?;
            self.listener = Some(listener);
        }
        Ok(())
    }

    fn due(&self) -> MutexGuard<'_, Option<Due>> {
        self.due.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether its relay is to open its client again.
    pub(super) fn is_due(&self) -> bool {
        matches!(*self.due(), Some(Due::ByRelay(_)))
    }

    /// Whether the app is to open its client again.
    pub(super) fn is_due_by_app(&self) -> bool {
        matches!(*self.due(), Some(Due::ByApp(_)))
    }

    /// Record what the user's message says of its restart: one that `is_next` runs after the app
    /// restarted the chat, and one that joins the turn before that doesn't.
    pub(super) fn went_on(&self, is_next: bool) {
        self.record_restart(|due| match due {
            Due::ByApp(restart) if is_next => Some((*restart, None)),
            Due::Over(restart, failed) => Some((*restart, failed.clone())),
            Due::ByApp(_) | Due::ByRelay(_) => None,
        });
    }

    /// Record that the restart it is due was done, or that its client stayed open as it was for
    /// the reason `failed` gives.
    pub(super) fn restarted(&self, failed: Option<String>) {
        self.record_restart(|due| match due {
            Due::ByApp(restart) | Due::ByRelay(restart) => Some((*restart, failed)),
            Due::Over(..) => None,
        });
    }

    /// Record the restart it is due where that is `over`, which gives its ID and why it failed, if
    /// it did. The chat works on without the record, which its next message tries again.
    fn record_restart(&self, over: impl FnOnce(&Due) -> Option<(Uuid, Option<String>)>) {
        let mut due = self.due();
        let Some((restart, failed)) = due.as_ref().and_then(over) else {
            return;
        };
        *due = Some(Due::Over(restart, failed.clone()));
        drop(due);
        if let Err(error) = self
            .relay
            .request(self.id, Action::Restarted { restart, failed })
        {
            return eprintln!(
                "tj: recording this chat's restart: {}",
                error.display_full()
            );
        }
        // Once it is recorded, another may be due.
        let mut due = self.due();
        if matches!(&*due, Some(Due::Over(over, _)) if *over == restart) {
            *due = None;
        }
    }

    /// The standards selected for this chat, empty where none are, when the client hasn't confirmed
    /// them.
    pub(super) fn undelivered(&self) -> Option<&str> {
        let text = self.settings.standards.as_deref().unwrap_or_default();
        let has_them = match &self.seen {
            Some(seen) => *seen == digest(text),
            None => text.is_empty(),
        };
        (!has_them).then_some(text)
    }

    pub(super) fn begin_delivery(&mut self) -> Result<Option<String>> {
        let Some(replacement) = self.undelivered().map(str::to_owned) else {
            return Ok(None);
        };
        // The client may write the new instructions to history even if its reply
        // never arrives. A later resume must then send whichever selection is current.
        if self.seen.as_ref().is_none_or(|seen| !seen.is_empty()) {
            self.record(None)?;
        }
        Ok(Some(replacement))
    }

    pub(super) fn delivered(&mut self, text: &str) -> Result<()> {
        self.record(Some(digest(text)))
    }

    /// A compaction left `standards` as the only ones in the client's history, which holds even
    /// when the store can't record it.
    pub(super) fn compacted(&mut self, standards: Option<&str>) -> Result<()> {
        let left = Some(digest(standards.unwrap_or_default()));
        if self.seen == left {
            return Ok(());
        }
        let recorded = self.record(left.clone());
        self.seen = left;
        recorded
    }

    /// The chat closes while its turn runs on, and a compaction TJ won't hear of would leave only
    /// `standards` in the client's history.
    pub(super) fn closing(&mut self, standards: Option<&str>) -> Result<()> {
        let left = digest(standards.unwrap_or_default());
        let is_at_risk = |seen: &Vec<u8>| !seen.is_empty() && *seen != left;
        if self.seen.as_ref().is_some_and(is_at_risk) {
            self.record(None)?;
        }
        Ok(())
    }

    fn record(&mut self, digest: Option<Vec<u8>>) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Standards {
                digest: digest.clone(),
            },
        )?;
        self.seen = Some(digest.unwrap_or_default());
        Ok(())
    }

    pub(super) fn moved(&mut self, folder: PathBuf) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Move {
                folder: folder.clone(),
                resume: None,
                host: None,
            },
        )?;
        self.cwd = folder;
        Ok(())
    }
    /// Only after a successful resume, transfer the new holds to the existing
    /// launch. Dropping the temporary preparation then releases only its scratch files.
    pub(super) fn refresh(
        &mut self,
        mut prepared: Chat<'_>,
        host: Option<String>,
        access: Option<app::Access>,
    ) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Move {
                folder: prepared.cwd.clone(),
                resume: Some(prepared.id),
                host: host.clone(),
            },
        )?;
        self.cwd.clone_from(&prepared.cwd);
        // A client that was still running can keep reading the copies it loaded first, so their
        // locks stay until the chat closes.
        self.locks.append(&mut prepared.locks);
        std::mem::swap(&mut self.settings, &mut prepared.settings);
        let rehosted = host.is_some() && host != self.host;
        if rehosted {
            self.host = host;
        }
        // Another host chat's access would send this one's handoffs to that chat's project, so
        // it goes even when the new host gave none.
        if access.is_some() || rehosted {
            self.listen(access)?;
        }
        Ok(())
    }

    pub(super) fn is_first(&self) -> bool {
        !matches!(self.progress, Progress::Started)
    }

    /// Whether the conversation holds a handoff's assignment that the client hasn't worked on.
    pub(super) fn is_assigned(&self) -> bool {
        self.assigned.is_some()
    }

    /// Keep the claim with the request. Dropping a refused request leaves the
    /// first turn available for a retry.
    pub(super) fn first_turn(&mut self, text: Option<&str>) -> Result<Option<FirstTurn>> {
        if !self.is_first() {
            return Ok(None);
        }
        // A withdrawal the store has yet to hear of would have it refuse this turn's handoff.
        self.record_assignment();
        let assigned_before = self.assigned;
        let reservation = self.reserve(text)?;
        Ok(Some(FirstTurn {
            reservation,
            assigned_before,
        }))
    }

    fn reserve(&mut self, text: Option<&str>) -> Result<Option<Reservation>> {
        // After an error the user may only ask the client to go on with what it already has.
        let Some(transfer) = text.and_then(handoff).or(self.assigned) else {
            return Ok(None);
        };

        let claim = RecipientClaim::take(
            &self.relay.installed.state,
            TypedUuid::from_untyped_uuid(transfer),
        )?
        .ok_or("another recipient is opening this handoff")?;
        let reservation = Reservation {
            transfer,
            folder: self.cwd.clone(),
            new_chat: matches!(self.progress, Progress::New),
            _claim: claim,
        };
        let kept = self.relay.request(self.id, reservation.action(false))?;
        if serde_json::from_value(kept)? {
            self.assigned = Some(transfer);
            self.recorded = self.assigned;
        }
        Ok(Some(reservation))
    }

    /// Take back a first turn whose message never reached the conversation, which then has only
    /// the assignment it had before.
    pub(super) fn withdraw(&mut self, turn: &FirstTurn) {
        self.assigned = turn.assigned_before;
        self.record_assignment();
    }

    /// Bring the store's assignment up to the conversation's. After a failed write, the store
    /// refuses the handoff the conversation does have, and a chat reopened from there would take
    /// the withdrawn one, so the next turn writes it again, and at the latest the chat's end.
    fn record_assignment(&mut self) {
        if self.recorded == self.assigned {
            return;
        }
        let transfer = self.assigned;
        match self.relay.request(self.id, Action::Assignment { transfer }) {
            Ok(_) => self.recorded = transfer,
            Err(error) => {
                eprintln!(
                    "tj: recording a withdrawn handoff: {}",
                    error.display_full()
                );
            }
        }
    }

    /// Record that the client took the first turn. The client works on a handoff from then on, so
    /// when TJ can't record it, the reservation comes back with the reason: dropping it would
    /// offer the same work to another recipient.
    pub(super) fn started(
        &mut self,
        turn: FirstTurn,
    ) -> std::result::Result<(), (Failure, Reservation)> {
        if let Some(reservation) = turn.reservation
            && let Err(error) = self.relay.request(self.id, reservation.action(true))
        {
            return Err((error, reservation));
        }
        self.progress = Progress::Started;
        Ok(())
    }

    /// Settle a handoff the client took under this chat's previous launch.
    pub(super) fn settle(&mut self, reservation: &Reservation) -> Result<()> {
        self.relay.request(self.id, reservation.action(true))?;
        self.progress = Progress::Started;
        Ok(())
    }
}

pub(super) fn handoff(text: &str) -> Option<Uuid> {
    app::message(text)
        .lines()
        .next()?
        .strip_prefix("TJ handoff ")?
        .parse()
        .ok()
}

pub(super) struct FirstTurn {
    reservation: Option<Reservation>,
    /// The assignment the conversation already had.
    assigned_before: Option<Uuid>,
}

impl FirstTurn {
    pub(super) fn has_handoff(&self) -> bool {
        self.reservation.is_some()
    }
}

/// Keep other recipients and cancellation out until the client answers. Dropping
/// this on a refused request or a broken pipe leaves the original offer intact.
pub(super) struct Reservation {
    transfer: Uuid,
    /// Where the chat was when it took the handoff, the only folder it can be recorded in.
    pub(super) folder: PathBuf,
    new_chat: bool,
    _claim: RecipientClaim,
}

impl Reservation {
    fn action(&self, commit: bool) -> Action {
        Action::Handoff {
            transfer: self.transfer,
            new_chat: self.new_chat,
            commit,
        }
    }
}
impl Drop for Chat<'_> {
    fn drop(&mut self) {
        // The app can take minutes to answer a handoff this chat sent, and may need another chat
        // of this relay first.
        if let Some(listener) = self.listener.take() {
            self.relay.finish_later(listener.stop());
        }
        // Only an open launch can change its conversation's assignment.
        self.record_assignment();
        self.relay.close(self.id);
    }
}
