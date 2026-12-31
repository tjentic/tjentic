//! The `[gates.items.ownership]` gate: a session doesn't take an item from another that still has it open.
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
    domain::{
        session::{Handle, Role, Session, ports::Ownership},
        tracker,
    },
    session::presence::{Activity, Presence},
    worktree::{DiscoverError, Worktree},
};

use crate::gates::{Mode, Settings};

/// A proposed change would displace a session that may still have the item open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    item: tracker::Reference,
    owner: Handle,
    owner_title: Option<String>,
    presence: Presence,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} belongs to session {}", self.item, self.owner)?;
        if let Some(title) = &self.owner_title {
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
pub enum CheckError<E> {
    /// The gate refuses it, the item boxed because it is large.
    #[error(
        "{0}. Leave its work to that session and take another item. To move it, that session \
         gives it away, or the user does in their own terminal, with: tj sessions link --session \
         SESSION --item {item}",
        item = .0.item
    )]
    Refused(Box<Conflict>),
    /// The gate's settings can't be read, so TJ can't tell whether it may.
    #[error("{conflict}, and TJ can't read whether this repository lets another session take it")]
    Settings {
        /// The item and its owner.
        conflict: Box<Conflict>,
        /// Why.
        #[source]
        source: Box<ModeError>,
    },
    /// The recorded sessions can't be read.
    #[error("cannot read who owns the item")]
    Read(#[source] E),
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
    Settings(crate::gates::ReadError),
}

/// A session's new role on an item, which the gate let through.
#[derive(Debug)]
pub struct Change {
    session: Handle,
    item: tracker::Reference,
    role: Role,
    /// Who owned the item when the gate was asked.
    owner: Option<Handle>,
    warning: Option<Box<Conflict>>,
}

impl Change {
    /// Ask the gate whether `caller`, the session that asks, or `None` for a person's own shell,
    /// may give `session` the role `role` on `item`.
    pub fn check<S: Ownership>(
        store: &mut S,
        activity: &impl Activity,
        session: Handle,
        item: tracker::Reference,
        role: Role,
        caller: Option<Handle>,
    ) -> Result<Self, CheckError<S::ReadError>> {
        let owner = store.item_owner(&item).map_err(CheckError::Read)?;
        let mut change = Self {
            session,
            item,
            role,
            owner,
            warning: None,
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
        let presence = activity.presence(&owner, caller);
        if presence == Presence::Closed {
            return Ok(change);
        }
        let asks = store.session(caller).map_err(CheckError::Read)?;
        // A screen's next conversation goes on with its items, and the screen's servers go on
        // asking as the first.
        if activity.followed(&owner, caller)
            || asks.is_some_and(|asks| activity.followed(&asks, owner.id()))
        {
            return Ok(change);
        }
        let conflict = Box::new(Conflict {
            item: change.item.clone(),
            owner: owner.id(),
            owner_title: owner.title().map(|title| title.as_str().to_owned()),
            presence,
        });
        change.warning = match mode(&owner) {
            Ok(mode) => mode.hold(conflict).map_err(CheckError::Refused)?,
            Err(source) => {
                return Err(CheckError::Settings {
                    conflict,
                    source: Box::new(source),
                });
            }
        };
        Ok(change)
    }

    /// The rule this breaks where the gate only warns.
    pub fn warning(&self) -> Option<&Conflict> {
        self.warning.as_deref()
    }

    /// Record it, unless the item changed owner since the gate was asked.
    pub fn record<S: Ownership>(
        self,
        store: &mut S,
        now: DateTime<Utc>,
    ) -> Result<(), S::WriteError> {
        store.record_role(self.session, self.item, self.role, self.owner, now)
    }
}

/// How the repository `owner` works in sets the gate, wherever the session that asks runs.
fn mode(owner: &Session) -> Result<Mode, ModeError> {
    settings(owner.worktree().unwrap_or(owner.cwd())).map(Settings::item_ownership)
}

/// The gates of the repository `folder` is in. One outside any has none to set them.
pub(in crate::gates) fn settings(folder: &Path) -> Result<Settings, ModeError> {
    let worktree = Worktree::discover_if_in_git(folder).map_err(|source| ModeError::Worktree {
        folder: folder.to_path_buf(),
        source,
    })?;
    worktree.map_or(Ok(Settings::default()), |worktree| {
        Settings::read(&worktree).map_err(ModeError::Settings)
    })
}
