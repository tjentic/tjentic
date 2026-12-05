//! The session area's use cases.

use chrono::{DateTime, Utc};

use super::{
    Group, Wrapper,
    ports::{ProcessTableError, Processes},
};

/// What a sweep of the recorded process groups found.
#[derive(Debug, Default)]
pub struct Orphans {
    /// Each group to end, with the session process, now dead, that recorded it.
    pub groups: Vec<(Wrapper, Group)>,
    /// Each session process whose liveness couldn't be read; its groups wait for the next sweep.
    pub unread: Vec<(Wrapper, ProcessTableError)>,
}

/// Which of the recorded `groups` to end: those whose session process has died, by the process
/// table `processes` and the machine's boot time `booted_at`, if known ([`Group::is_orphaned`]).
pub fn orphans(
    processes: &impl Processes,
    booted_at: Option<DateTime<Utc>>,
    groups: Vec<(Wrapper, Group)>,
) -> Orphans {
    let mut orphans = Orphans::default();
    for (owner, group) in groups {
        match group.is_orphaned(owner, processes, booted_at) {
            Ok(true) => orphans.groups.push((owner, group)),
            Ok(false) => {}
            Err(error) => orphans.unread.push((owner, error)),
        }
    }
    orphans
}
