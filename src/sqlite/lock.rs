//! Waiting out another process's lock on the store.

use std::{
    error::Error,
    io::{self, Write as _},
    iter,
    ops::Deref,
    thread,
    time::{Duration, Instant},
};

use display_full_error::DisplayFullErrorExt as _;

use super::StorageError;

/// Whether `error` is that another connection still held the store locked when the wait for it
/// ran out.
pub(crate) fn is_held(error: &(dyn Error + 'static)) -> bool {
    iter::successors(Some(error), |&cause| cause.source()).any(StorageError::is_lock)
}

/// Run `attempt` until no other process keeps the store locked for longer than a statement waits,
/// or until `limit` has passed, saying once that it waits. Anything else it fails with, or a lock
/// that outlasts the limit, is its failure.
pub fn outlast<T, E>(limit: Option<Duration>, attempt: impl FnMut() -> Result<T, E>) -> Result<T, E>
where
    E: Deref<Target = dyn Error + Send + Sync>,
{
    let started = Instant::now();
    let mut reported = false;
    let waits = |error: &(dyn Error + 'static)| {
        let waits = limit.is_none_or(|limit| started.elapsed() < limit);
        if waits && !reported {
            // The terminal may have closed, which is no reason to stop waiting.
            let _ = writeln!(
                io::stderr(),
                "tj waits for the store, which another process holds: {}",
                error.display_full()
            );
            reported = true;
        }
        waits
    };
    outlast_while(waits, attempt)
}

/// Run `attempt` as [`outlast`] does, for as long as it `waits` after each failure, saying nothing.
pub(crate) fn outlast_while<T, E>(
    mut waits: impl FnMut(&(dyn Error + 'static)) -> bool,
    mut attempt: impl FnMut() -> Result<T, E>,
) -> Result<T, E>
where
    E: Deref<Target = dyn Error + Send + Sync>,
{
    loop {
        match attempt() {
            Err(error) if is_held(&*error) && waits(&*error) => {
                thread::sleep(Duration::from_secs(1));
            }
            settled => return settled,
        }
    }
}
