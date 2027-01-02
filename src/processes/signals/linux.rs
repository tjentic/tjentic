//! Taking the signals that end this process on Linux, which says who sent each.

use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
};

use nix::sys::signal::Signal;
use signal_hook::{
    iterator::{SignalsInfo, exfiltrator::WithOrigin},
    low_level::siginfo::{Cause, Origin},
};

use super::{EndingsError, Work};
use crate::{
    domain::session::Handle,
    processes::asker::{
        Refusal,
        linux::{Answer, Own},
    },
};

/// The signals that ask a process to end and that it can take.
const SIGNALS: [Signal; 4] = [
    Signal::SIGHUP,
    Signal::SIGINT,
    Signal::SIGQUIT,
    Signal::SIGTERM,
];

/// How many refusals wait to be told; more are repeats of a loop, and are dropped.
const WAITING: usize = 8;

/// Take the ending signals of this process, which does `work` and runs the client of the
/// conversation `runs`, once known. Each that is obeyed goes to `accept`, and each agent to be
/// refused to `refuse`, which returns whether the signal is to be obeyed after all.
pub(super) fn listen(
    work: Work,
    runs: Arc<Mutex<Option<Handle>>>,
    mut refuse: impl FnMut(Refusal) -> bool + Send + 'static,
    accept: impl Fn(Signal) + Send + Sync + 'static,
) -> Result<(), EndingsError> {
    let parent = std::os::unix::process::parent_id();
    let ignored = if work == Work::Service { ignored() } else { 0 };
    let signals = SIGNALS
        .map(|signal| signal as i32)
        .into_iter()
        .filter(|signal| ignored & (1 << (signal - 1)) == 0);
    let mut signals = SignalsInfo::<WithOrigin>::new(signals).map_err(EndingsError)?;
    let accept = Arc::new(accept);
    let (hand_over, refusals) = mpsc::sync_channel::<(Refusal, Signal)>(WAITING);
    let start = |name: &str| thread::Builder::new().name(name.to_owned());
    start("refusals")
        .spawn({
            let accept = Arc::clone(&accept);
            move || {
                for (refusal, signal) in refusals {
                    if refuse(refusal) {
                        accept(signal);
                    }
                }
            }
        })
        .map_err(EndingsError)?;
    start("signals")
        .spawn(move || {
            for origin in signals.forever() {
                let Ok(signal) = Signal::try_from(origin.signal) else {
                    continue;
                };
                let own = Own {
                    pid: std::process::id(),
                    runs: *runs.lock().unwrap_or_else(PoisonError::into_inner),
                    has_client: work == Work::Client,
                    is_runtime: work == Work::Runtime,
                    is_left: work == Work::Service && std::os::unix::process::parent_id() != parent,
                };
                match own.answer(signal, sender(&origin)) {
                    Answer::End => accept(signal),
                    Answer::Stay(Some(refusal)) => {
                        let _ = hand_over.try_send((refusal, signal));
                    }
                    Answer::Stay(None) => {}
                }
            }
        })
        .map_err(EndingsError)?;
    Ok(())
}

/// The signals this process ignores, the first in the lowest bit, or none when Linux doesn't
/// say.
fn ignored() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let mask = status
                .lines()
                .find_map(|line| line.strip_prefix("SigIgn:"))?;
            u64::from_str_radix(mask.trim(), 16).ok()
        })
        .unwrap_or_default()
}

/// The process that sent the signal, or `None` when Linux itself did or names none.
fn sender(origin: &Origin) -> Option<u32> {
    let Cause::Sent(_) = origin.cause else {
        return None;
    };
    let pid = u32::try_from(origin.process.as_ref()?.pid).ok()?;
    (pid != 0).then_some(pid)
}
