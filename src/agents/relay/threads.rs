//! Binds app conversations to trusted folders and tracks their turns across starts and resumes.

use super::{
    Failure, Relay, Result, Settings,
    chat::{self, Chat, FirstTurn, Reservation},
};
use crate::{agents::trust::ResolvedFolder, app, worktree::Worktree};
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

    fn resume(self) -> Option<Uuid> {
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
        "this chat loaded another project's standards. Resume it in {} to load that project's, or open a new chat there",
        .0.display()
    )]
    OtherProject(PathBuf),
    #[error(
        "Codex or Claude has started this handoff but TJ couldn't record who took it: {0}. Reopen this chat to try again"
    )]
    Unrecorded(Failure),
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
            Running { chat, admitted }
        };
        if let Some(reservation) = self.unrecorded.get(&id) {
            running
                .chat
                .settle(reservation)
                .map_err(Refusal::Unrecorded)?;
            self.unrecorded.remove(&id);
        }
        self.live.insert(id, running);
        Ok(())
    }

    pub(in crate::agents) fn folder(&self, id: Uuid) -> Option<&Path> {
        self.live.get(&id).map(|running| running.chat.cwd.as_path())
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

    pub(in crate::agents) fn turn<'t>(
        &mut self,
        id: Uuid,
        cwd: Option<&Path>,
        mut texts: impl Iterator<Item = &'t str>,
    ) -> Result<Option<Update>> {
        let running = self.live.get_mut(&id).ok_or(Refusal::Unbound)?;
        let folder = running.changed_folder(cwd)?;
        let chat = &mut running.chat;
        let text = texts.next();
        if folder.as_ref().is_some_and(|f| f.destination != chat.cwd)
            && chat.is_first()
            && text
                .into_iter()
                .chain(texts)
                .any(|s| chat::handoff(s).is_some())
        {
            return Err("open the handoff in its intended folder".into());
        }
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
            self.unrecorded.insert(thread, reservation);
            self.live.remove(&thread);
            return Err(Refusal::Unrecorded(error).into());
        }
        if let Some(text) = standards {
            running.chat.delivered(&text)?;
        }
        Ok(())
    }

    pub(in crate::agents) fn close(&mut self, id: Uuid) {
        self.live.remove(&id);
    }

    /// Release live launches first, then discard unanswered requests before joining workers.
    pub(in crate::agents) fn shutdown(&mut self, discard: impl FnOnce()) {
        let listeners: Vec<_> = self
            .live
            .values_mut()
            .filter_map(|running| running.chat.stop_listening())
            .collect();
        self.live.clear();
        discard();
        drop(listeners);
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
        // The client loaded its plugins for the checkout it opened in, and a turn can't change
        // them. Opening a chat is what reads another checkout's selection.
        if folder.destination != self.chat.cwd
            && root(&folder.destination)? != root(&self.chat.cwd)?
        {
            return Err(Refusal::OtherProject(folder.destination).into());
        }
        Ok(Some(folder))
    }
}

/// The top folder of the checkout `folder` is in, whose files select its standards.
fn root(folder: &Path) -> Result<Option<PathBuf>> {
    Ok(Worktree::discover_if_in_git(folder)?.map(|tree| tree.root().to_path_buf()))
}

impl Drop for Threads<'_> {
    fn drop(&mut self) {
        self.shutdown(|| {});
    }
}
