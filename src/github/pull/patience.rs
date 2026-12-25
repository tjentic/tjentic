use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use backon::{BlockingRetryable, ExponentialBuilder};

/// How often a pause looks for a stop.
const POLL: Duration = Duration::from_millis(100);
/// How many times a request is made again.
const TIMES: usize = 4;

/// How long a review goes on asking GitHub when an answer may still come: four more times, each
/// after a pause twice as long as the last. A stop ends the pauses, and nothing is asked again
/// after it.
#[derive(Debug, Clone)]
pub struct Patience {
    first: Duration,
    stop: Arc<AtomicBool>,
}

impl Patience {
    /// Pause for `first` before asking again, and no more once `stop` is set.
    pub fn new(first: Duration, stop: Arc<AtomicBool>) -> Self {
        Self { first, stop }
    }

    /// The flag that ends it.
    pub(super) fn stop(&self) -> &AtomicBool {
        &self.stop
    }

    /// What `request` returns, made again while `passes` says its failure may pass.
    pub(super) fn ask<T, E>(
        &self,
        passes: impl Fn(&E) -> bool,
        request: impl FnMut() -> Result<T, E>,
    ) -> Result<T, E> {
        let pauses = ExponentialBuilder::new()
            .with_min_delay(self.first)
            .without_max_delay()
            .with_max_times(TIMES);
        let stop = Arc::clone(&self.stop);
        request
            .retry(pauses)
            .sleep(move |pause: Duration| {
                let end = Instant::now() + pause;
                while !stop.load(Ordering::SeqCst) {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    thread::sleep(left.min(POLL));
                }
            })
            .when(|error| !self.stop.load(Ordering::SeqCst) && passes(error))
            .call()
    }
}

impl Default for Patience {
    /// A second before the first request made again, 15 seconds in all, with no stop.
    fn default() -> Self {
        Self::new(Duration::from_secs(1), Arc::default())
    }
}
