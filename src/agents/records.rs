//! What a client's own records say of its conversations, read without opening one there.

use std::{
    collections::{HashMap, hash_map::Entry},
    error::Error as StdError,
};

use thiserror::Error;
use uuid::Uuid;

use super::{claude, codex};
use crate::{
    domain::{
        client::Client,
        lane::Setting,
        session::{Handle, Launch, spent::Spent},
    },
    folders::{Folders, UnknownError},
    session::open::{Launches, Session},
};

/// What a conversation last ran with, as its client's records say. A switch made since its last
/// message may not be there yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Last {
    /// Its model and effort, where the records say.
    pub setting: Option<Setting>,
    /// What it may do without asking, in its client's words, which a copy of it may too: the
    /// strictest there is where the records don't say.
    pub permissions: String,
}

impl Last {
    /// What `conversation` last ran with.
    pub fn of(conversation: Handle, folders: &Folders) -> Result<Self, ReadError> {
        of(conversation.client(), folders)?.last(conversation.native_id())
    }
}

/// A client's records couldn't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The client's profile isn't known.
    #[error(transparent)]
    Folders(#[from] UnknownError),
    /// Why the client's own didn't say.
    #[error(transparent)]
    Client(Box<dyn StdError + Send + Sync>),
}

/// One client's records of its conversations, which each client's folder reads in its own way.
/// Only a client TJ is opening has a [`Driver`](crate::domain::session::ports::Driver).
pub(crate) trait Records {
    /// What `conversation` last ran with.
    fn last(&mut self, conversation: Uuid) -> Result<Last, ReadError>;

    /// What `conversation`, which descends from each of `originals` as a copy, spent itself. `None`
    /// when there is no record of it.
    fn spent(&mut self, conversation: Uuid, originals: &[Uuid])
    -> Result<Option<Spent>, ReadError>;

    /// The conversation open now in the client that is the nearest of `processes`, where that can
    /// be told from outside.
    fn open_in(&mut self, processes: &[u32]) -> Option<Uuid>;

    /// The session that has `conversation` open, under one of `launches` when TJ started it.
    fn session(
        &mut self,
        conversation: Uuid,
        launches: &Launches,
    ) -> Result<Option<Session>, ReadError>;

    /// Whether `conversation`, whose agent runs under `launch`, is one that launch opened or
    /// started, rather than another the user opened inside its client.
    fn is_of(&mut self, conversation: Uuid, launch: &Launch) -> Result<bool, ReadError>;

    /// Whether the client `launch` opened shows `conversation`, rather than another client run
    /// inside it.
    fn is_shown(&mut self, conversation: Uuid, launch: &Launch) -> Result<bool, ReadError>;

    /// The conversation `launch` opened, before TJ has recorded it.
    fn opened_by(&mut self, launch: &Launch) -> Result<Option<Uuid>, ReadError>;
}

/// The records of `client`, whose profile is in `folders`.
pub(crate) fn of(client: Client, folders: &Folders) -> Result<Box<dyn Records>, UnknownError> {
    Ok(match client {
        Client::Claude => Box::new(claude::records::Records::new(folders.claude()?)),
        Client::Codex => Box::new(codex::records::Records::default()),
    })
}

/// Every client's records, each read only once it is asked about.
pub struct Every<'a> {
    folders: &'a Folders,
    read: HashMap<Client, Box<dyn Records>>,
}

impl<'a> Every<'a> {
    /// Those in the clients' profiles in `folders`.
    pub fn new(folders: &'a Folders) -> Self {
        Self {
            folders,
            read: HashMap::new(),
        }
    }

    /// What `conversation`, which descends from each of `originals` as a copy, spent itself. `None`
    /// when its client has no record of it.
    pub fn spent(
        &mut self,
        conversation: Handle,
        originals: &[Handle],
    ) -> Result<Option<Spent>, ReadError> {
        let client = conversation.client();
        let records = match self.read.entry(client) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(unread) => unread.insert(of(client, self.folders)?),
        };
        let originals: Vec<Uuid> = originals
            .iter()
            .map(|original| original.native_id())
            .collect();
        records.spent(conversation.native_id(), &originals)
    }
}
