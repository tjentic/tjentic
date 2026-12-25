//! The `owned-items` gate: a session doesn't take an item from another that still has it open.
//!
//! It holds whoever asks from inside a session, for any item but its own. A person's own shell
//! may give an item to any session.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use crate::{
    agents::prepare::{Presence, Snapshot},
    domain::{
        session::{Handle, Role, Session},
        tracker::Reference,
    },
    folders::Folders,
    sqlite::{ReadError, Store, sessions::RelinkError},
    worktree::{DiscoverError, Worktree},
};

use super::{Mode, Settings};

/// An item another session owns and has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    item: Reference,
    owner: Handle,
    title: Option<String>,
    presence: Presence,
}

impl fmt::Display for Owned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} belongs to session {}", self.item, self.owner)?;
        if let Some(title) = &self.title {
            write!(f, " ({title:?})")?;
        }
        match self.presence {
            Presence::Running => write!(f, ", which is running"),
            Presence::Outside => write!(f, ", which is open outside TJ"),
            Presence::Closed => write!(f, ", which is closed"),
            Presence::Unknown => write!(f, ", which may be open"),
        }
    }
}

/// A session may not change whose the item is.
#[derive(Debug, Error)]
pub enum CheckError {
    /// The gate refuses it, the item boxed because it is large.
    #[error(
        "{0}. Leave its work to that session and take another item. To move it, that session \
         gives it away, or the user does in their own terminal, with: tj sessions link --session \
         SESSION --item {item}",
        item = .0.item
    )]
    Refused(Box<Owned>),
    /// The gate's settings can't be read, so TJ can't tell whether it may.
    #[error("{owned}, and TJ can't read whether this repository lets another session take it")]
    Settings {
        /// The item and its owner.
        owned: Box<Owned>,
        /// Why.
        #[source]
        source: Box<ModeError>,
    },
    /// The recorded sessions can't be read.
    #[error("cannot read who owns the item")]
    Read(#[source] ReadError),
}

/// How a repository sets its gates can't be told.
#[derive(Debug, Error)]
pub enum ModeError {
    /// Whether the folder is in a repository, and in which.
    #[error("cannot tell which repository {} is in", folder.display())]
    Worktree {
        /// The folder a session works in.
        folder: PathBuf,
        /// Why.
        #[source]
        source: DiscoverError,
    },
    /// The repository's gates.
    #[error(transparent)]
    Settings(super::ReadError),
}

/// A session's new role on an item, which the gate let through.
#[derive(Debug)]
pub struct Change {
    session: Handle,
    item: Reference,
    role: Role,
    /// Who owned the item when the gate was asked.
    owner: Option<Handle>,
    broken: Option<Box<Owned>>,
}

impl Change {
    /// Ask the gate whether `caller`, the session that asks, or `None` for a person's own shell,
    /// may give `session` the role `role` on `item`.
    pub fn check(
        store: &mut Store,
        folders: &Folders,
        session: Handle,
        item: Reference,
        role: Role,
        caller: Option<Handle>,
    ) -> Result<Self, CheckError> {
        let owner = store.item_owner(&item).map_err(CheckError::Read)?;
        let mut change = Self {
            session,
            item,
            role,
            owner,
            broken: None,
        };
        // Its owner may give it away, and a person decides for themselves.
        let Some((owner, caller)) = owner.zip(caller).filter(|(owner, caller)| {
            let leaves = (*owner == session) != (change.role == Role::owner());
            leaves && caller != owner
        }) else {
            return Ok(change);
        };
        let Some(owner) = store.session(owner).map_err(CheckError::Read)? else {
            return Ok(change);
        };
        let presence = Snapshot::read(folders, Some(caller)).of(&owner);
        if presence == Presence::Closed {
            return Ok(change);
        }
        let asks = store.session(caller).map_err(CheckError::Read)?;
        // A screen's next conversation goes on with its items, and the screen's servers go on
        // asking as the first.
        if Snapshot::followed(folders, &owner, caller)
            || asks.is_some_and(|asks| Snapshot::followed(folders, &asks, owner.id()))
        {
            return Ok(change);
        }
        let owned = Box::new(Owned {
            item: change.item.clone(),
            owner: owner.id(),
            title: owner.title().map(|title| title.as_str().to_owned()),
            presence,
        });
        change.broken = match mode(&owner) {
            Ok(mode) => mode.hold(owned).map_err(CheckError::Refused)?,
            Err(source) => {
                return Err(CheckError::Settings {
                    owned,
                    source: Box::new(source),
                });
            }
        };
        Ok(change)
    }

    /// The rule this breaks where the gate only warns.
    pub fn broken(&self) -> Option<&Owned> {
        self.broken.as_deref()
    }

    /// Record it, unless the item changed owner since the gate was asked.
    pub fn record(self, store: &mut Store, now: DateTime<Utc>) -> Result<(), RelinkError> {
        store
            .relink(self.session, self.item, self.role, self.owner, now)
            .map(|_| ())
    }
}

/// How the repository `owner` works in sets the gate, wherever the session that asks runs.
fn mode(owner: &Session) -> Result<Mode, ModeError> {
    settings(owner.worktree().unwrap_or(owner.cwd())).map(Settings::owned_items)
}

/// The gates of the repository `folder` is in. One outside any has none to set them.
pub(super) fn settings(folder: &Path) -> Result<Settings, ModeError> {
    let worktree = Worktree::discover_if_in_git(folder).map_err(|source| ModeError::Worktree {
        folder: folder.to_path_buf(),
        source,
    })?;
    worktree.map_or(Ok(Settings::default()), |worktree| {
        Settings::read(&worktree).map_err(ModeError::Settings)
    })
}
