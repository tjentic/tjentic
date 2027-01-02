//! Which open session a command is about: the one that runs it, or one a person names.

use std::path::Path;

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::TypedUuid;
use strum::VariantArray as _;
use thiserror::Error;
use uuid::Uuid;

use crate::{
    agents::{
        records::{self, Last},
        relay,
    },
    app,
    domain::{
        client::Client,
        item::handoff::Transfer,
        lane::{Lane, Setting, stage::Stage},
        session::{
            Handle, Launch, Wrapper,
            restart::{
                Reason, Restart, State,
                ports::{Restarts as _, SaveError},
            },
        },
        tracker::Reference,
    },
    folders::{Folders, UnknownError},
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
    /// Its app's relay is from before the last update.
    #[error(
        "chat {0} opened before the last update of tj, which can't open it again or start a \
         subagent for it: quit its app and open it again, then go on here"
    )]
    OutdatedChat(Uuid),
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
    /// The folder its chat's relay listens in isn't known.
    #[error(transparent)]
    Folder(#[from] UnknownError),
    /// Its chat's relay didn't take it.
    #[error("this chat can't restart")]
    Chat(#[from] app::OpenError),
}

impl Session {
    /// The one that has `conversation` open, under `launch` when TJ started it.
    pub(crate) fn new(conversation: Handle, launch: Option<Launch>) -> Self {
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
        let mut session = Self {
            conversation: named,
            launch: Self::launches(store)?.under(&above, named),
        };
        // A Claude that the tab's agent runs without a screen records nothing, so the nearest that
        // does is the tab's own, which never had its conversation.
        let is_tab_s = match session.own_launch() {
            Some(launch) => store.has_had(launch.wrapper(), named)?,
            None => true,
        };
        if let Some(open) = open.filter(|_| is_tab_s) {
            session.conversation = Handle::new(client, open);
        }
        session.note(folders, store)?;
        Ok(session)
    }

    /// Note that its tab has its conversation, unless that belongs to another tab. Where that
    /// can't be told now, a later call notes it.
    fn note(&self, folders: &Folders, store: &mut Store) -> Result<(), FindError> {
        let Some(launch) = self.own_launch() else {
            return Ok(());
        };
        let tab = launch.wrapper();
        // Most calls aren't the first, and those needn't wait for whoever writes.
        if store.had_last(tab, self.conversation)?
            || !self.is_shown(launch, folders).unwrap_or(false)
        {
            return Ok(());
        }
        Ok(store.note_caller(tab, self.conversation, Utc::now())?)
    }

    /// The `tj` process of its tab, where what that tab [had](Store::had) before is its own: not in
    /// a client started inside the tab's, nor in an app's chat, whose relay may serve others.
    fn own_tab(&self, folders: &Folders) -> Result<Option<Wrapper>, records::ReadError> {
        Ok(match self.tab_launch() {
            Some(launch) if self.is_shown(launch, folders)? => Some(launch.wrapper()),
            _ => None,
        })
    }

    /// The same, for a Claude that the process `starter` started.
    pub fn tab_of(&self, starter: u32) -> Option<Wrapper> {
        let tab = self.tab_launch().map(Launch::wrapper);
        tab.filter(|tab| tab.pid() == starter)
    }

    /// The launch of the tab it runs in, unless that is an app's relay.
    fn tab_launch(&self) -> Option<&Launch> {
        self.own_launch().filter(|_| !self.is_relayed())
    }

    /// Whether it goes on with what `conversation` began: that is its own, or one that its tab was
    /// the last to have, before a restart too, and that no client is seen to have open any more, as
    /// after `/clear`.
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
        Ok(store.had_last(launch.wrapper(), conversation)?
            && self.own_tab(folders)?.is_some()
            && Self::showing(conversation, folders, store)?.is_none())
    }

    /// Whether the client that `launch`, its own, opened shows its conversation, rather than one
    /// that the tab's agent or the user started inside that.
    fn is_shown(&self, launch: &Launch, folders: &Folders) -> Result<bool, records::ReadError> {
        records::of(self.conversation.client(), folders)?
            .is_shown(self.conversation.native_id(), launch)
    }

    /// Which session it changes `item` as: the one that owns the item where it goes on with that
    /// one's work, otherwise itself.
    pub fn acts_as(
        &self,
        item: &Reference,
        folders: &Folders,
        store: &mut Store,
    ) -> Result<Handle, FindError> {
        match store.item_owner(item)? {
            Some(owner) if self.follows(owner, folders, store)? => Ok(owner),
            _ => Ok(self.conversation),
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

    /// What its own work is, as it was last judged, before `/clear` too, or `None` where nobody
    /// judged it.
    pub fn stage(&self, folders: &Folders, store: &mut Store) -> Result<Option<Stage>, FindError> {
        if let Some(launch) = self.launch.as_ref().filter(|_| self.is_subagent())
            && let Some(title) = &launch.placement().title
            && let Some(lane) = Lane::of_subagent(title.as_str())
        {
            return Ok(Some(Stage::on(lane)));
        }
        // One the user went back to has its own, whatever its tab did meanwhile.
        if let Some(stage) = store.stage(self.conversation)? {
            return Ok(Some(stage));
        }
        let Some(tab) = self.own_tab(folders)? else {
            return Ok(None);
        };
        for before in store.had(tab)?.into_iter().rev() {
            if let Some(stage) = store.stage(before)? {
                return Ok(Some(stage));
            }
        }
        Ok(None)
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
        let launch = self.tab(store)?.id();
        let restart = Restart::new(launch, self.conversation, reason);
        let restart = store.ask(&restart, now)?;
        // A tab's `tj` sees for itself that it is due, and an app opens its chat again on a lane.
        if self.is_relayed()
            && !matches!(restart.reason(), Reason::Lane(_))
            && let Err(error) = app::restart(folders.state()?, launch, restart.id())
        {
            let failed = State::Failed(error.display_full().to_string());
            store.end(restart.id(), &failed, now)?;
            store.take_failure(launch)?;
            return Err(error.into());
        }
        Ok(restart)
    }

    /// Refuse a conversation the user opened inside the client TJ started on another, as Codex's
    /// own `/resume` and `/fork` do: what the tab's `tj` does would be done to that other one.
    pub fn refuse_inside(&self, folders: &Folders) -> Result<(), InsideError> {
        let Some(launch) = self.own_launch() else {
            return Ok(());
        };
        let (client, id) = (self.conversation.client(), self.conversation.native_id());
        // A relay's launch is of one chat, which it recorded as it opened that.
        if self.is_relayed() {
            return if launch.session() == Some(self.conversation) {
                Ok(())
            } else {
                Err(InsideError::Inside { client, id })
            };
        }
        let mut records = records::of(client, folders).map_err(records::ReadError::from)?;
        if records.is_of(id, launch)? {
            Ok(())
        } else {
            Err(InsideError::Inside { client, id })
        }
    }

    /// Its launch, whose `tj` can open it again in its tab or chat and start subagents for it.
    pub fn tab(&self, store: &mut Store) -> Result<&Launch, TabError> {
        let id = self.conversation.native_id();
        let launch = self.own_launch().ok_or(TabError::Unlaunched(id))?;
        let mut outdated = store.launches_before_update()?.into_iter();
        if outdated.any(|before| before.id() == launch.id()) {
            return Err(if self.is_relayed() {
                TabError::OutdatedChat(id)
            } else {
                TabError::Outdated(id)
            });
        }
        Ok(launch)
    }

    /// Its launch, unless that opened another client, whose agent then started this one.
    fn own_launch(&self) -> Option<&Launch> {
        let launch = self.launch.as_ref();
        launch.filter(|launch| launch.placement().client == self.conversation.client())
    }

    /// Whether a relay opened it for an app such as T3 Code, which shows it as a chat.
    pub fn is_relayed(&self) -> bool {
        self.own_launch()
            .is_some_and(|launch| relay::runs(launch.wrapper()))
    }

    /// The folder a copy of it stays in, where the app that shows it makes the copy.
    pub fn copied_in(&self) -> Option<&Path> {
        let launch = self.own_launch().filter(|_| self.is_relayed());
        launch.map(|launch| &*launch.placement().cwd)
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
pub(crate) struct Launches(Vec<Launch>);

impl Launches {
    /// The one that the nearest of the processes `above` belongs to. An app's relay may have
    /// several, and then it is the one of `conversation`.
    pub(crate) fn under(&self, above: &[Ancestor], conversation: Handle) -> Option<Launch> {
        let launches = above.iter().find_map(|process| {
            let launches = self.0.iter();
            let launches: Vec<_> = launches
                .filter(|launch| launch.wrapper().pid() == process.pid)
                .collect();
            (!launches.is_empty()).then_some(launches)
        })?;
        match launches[..] {
            [only] => Some(only.clone()),
            _ => launches
                .into_iter()
                .find(|launch| launch.session() == Some(conversation))
                .cloned(),
        }
    }

    /// Those that opened `client`.
    pub(crate) fn of(&self, client: Client) -> impl Iterator<Item = &Launch> {
        let launches = self.0.iter();
        launches.filter(move |launch| launch.placement().client == client)
    }
}
