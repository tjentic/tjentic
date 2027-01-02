//! Binds app conversations to trusted folders and tracks their turns across starts and resumes.

use super::{
    Failure, Relay, Result, Settings,
    chat::{self, Chat, FirstTurn, Reservation},
};
use crate::{agents::trust::ResolvedFolder, app, domain::session::restart};
use display_full_error::DisplayFullErrorExt as _;
use easy_ext::ext;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(in crate::agents) enum Origin {
    New,
    Resume(Uuid),
    Fork(Uuid),
}

impl Origin {
    pub(in crate::agents) fn original(self) -> Option<Uuid> {
        match self {
            Self::New => None,
            Self::Resume(id) | Self::Fork(id) => Some(id),
        }
    }

    pub(in crate::agents) fn resume(self) -> Option<Uuid> {
        match self {
            Self::Resume(id) => Some(id),
            Self::New | Self::Fork(_) => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error("open this thread through TJ before starting a turn")]
    Unbound,
    #[error("the client resumed another conversation")]
    OtherThread,
    #[error("the client opened another folder")]
    OtherFolder,
    #[error(
        "Codex or Claude has started this handoff but TJ couldn't record who took it: {}. Reopen this chat in {} to try again",
        .why.display_full(),
        .folder.display()
    )]
    Unrecorded { folder: PathBuf, why: Failure },
}

/// A prepared conversation owns its leases until it binds or the request is discarded.
pub(in crate::agents) struct Opening<'a> {
    chat: Chat<'a>,
    admitted: ResolvedFolder,
    resume: Option<Uuid>,
}

impl<'a> Opening<'a> {
    pub(in crate::agents) fn prepare(
        relay: &'a Relay,
        folder: &Path,
        origin: Origin,
    ) -> Result<Self> {
        let resume = origin.resume();
        let chat = Chat::prepare(relay, folder, resume, origin.original())?;
        let admitted = ResolvedFolder::new(folder)?;
        if admitted.destination != chat.cwd {
            return Err(Refusal::OtherFolder.into());
        }
        Ok(Self {
            chat,
            admitted,
            resume,
        })
    }

    pub(in crate::agents) fn resumes(&self, id: Uuid) -> bool {
        self.resume == Some(id)
    }

    /// Save a file only this user can read, which goes when the conversation closes.
    pub(in crate::agents) fn keep(&self, name: &str, contents: &str) -> Result<PathBuf> {
        self.chat.keep(name, contents)
    }

    // Trust or a parent link can change while preparation waits in a queue.
    pub(in crate::agents) fn settings(&self) -> Result<&Settings> {
        if !self.admitted.still_current()? {
            return Err(Refusal::OtherFolder.into());
        }
        self.chat.relay.trust.require_resolved(&self.admitted)?;
        Ok(&self.chat.settings)
    }
}

#[derive(Default)]
pub(in crate::agents) struct Threads<'a> {
    live: HashMap<Uuid, Running<'a>>,
    /// Handoffs a client started but TJ couldn't record. Each stays reserved while the client
    /// may be working on it, until its own chat reopens or the relay ends.
    unrecorded: HashMap<Uuid, Reservation>,
}

struct Running<'a> {
    chat: Chat<'a>,
    admitted: ResolvedFolder,
    /// Why its last restart failed, where that did.
    failed: Option<String>,
}

#[ext(ValueExt)]
impl Value {
    /// Put `to` in place of `from` in the first text it holds that has it: whether one did.
    fn reword(&mut self, from: &str, to: &str) -> bool {
        match self {
            Self::String(text) if text.contains(from) => {
                *text = text.replace(from, to);
                true
            }
            Self::Array(values) => values.iter_mut().any(|value| value.reword(from, to)),
            Self::Object(fields) => fields.values_mut().any(|value| value.reword(from, to)),
            _ => false,
        }
    }
}

/// Keep the exact standards sent and the handoff claim with the request until its reply.
pub(in crate::agents) struct Update {
    thread: Uuid,
    folder: Option<ResolvedFolder>,
    first: Option<FirstTurn>,
    standards: Option<String>,
}

impl Update {
    pub(in crate::agents) fn thread(&self) -> Uuid {
        self.thread
    }

    pub(in crate::agents) fn only_standards(&self) -> bool {
        self.standards.is_some() && self.first.is_none() && self.folder.is_none()
    }

    pub(in crate::agents) fn has_handoff(&self) -> bool {
        self.first.as_ref().is_some_and(FirstTurn::has_handoff)
    }

    pub(in crate::agents) fn standards(&self) -> Option<&str> {
        self.standards.as_deref()
    }
}

impl<'a> Threads<'a> {
    pub(in crate::agents) fn opened(
        &mut self,
        opening: Opening<'a>,
        reply: Result<(Uuid, PathBuf)>,
        host: Option<String>,
        access: Option<app::Access>,
    ) -> Result<()> {
        // Even a malformed success makes the old placement unsafe to reuse.
        let Opening {
            mut chat,
            admitted,
            resume,
        } = opening;
        let previous = resume.and_then(|id| self.live.remove(&id));
        let (id, cwd) = reply?;
        if resume.is_some_and(|expected| expected != id) {
            return Err(Refusal::OtherThread.into());
        }
        if !cwd.is_absolute()
            || dunce::canonicalize(cwd)? != chat.cwd
            || !admitted.still_current()?
        {
            return Err(Refusal::OtherFolder.into());
        }
        let mut running = if let Some(mut running) = previous {
            running.chat.refresh(chat, host, access)?;
            running.admitted = admitted;
            running
        } else {
            if self.live.contains_key(&id) {
                return Err("the client returned an existing conversation".into());
            }
            chat.bind(id, host, access)?;
            Running {
                chat,
                admitted,
                failed: None,
            }
        };
        if let Some(reservation) = self.unrecorded.get(&id) {
            running
                .chat
                .settle(reservation)
                .map_err(|why| Refusal::Unrecorded {
                    folder: reservation.folder.clone(),
                    why,
                })?;
            self.unrecorded.remove(&id);
        }
        self.live.insert(id, running);
        Ok(())
    }

    pub(in crate::agents) fn folder(&self, id: Uuid) -> Option<&Path> {
        self.live.get(&id).map(|running| running.chat.cwd.as_path())
    }

    /// The standards the project of `id` selects now.
    pub(in crate::agents) fn standards(&self, id: Uuid) -> Option<&str> {
        self.live.get(&id)?.chat.settings.standards.as_deref()
    }

    /// Record that a compaction left `standards` as the only ones in the history of `id`.
    pub(in crate::agents) fn compacted(&mut self, id: Uuid, standards: Option<&str>) -> Result<()> {
        let running = self.live.get_mut(&id);
        running.map_or(Ok(()), |running| running.chat.compacted(standards))
    }

    /// Whether the next turn of `id` has to bring standards that changed since the last one.
    pub(in crate::agents) fn awaits_standards(&self, id: Uuid) -> bool {
        self.live
            .get(&id)
            .is_some_and(|running| running.chat.undelivered().is_some())
    }

    pub(in crate::agents) fn listen(
        &mut self,
        id: Uuid,
        access: Option<app::Access>,
    ) -> Result<()> {
        self.live
            .get_mut(&id)
            .ok_or(Refusal::Unbound)?
            .chat
            .listen(access)
    }

    pub(in crate::agents) fn relocate(
        &self,
        id: Uuid,
        cwd: Option<&Path>,
    ) -> Result<Option<Update>> {
        let running = self.live.get(&id).ok_or(Refusal::Unbound)?;
        Ok(running.changed_folder(cwd)?.map(|folder| Update {
            thread: id,
            folder: Some(folder),
            first: None,
            standards: None,
        }))
    }

    /// Take a message of `texts` for the chat `id`, which is its next turn, or joins or follows the
    /// one that runs.
    pub(in crate::agents) fn turn<'t>(
        &mut self,
        id: Uuid,
        cwd: Option<&Path>,
        mut texts: impl Iterator<Item = &'t str>,
        is_next: bool,
    ) -> Result<Option<Update>> {
        let running = self.live.get_mut(&id).ok_or(Refusal::Unbound)?;
        let folder = running.changed_folder(cwd)?;
        let chat = &mut running.chat;
        let text = texts.next();
        if folder.as_ref().is_some_and(|f| f.destination != chat.cwd)
            && chat.is_first()
            && (chat.is_assigned() || text.into_iter().chain(texts).any(offers_handoff))
        {
            return Err("open the handoff in its intended folder".into());
        }
        chat.went_on(is_next);
        let first = chat.first_turn(text)?;
        let standards = chat.begin_delivery()?;
        if first.is_none() && standards.is_none() && folder.is_none() {
            return Ok(None);
        }
        Ok(Some(Update {
            thread: id,
            folder,
            first,
            standards,
        }))
    }

    /// The text of the skills that `message` needs and the agent of `id` hasn't had. They count as
    /// had once it is [`Self::heard`].
    pub(in crate::agents) fn hear(&self, id: Uuid, message: &str) -> Option<String> {
        let chat = &self.live.get(&id)?.chat;
        chat.hook(id, |hook| hook.hear(message))
    }

    /// The client of `id` took the text that [`Self::hear`] gave for `message`.
    pub(in crate::agents) fn heard(&self, id: Uuid, message: &str) {
        if let Some(running) = self.live.get(&id) {
            running.chat.hook(id, |hook| hook.heard(message));
        }
    }

    /// Every step of a reply of `id` is answered.
    pub(in crate::agents) fn answered(&self, id: Uuid) {
        if let Some(running) = self.live.get(&id) {
            running.chat.hook(id, |hook| hook.answered());
        }
    }

    /// The changed standards of `id` to bring outside a turn of the app's, if any.
    pub(in crate::agents) fn deliver(&mut self, id: Uuid) -> Result<Option<Update>> {
        let Some(running) = self.live.get_mut(&id) else {
            return Ok(None);
        };
        Ok(running.chat.begin_delivery()?.map(|standards| Update {
            thread: id,
            folder: None,
            first: None,
            standards: Some(standards),
        }))
    }

    pub(in crate::agents) fn confirm(&mut self, update: Update, reply: Result<()>) -> Result<()> {
        let Update {
            thread,
            folder,
            first,
            standards,
        } = update;
        if let Some(folder) = folder {
            // A malformed success or a failed store write leaves the placement uncertain.
            let mut running = self.live.remove(&thread).ok_or(Refusal::Unbound)?;
            reply?;
            if !folder.still_current()? {
                return Err(Refusal::OtherFolder.into());
            }
            if folder.destination != running.chat.cwd {
                running.chat.moved(folder.destination.clone())?;
            }
            running.admitted = folder;
            self.live.insert(thread, running);
        } else {
            reply?;
        }
        let running = self.live.get_mut(&thread).ok_or(Refusal::Unbound)?;
        if let Some(first) = first
            && let Err((error, reservation)) = running.chat.started(first)
        {
            let folder = reservation.folder.clone();
            self.unrecorded.insert(thread, reservation);
            self.live.remove(&thread);
            return Err(Refusal::Unrecorded { folder, why: error }.into());
        }
        // The client is on the turn already, so an error here would have the user send it again.
        // Without the record, the next turn brings the same standards once more.
        if let Some(text) = standards
            && let Err(error) = running.chat.delivered(&text)
        {
            eprintln!(
                "tj: recording this chat's standards: {}",
                error.display_full()
            );
        }
        Ok(())
    }

    /// Take `update` back, whose message the client dropped before any turn ran it.
    pub(in crate::agents) fn withdraw(&mut self, update: &Update) {
        if let Some(running) = self.live.get_mut(&update.thread)
            && let Some(first) = &update.first
        {
            running.chat.withdraw(first);
        }
    }

    /// The conversations whose client the relay is to open again, once no turn of theirs runs.
    pub(in crate::agents) fn due(&self) -> impl Iterator<Item = Uuid> {
        let live = self.live.iter();
        live.filter_map(|(id, running)| running.chat.is_due().then_some(*id))
    }

    /// Record that the restart of `id` was done, or why its client stayed open as it was.
    pub(in crate::agents) fn restarted(&mut self, id: Uuid, reply: Result<()>) {
        if let Some(running) = self.live.get_mut(&id) {
            let failed = reply.err().map(|error| error.display_full().to_string());
            running.failed.clone_from(&failed);
            running.chat.restarted(failed);
        }
    }

    /// Have `content`, the app's message for `id`, say that the chat's restart failed, where the app
    /// took the message that it was done before TJ tried it: whether that changed it.
    pub(in crate::agents) fn correct(&mut self, id: Uuid, content: &mut Value) -> bool {
        let Some(running) = self.live.get_mut(&id) else {
            return false;
        };
        // One the app does itself is done once its message comes.
        if running.chat.is_due_by_app() {
            running.failed = None;
        }
        let failed = running.failed.as_ref();
        failed.is_some_and(|why| content.reword(restart::CONTINUE, &restart::undone(why)))
    }

    pub(in crate::agents) fn close(&mut self, id: Uuid) {
        self.live.remove(&id);
    }

    /// Close `id` while its turn runs on, in which a compaction would leave `standards` as the only
    /// ones in its history.
    pub(in crate::agents) fn close_running(&mut self, id: Uuid, standards: Option<&str>) {
        if let Some(mut running) = self.live.remove(&id)
            && let Err(error) = running.chat.closing(standards)
        {
            eprintln!(
                "tj: recording this chat's standards: {}",
                error.display_full()
            );
        }
    }

    /// Release live launches first, then discard unanswered requests.
    pub(in crate::agents) fn shutdown(&mut self, discard: impl FnOnce()) {
        self.live.clear();
        discard();
    }
}

impl Running<'_> {
    fn changed_folder(&self, cwd: Option<&Path>) -> Result<Option<ResolvedFolder>> {
        let given = cwd.unwrap_or(&self.admitted.given);
        let folder = ResolvedFolder::new(given)?;
        if self.admitted.same_as(&folder) {
            return Ok(None);
        }
        if cwd.is_none() && folder.destination != self.chat.cwd {
            return Err(Refusal::OtherFolder.into());
        }
        self.chat.relay.trust.require_resolved(&folder)?;
        // The chat keeps the plugins and standards it started with, wherever it moves. Opening it
        // again is what reads another project's selection.
        Ok(Some(folder))
    }
}

impl Drop for Threads<'_> {
    fn drop(&mut self) {
        self.shutdown(|| {});
    }
}

/// Whether `text` starts with a handoff for the chat that gets it.
pub(in crate::agents) fn offers_handoff(text: &str) -> bool {
    chat::handoff(text).is_some()
}
