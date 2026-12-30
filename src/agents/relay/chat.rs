//! Keeps a conversation's plugin leases and handoff claim tied to its session as the app opens
//! or moves it.

use super::{Action, Failure, Prepared, Relay, Result, Settings, digest};
use crate::{
    app, folders::PathExt as _, plugins::revisions::copies, session::startup::RecipientClaim,
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) struct Chat<'a> {
    pub(super) relay: &'a Relay,
    id: Uuid,
    pub(super) cwd: PathBuf,
    pub(super) settings: Settings,
    /// A shared lock for each plugin copy the client may still read, by the copy's folder.
    locks: BTreeMap<PathBuf, File>,
    seen: Option<Vec<u8>>,
    listener: Option<app::socket::Listener>,
    /// The host's own ID for this chat, whose access the listener holds.
    host: Option<String>,
    progress: Progress,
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
            progress: if resume.is_some() || history.is_some() {
                Progress::WithHistory
            } else {
                Progress::New
            },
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
        } = serde_json::from_value(reply)?;
        chat.seen = seen;
        chat.settings = settings;
        chat.cwd = cwd;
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

    /// Save `contents` as `name` where only this user can read it, until the chat closes.
    pub(super) fn keep(&self, name: &str, contents: &str) -> Result<PathBuf> {
        let folder = self
            .relay
            .installed
            .state
            .join("launches")
            .join(self.id.to_string());
        folder.create_private()?;
        let file = folder.join(name);
        fs::write(&file, contents)?;
        Ok(file)
    }

    pub(super) fn listen(&mut self, access: Option<app::Access>) -> Result<()> {
        // Release the previous socket before binding the replacement.
        self.listener.take();
        let (installed, id) = (self.relay.installed.clone(), self.id);
        self.listener = app::socket::listen(id, access, move |transfer| {
            let offer = installed.request(id, Action::Offer { transfer })?;
            Ok(serde_json::from_value(offer)?)
        })?;
        Ok(())
    }

    /// Dropping the returned listener waits for a handoff already in flight.
    pub(super) fn stop_listening(&mut self) -> Option<app::socket::Listener> {
        self.listener.take().inspect(app::socket::Listener::stop)
    }

    pub(super) fn begin_delivery(&mut self) -> Result<Option<String>> {
        let Some(text) = &self.settings.standards else {
            return Ok(None);
        };
        if self.seen.as_ref() == Some(&digest(text)) {
            return Ok(None);
        }
        let replacement = text.clone();
        // The client may write the new instructions to history even if its reply
        // never arrives. A later resume must then send whichever selection is current.
        if self.seen.is_some() {
            self.record(None)?;
        }
        Ok(Some(replacement))
    }

    pub(super) fn delivered(&mut self, text: &str) -> Result<()> {
        self.record(Some(digest(text)))
    }

    fn record(&mut self, digest: Option<Vec<u8>>) -> Result<()> {
        self.relay.request(
            self.id,
            Action::Standards {
                digest: digest.clone(),
            },
        )?;
        self.seen = digest;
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

    /// Keep the claim with the request. Dropping a refused request leaves the
    /// first turn available for a retry.
    pub(super) fn first_turn(&self, text: Option<&str>) -> Result<Option<FirstTurn>> {
        if !self.is_first() {
            return Ok(None);
        }
        let reservation = self.reserve(text)?;
        Ok(Some(FirstTurn { reservation }))
    }

    fn reserve(&self, text: Option<&str>) -> Result<Option<Reservation>> {
        let Some(transfer) = text.and_then(handoff) else {
            return Ok(None);
        };

        let claim = RecipientClaim::take(
            &self.relay.installed.state,
            TypedUuid::from_untyped_uuid(transfer),
        )?
        .ok_or("another recipient is opening this handoff")?;
        let reservation = Reservation {
            transfer,
            new_chat: matches!(self.progress, Progress::New),
            _claim: claim,
        };
        self.relay.request(self.id, reservation.action(false))?;
        Ok(Some(reservation))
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
        // A pending handoff can outlast the next relay's resume deadline.
        // Record the close before dropping the listener joins its worker.
        let listener = self.stop_listening();
        self.relay.close(self.id);
        drop(listener);
    }
}
