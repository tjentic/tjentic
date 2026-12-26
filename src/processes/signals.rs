use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

use easy_ext::ext;
use thiserror::Error;

use super::asker::Refusal;
use crate::domain::session::Handle;

/// How often a wait for a flag looks at it.
const POLL: Duration = Duration::from_millis(100);

/// The handler for the ending signals couldn't be installed, as when one already is.
#[derive(Debug, Error)]
#[error("cannot take the signals that end tj")]
pub struct EndingsError(
    #[source]
    #[cfg(target_os = "linux")]
    std::io::Error,
    #[source]
    #[cfg(not(target_os = "linux"))]
    ctrlc::Error,
);

/// What a `tj` that can be asked to end does, by which its message to a refused agent names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Work {
    /// It runs a session's client.
    Client,
    /// It runs a command. On Windows no client shares its console, so Ctrl+C there ends it.
    Command,
    /// It serves the client that started it, for as long as that runs.
    Service,
    /// It is the background runtime.
    Runtime,
}

/// Whether this process has been asked to end: on Unix by `SIGHUP`, as when its tab closes,
/// `SIGTERM` or `SIGINT`, and on Linux by `SIGQUIT`. The first one counts and later ones change
/// nothing, so a process that is ending can't be cut short. On Linux a request of another
/// session's agent is refused, and changes nothing either ([`super::asker`]). On Windows the
/// console's Ctrl+C belongs to the client sharing it, so TJ ignores it there, and a closing
/// console ends TJ, whose jobs then end its children.
pub struct Endings {
    asked: Arc<AtomicBool>,
    arrivals: Receiver<()>,
    /// The conversation of the client this process runs, once known.
    runs: Arc<Mutex<Option<Handle>>>,
}

impl Endings {
    /// Take the ending signals for this process, which does `work`. `refuse` tells the agent of
    /// another session that asked, or returns `true` when it finds that the agent is this
    /// process's own, which then ends after all. It runs on a thread of its own, one request at a
    /// time, so a slow one never delays another ending. Only one handler can be installed in a
    /// process.
    pub fn take(
        work: Work,
        refuse: impl FnMut(Refusal) -> bool + Send + 'static,
    ) -> Result<Self, EndingsError> {
        let asked = Arc::new(AtomicBool::new(false));
        let runs = Arc::new(Mutex::new(None));
        let (arrived, arrivals) = mpsc::sync_channel(1);
        let flag = Arc::clone(&asked);
        let ending = move || {
            flag.store(true, Ordering::SeqCst);
            // Full means a wake is already queued.
            let _ = arrived.try_send(());
        };
        #[cfg(target_os = "linux")]
        linux::listen(work, Arc::clone(&runs), refuse, move |_| ending())?;
        #[cfg(not(target_os = "linux"))]
        {
            drop(refuse);
            ctrlc::set_handler(move || {
                // On Windows this is the console's Ctrl+C.
                if cfg!(unix) || work == Work::Command {
                    ending();
                }
            })
            .map_err(EndingsError)?;
        }
        Ok(Self {
            asked,
            arrivals,
            runs,
        })
    }

    /// This process runs the client of the conversation `session`, whose agent may end it.
    pub fn runs(&self, session: Handle) {
        *self.runs.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
    }

    /// Whether this process has been asked to end.
    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }

    /// The flag set when this process is asked to end, for a wait that stops on it.
    pub fn flag(&self) -> &AtomicBool {
        &self.asked
    }

    /// The flag [`Self::flag`] gives, for a wait that outlives a borrow of these endings, such
    /// as a question put to the user.
    pub fn shared_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.asked)
    }

    /// Wait up to `timeout` for a request to end, and say whether one has come.
    pub fn wait(&self, timeout: Duration) -> bool {
        if !self.asked() {
            let _ = self.arrivals.recv_timeout(timeout);
        }
        self.asked()
    }
}

/// Have another session's agent refused as [`Endings::take`] does, in a command with nothing to
/// put in order as it ends: any other request ends it at once, as the system itself would, and so
/// does one whose sender is unknown once its client has gone. A signal it started with as ignored
/// stays ignored, as `nohup` has it. Off Linux it leaves every request to the system.
pub fn refuse_other_agents(
    refuse: impl FnMut(Refusal) -> bool + Send + 'static,
) -> Result<(), EndingsError> {
    #[cfg(target_os = "linux")]
    linux::listen(Work::Service, Arc::default(), refuse, |signal| {
        // It ends the process, so there is no failure to tell anyone of.
        let _ = signal_hook::low_level::emulate_default_handler(signal as i32);
    })?;
    #[cfg(not(target_os = "linux"))]
    drop(refuse);
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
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
                        is_left: work == Work::Service
                            && std::os::unix::process::parent_id() != parent,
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
}

/// Waiting for a flag.
#[ext(AtomicBoolExt)]
pub(crate) impl AtomicBool {
    /// Waits until this flag is set, for a `select!` that gives up on slow work then.
    async fn until_set(&self) {
        while !self.load(Ordering::SeqCst) {
            tokio::time::sleep(POLL).await;
        }
    }
}
