use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

use easy_ext::ext;
use thiserror::Error;

/// How often a wait for a flag looks at it.
const POLL: Duration = Duration::from_millis(100);

/// The handler for the ending signals couldn't be installed, as when one already is.
#[derive(Debug, Error)]
#[error("cannot take the signals that end tj")]
pub struct EndingsError(#[source] ctrlc::Error);

/// Whether this process has been asked to end: on Unix by `SIGHUP`, as when its tab closes,
/// `SIGTERM` or `SIGINT`. The first one counts and later ones change nothing, so a process that
/// is ending can't be cut short. On Windows the console's Ctrl+C belongs to the client sharing it,
/// so TJ ignores it, and a closing console ends TJ, whose jobs then end its children.
pub struct Endings {
    asked: Arc<AtomicBool>,
    arrivals: Receiver<()>,
}

impl Endings {
    /// Take the ending signals for this process. Only one handler can be installed in a process.
    pub fn take() -> Result<Self, EndingsError> {
        let asked = Arc::new(AtomicBool::new(false));
        let (arrived, arrivals) = mpsc::sync_channel(1);
        let flag = Arc::clone(&asked);
        ctrlc::set_handler(move || {
            // On Windows this is the console's Ctrl+C, which is the client's.
            if cfg!(unix) {
                flag.store(true, Ordering::SeqCst);
                // Full means a wake is already queued.
                let _ = arrived.try_send(());
            }
        })
        .map_err(EndingsError)?;
        Ok(Self { asked, arrivals })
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
