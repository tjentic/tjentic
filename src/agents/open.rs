//! Which open session a command is about: the one that runs it, or one a person names.

use chrono::{DateTime, Utc};
use newtype_uuid::TypedUuid;
use strum::VariantArray as _;
use thiserror::Error;
use uuid::Uuid;

use super::records::{self, Last};
use crate::{
    domain::{
        client::Client,
        item::handoff::Transfer,
        lane::Setting,
        session::{
            Handle, Launch,
            restart::{
                Reason, Restart,
                ports::{Restarts as _, SaveError},
            },
        },
        tracker::Reference,
    },
    folders::Folders,
    processes::{Ancestor, Table},
    sqlite::{ReadError, StorageError, Store},
};

/// A session a client has open, as it is now.
#[derive(Debug, Clone)]
pub struct Session {
    conversation: Handle,
    launch: Option<Launch>,
}

/// Which open session it is couldn't be told.
#[derive(Debug, Error)]
pub enum FindError {
    /// The launches couldn't be read.
    #[error(transparent)]
    Launches(#[from] ReadError),
    /// What its client has open couldn't be read.
    #[error(transparent)]
    Records(#[from] records::ReadError),
    /// Which conversations its tab has had couldn't be read or noted.
    #[error("cannot tell which conversations this session's tab has had")]
    Had(#[from] StorageError),
}

/// No `tj` of this version runs the session's tab, so nothing can be done there.
#[derive(Debug, Error)]
pub enum TabError {
    /// TJ didn't start its client.
    #[error(
        "TJ didn't open this session's tab, so it can't restart it or start a subagent for it: \
         close it, then run tj recover {0}"
    )]
    Unlaunched(Uuid),
    /// Its `tj` is from before restarts and subagents, or can't use the store any more.
    #[error(
        "this session's tab runs the tj from before the last update, which can't restart it or \
         start a subagent for it: close it, then run tj recover {0}"
    )]
    Outdated(Uuid),
    /// The launches couldn't be read.
    #[error(transparent)]
    Launches(#[from] ReadError),
}

/// A session can't start work or restart.
#[derive(Debug, Error)]
pub enum InsideError {
    /// The user opened its conversation inside a client that TJ started on another.
    #[error(
        "this conversation was opened inside {}, so TJ would go on with the one it opened there \
         itself: close it, then run tj recover {id}",
        .client.product()
    )]
    Inside {
        /// The client.
        client: Client,
        /// The conversation.
        id: Uuid,
    },
    /// Which conversation TJ opened couldn't be told.
    #[error(transparent)]
    Records(#[from] records::ReadError),
}

/// A session can't have an item.
#[derive(Debug, Error)]
pub enum ItemError {
    /// It is a copy of the one that owns it.
    #[error(
        "session {owner} owns {item}, and this conversation is a copy of that one, made for \
         another task: the item stays there"
    )]
    Originals {
        /// The item.
        item: Reference,
        /// Its owner's conversation ID.
        owner: Uuid,
    },
    /// What it is a copy of couldn't be told.
    #[error(transparent)]
    Find(#[from] FindError),
}

/// The session can't be restarted.
#[derive(Debug, Error)]
pub enum RestartError {
    /// It is a subagent, which does one task to its end.
    #[error("a subagent can't be restarted")]
    Subagent,
    /// Its conversation isn't the one TJ opened.
    #[error(transparent)]
    Inside(#[from] InsideError),
    /// No `tj` of this version runs its tab.
    #[error(transparent)]
    Tab(#[from] TabError),
    /// The restart couldn't be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

impl Session {
    /// The one that has `conversation` open, under `launch` when TJ started it.
    pub(super) fn new(conversation: Handle, launch: Option<Launch>) -> Self {
        Self {
            conversation,
            launch,
        }
    }

    /// The session that calls. Its client named the conversation `named` when it started this
    /// process, which `/clear` leaves behind in a tool server it started before.
    pub fn calling(named: Handle, folders: &Folders, store: &mut Store) -> Result<Self, FindError> {
        let above = Ancestor::all();
        let pids: Vec<u32> = above.iter().map(|process| process.pid).collect();
        let client = named.client();
        let open = records::of(client, folders)
            .map_err(records::ReadError::from)?
            .open_in(&pids);
        let session = Self {
            conversation: open.map_or(named, |id| Handle::new(client, id)),
            launch: Self::launches(store)?.under(&above),
        };
        session.note(folders, store)?;
        Ok(session)
    }

    /// Note that its tab has its conversation, unless that belongs to another tab. Where that
    /// can't be told now, a later call notes it.
    fn note(&self, folders: &Folders, store: &mut Store) -> Result<(), StorageError> {
        let Some(launch) = self.own_launch() else {
            return Ok(());
        };
        let tab = launch.wrapper();
        // Most calls aren't the first, and those needn't wait for whoever writes.
        if store.has_had(tab, self.conversation)? || self.refuse_inside(folders).is_err() {
            return Ok(());
        }
        store.note_caller(tab, self.conversation)
    }

    /// Whether it goes on with what `conversation` began: that is its own, or one that its tab had
    /// before and that no client is seen to have open any more, as after `/clear`. A conversation
    /// opened inside a client that TJ opened on another goes on with none but its own.
    pub fn follows(
        &self,
        conversation: Handle,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<bool, FindError> {
        if conversation == self.conversation {
            return Ok(true);
        }
        let Some(launch) = self.own_launch() else {
            return Ok(false);
        };
        if !store.has_had(launch.wrapper(), conversation)? {
            return Ok(false);
        }
        match self.refuse_inside(folders) {
            Ok(()) => Ok(Self::showing(conversation, folders, store)?.is_none()),
            Err(InsideError::Inside { .. }) => Ok(false),
            Err(InsideError::Records(error)) => Err(error.into()),
        }
    }

    /// Whether it offered `transfer`, or goes on with the conversation that did.
    pub fn offered(
        &self,
        transfer: &Transfer,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<bool, FindError> {
        let Some(sender) = transfer.sender() else {
            return Ok(false);
        };
        let sender = Handle::new(self.conversation.client(), sender);
        self.follows(sender, folders, store)
    }

    /// The session whose client has the conversation `id` open, if one does. Of Codex's, only
    /// those TJ started can be told.
    pub fn named(
        id: Uuid,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<Option<Self>, FindError> {
        for &client in Client::VARIANTS {
            if let Some(session) = Self::showing(Handle::new(client, id), folders, store)? {
                return Ok(Some(session));
            }
        }
        Ok(None)
    }

    /// The session that has `conversation` open, as [`Session::named`] finds it.
    pub fn showing(
        conversation: Handle,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<Option<Self>, FindError> {
        let launches = Self::launches(store)?;
        let mut records =
            records::of(conversation.client(), folders).map_err(records::ReadError::from)?;
        Ok(records.session(conversation.native_id(), &launches)?)
    }

    fn launches(store: &mut Store) -> Result<Launches, ReadError> {
        let mut launches = store.open_launches()?;
        launches.retain(|launch| launch.wrapper().is_running(&Table).unwrap_or(false));
        Ok(Launches(launches))
    }

    /// The conversation its client has open.
    pub fn conversation(&self) -> Handle {
        self.conversation
    }

    /// The launch it runs under, unless it was opened without TJ.
    pub fn launch(&self) -> Option<&Launch> {
        self.launch.as_ref()
    }

    /// The model and effort its conversation last ran with, where its client's history says.
    pub fn running(&self, folders: &Folders) -> Result<Option<Setting>, records::ReadError> {
        Ok(Last::of(self.conversation, folders)?.setting)
    }

    /// Refuse it `item` when that belongs to a conversation it is a copy of, or that one is, and
    /// so on: its history says the item's work is its own.
    pub fn may_have(
        &self,
        folders: &Folders,
        store: &mut Store,
        item: &Reference,
    ) -> Result<(), ItemError> {
        let Some(owner) = store.item_owner(item).map_err(FindError::Launches)? else {
            return Ok(());
        };
        if self.originals(folders, store)?.contains(&owner) {
            return Err(ItemError::Originals {
                item: item.clone(),
                owner: owner.native_id(),
            });
        }
        Ok(())
    }

    /// The conversations it descends from as a copy, the nearest first.
    fn originals(&self, folders: &Folders, store: &mut Store) -> Result<Vec<Handle>, FindError> {
        let known = store.originals(self.conversation)?;
        // What a client's launch opened may be recorded only once the client exits.
        let unbound = self
            .launch
            .as_ref()
            .filter(|launch| known.is_empty() && launch.session().is_none());
        let Some(launch) = unbound else {
            return Ok(known);
        };
        let Some(original) = launch.placement().copy_of else {
            return Ok(known);
        };
        let copy = records::of(self.conversation.client(), folders)
            .map_err(records::ReadError::from)?
            .opened_by(launch)?;
        if copy != Some(self.conversation.native_id()) {
            return Ok(known);
        }
        let mut originals = vec![original];
        originals.extend(store.originals(original)?);
        Ok(originals)
    }

    /// Have it restart between two turns, for `reason`, asked for at `now`: the restart it is
    /// due, which may be one asked for before.
    pub fn restart(
        &self,
        folders: &Folders,
        store: &mut Store,
        reason: Reason,
        now: DateTime<Utc>,
    ) -> Result<Restart, RestartError> {
        if self.is_subagent() {
            return Err(RestartError::Subagent);
        }
        self.refuse_inside(folders)?;
        let restart = Restart::new(self.tab(store)?.id(), self.conversation, reason);
        Ok(store.ask(&restart, now)?)
    }

    /// Refuse a conversation the user opened inside the client TJ started on another, as Codex's
    /// own `/resume` and `/fork` do: what the tab's `tj` does would be done to that other one.
    pub fn refuse_inside(&self, folders: &Folders) -> Result<(), InsideError> {
        let Some(launch) = self.own_launch() else {
            return Ok(());
        };
        let (client, id) = (self.conversation.client(), self.conversation.native_id());
        let mut records = records::of(client, folders).map_err(records::ReadError::from)?;
        if records.is_of(id, launch)? {
            Ok(())
        } else {
            Err(InsideError::Inside { client, id })
        }
    }

    /// Its launch, whose `tj` can restart it in its tab and start subagents for it.
    pub fn tab(&self, store: &mut Store) -> Result<&Launch, TabError> {
        let id = self.conversation.native_id();
        let launch = self.own_launch().ok_or(TabError::Unlaunched(id))?;
        let mut outdated = store.launches_before_update()?.into_iter();
        if outdated.any(|before| before.id() == launch.id()) {
            return Err(TabError::Outdated(id));
        }
        Ok(launch)
    }

    /// Its launch, unless that opened another client, whose agent then started this one.
    fn own_launch(&self) -> Option<&Launch> {
        let launch = self.launch.as_ref();
        launch.filter(|launch| launch.placement().client == self.conversation.client())
    }

    /// Whether another session's agent started it.
    pub fn is_subagent(&self) -> bool {
        let launch = self.launch.as_ref();
        launch.is_some_and(|launch| launch.placement().parent.is_some())
    }

    /// The ID of its launch.
    pub fn launch_id(&self) -> Option<TypedUuid<Launch>> {
        self.launch.as_ref().map(Launch::id)
    }
}

/// The launches whose `tj` runs.
pub(super) struct Launches(Vec<Launch>);

impl Launches {
    /// The one that the nearest of the processes `above` belongs to.
    pub(super) fn under(&self, above: &[Ancestor]) -> Option<Launch> {
        above.iter().find_map(|process| {
            let mut launches = self.0.iter();
            launches
                .find(|launch| launch.wrapper().pid() == process.pid)
                .cloned()
        })
    }

    /// Those that opened `client`.
    pub(super) fn of(&self, client: Client) -> impl Iterator<Item = &Launch> {
        let launches = self.0.iter();
        launches.filter(move |launch| launch.placement().client == client)
    }
}
