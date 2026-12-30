//! The open sessions an update of the store leaves on the build before it.

use std::{fmt, io::Write as _};

use display_full_error::DisplayFullErrorExt as _;

use crate::{
    domain::session::{Launch, Title},
    escape::StrExt as _,
    session::presence::{Presence, Snapshot},
    sqlite::{ReadError, Store},
};

/// The sessions that must restart to use the store again: each was launched before the store was
/// last updated, and still runs.
#[derive(Debug, Clone)]
pub struct Outdated(Vec<(Launch, Option<Title>)>);

impl Outdated {
    /// Read them from `store` and the process table, oldest first.
    pub fn read(store: &mut Store) -> Result<Self, ReadError> {
        let mut found = Vec::new();
        for launch in store.launches_before_update()? {
            // One whose process can't be read is named, since it may be open.
            if Snapshot::of_launch(&launch) == Presence::Closed {
                continue;
            }
            let session = match launch.session() {
                Some(handle) => store.session(handle)?,
                None => None,
            };
            let title = session
                .as_ref()
                .and_then(|session| session.title())
                .or(launch.placement().title.as_ref())
                .cloned();
            found.push((launch, title));
        }
        Ok(Self(found))
    }

    /// Whether every open session uses the store.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Say on standard error, once `store` was updated as it opened, that it was, which sessions to
    /// restart, and which other store its records don't include.
    pub fn announce(store: &mut Store) {
        if !store.was_updated() {
            return;
        }
        let said = match Self::read(store) {
            Ok(outdated) => match outdated.0.len() {
                0 => "tj: the store was updated.".to_owned(),
                1 => format!(
                    "tj: the store was updated. 1 open session runs the previous tj; restart it \
                     when it suits you:\n{outdated}"
                ),
                open => format!(
                    "tj: the store was updated. {open} open sessions run the previous tj; restart \
                     each when it suits you:\n{outdated}"
                ),
            },
            Err(error) => format!(
                "tj: the store was updated, but the sessions to restart can't be read: {}",
                error.display_full()
            ),
        };
        // The update is done whether or not anyone reads this.
        let mut terminal = std::io::stderr().lock();
        let _ = writeln!(terminal, "{}", said.for_terminal());
        for left in store.left_out() {
            let said = format!(
                "tj: another store, {}, wasn't updated: its sessions, waits and other records are \
                 still there, but not in the store this tj uses.",
                left.display()
            );
            let _ = writeln!(terminal, "{}", said.for_terminal());
        }
    }
}

/// A session to a line, with how to reopen it.
impl fmt::Display for Outdated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (launch, title)) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            let placement = launch.placement();
            let folder = placement.cwd.display();
            let title = title.as_ref().map(Title::as_str);
            if let Some(session) = launch.session() {
                write!(f, "  tj recover {}   ", session.native_id())?;
                match title {
                    Some(title) => f.write_str(title)?,
                    None => write!(f, "in {folder}")?,
                }
            } else {
                write!(f, "  a new {} session", placement.client.product())?;
                if let Some(title) = title {
                    write!(f, ", {title},")?;
                }
                write!(f, " in {folder}: close it, then tj recover finds it")?;
            }
        }
        Ok(())
    }
}
