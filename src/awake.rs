//! Keeping the computer from idle-sleeping while a review runs.
//!
//! A review takes longer than the idle timer, and nothing else holds sleep off while it waits:
//! a computer that slept mid-review left its reviewer's connections dead, so the review
//! looked stalled for hours (#492). Sleep that someone asks for, such as the power menu or
//! closing the lid, is not idle sleep, so it still happens.

use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use display_full_error::DisplayFullErrorExt as _;

use crate::{
    domain::review::ports::{HoldError, Inhibitor},
    escape::StrExt as _,
    excerpt::StrExt as _,
};

/// Why TJ holds off sleep, as the computer's list of sleep blockers shows it.
const REASON: &str = "tj review is running";

/// How often a wait for the computer's answer looks at whether it was interrupted.
const POLL: Duration = Duration::from_millis(100);

/// The operating system's own: a systemd-logind `idle` lock on Linux, a power assertion on
/// macOS and an execution state on Windows. On Linux, a desktop that decides automatic suspend
/// from its own session inhibitors rather than logind's, as GNOME may, can still suspend.
pub struct System;

impl Inhibitor for System {
    type Hold = keepawake::KeepAwake;

    fn hold(&self) -> Result<Self::Hold, HoldError> {
        keepawake::Builder::default()
            .idle(true)
            .reason(REASON)
            .app_name("tj")
            .app_reverse_domain("io.github.tjentic.tj")
            .create()
            .map_err(|error| HoldError(error.into()))
    }
}

/// The computer kept from idle-sleeping for as long as this lives. Dropping it ends the hold,
/// however the review ended, and the operating system ends it if `tj` is killed outright.
pub struct Awake {
    /// Ends the thread that holds, which drops the hold. Nothing when no hold was taken.
    release: Option<mpsc::Sender<()>>,
    holder: Option<JoinHandle<()>>,
}

impl Awake {
    /// Hold off idle sleep with `inhibitor`, which a thread of its own takes so that a power
    /// service that never answers can't stop the review: after `within`, or once `interrupted`
    /// is set, the review goes on without it. When it can't hold, write one line to `notice`
    /// saying why: a review that may be slept through is better than none. An interrupted wait
    /// says nothing, since the review stops at its next check.
    pub fn hold(
        inhibitor: impl Inhibitor,
        within: Duration,
        interrupted: &AtomicBool,
        notice: &mut impl Write,
    ) -> Self {
        let (answer, answered) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let holder = thread::spawn(move || match inhibitor.hold() {
            Ok(hold) => {
                // The review may have stopped waiting, which closes the answer's channel.
                let _ = answer.send(Ok(()));
                // Until the review drops `release`; the hold is dropped here, where it was made.
                let _ = released.recv();
                drop(hold);
            }
            Err(error) => {
                let _ = answer.send(Err(error));
            }
        });
        let deadline = Instant::now() + within;
        let failure = loop {
            match answered.recv_timeout(POLL) {
                Ok(Ok(())) => {
                    return Self {
                        release: Some(release),
                        holder: Some(holder),
                    };
                }
                Ok(Err(error)) => break Some(error.to_string_full()),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Some("the thread that holds it ended".to_owned());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if interrupted.load(Ordering::SeqCst) {
                break None;
            }
            if Instant::now() >= deadline {
                break Some(format!("the computer didn't answer within {within:?}"));
            }
        };
        if let Some(why) = failure {
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                notice,
                "tj review could not keep the computer awake, so it may sleep during the \
                 review: {}",
                why.brief().for_terminal()
            );
        }
        // The holder is left to end by itself, since it may be waiting on the computer; if it
        // still gets a hold, it sees `release` closed and drops it.
        Self {
            release: None,
            holder: None,
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(holder) = self.holder.take() {
            // Joined, so the hold is gone before `tj` exits.
            let _ = holder.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Condvar, Mutex, atomic::AtomicU32};

    use super::*;

    const LONG: Duration = Duration::from_secs(30);

    /// A sleep hold that counts how many are live.
    struct Hold(Arc<AtomicU32>);

    impl Drop for Hold {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// How a stand-in computer answers.
    enum Answer {
        Holds,
        Refuses(&'static str),
        /// Never, until the test ends.
        Silence(Arc<(Mutex<bool>, Condvar)>),
    }

    struct Counting {
        live: Arc<AtomicU32>,
        answer: Answer,
    }

    impl Inhibitor for Counting {
        type Hold = Hold;

        fn hold(&self) -> Result<Hold, HoldError> {
            match &self.answer {
                Answer::Refuses(refusal) => return Err(HoldError((*refusal).into())),
                Answer::Silence(gate) => {
                    let (open, opened) = &**gate;
                    let mut open = open.lock().unwrap();
                    while !*open {
                        open = opened.wait(open).unwrap();
                    }
                }
                Answer::Holds => {}
            }
            self.live.fetch_add(1, Ordering::SeqCst);
            Ok(Hold(Arc::clone(&self.live)))
        }
    }

    fn counting(answer: Answer) -> (Counting, Arc<AtomicU32>) {
        let live = Arc::new(AtomicU32::new(0));
        let inhibitor = Counting {
            live: Arc::clone(&live),
            answer,
        };
        (inhibitor, live)
    }

    #[test]
    fn sleep_is_held_off_for_as_long_as_it_lives_and_released_after() {
        let (inhibitor, live) = counting(Answer::Holds);
        let mut notice = Vec::new();

        let awake = Awake::hold(inhibitor, LONG, &AtomicBool::new(false), &mut notice);

        assert_eq!(live.load(Ordering::SeqCst), 1);
        assert_eq!(notice, b"");
        drop(awake);
        assert_eq!(live.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_computer_that_cannot_hold_sleep_off_gets_one_line_with_the_cause() {
        let (inhibitor, live) = counting(Answer::Refuses("no systemd-logind\non this machine"));
        let mut notice = Vec::new();

        let awake = Awake::hold(inhibitor, LONG, &AtomicBool::new(false), &mut notice);

        assert_eq!(live.load(Ordering::SeqCst), 0);
        assert_eq!(
            String::from_utf8(notice).unwrap(),
            "tj review could not keep the computer awake, so it may sleep during the review: \
             the computer offered no way to hold off sleep: no systemd-logind on this machine\n"
        );
        drop(awake);
    }

    #[test]
    fn a_computer_that_never_answers_gets_one_line_after_the_wait_and_the_review_goes_on() {
        let gate = Arc::default();
        let (inhibitor, live) = counting(Answer::Silence(Arc::clone(&gate)));
        let mut notice = Vec::new();

        let awake = Awake::hold(
            inhibitor,
            Duration::from_millis(300),
            &AtomicBool::new(false),
            &mut notice,
        );

        assert_eq!(
            String::from_utf8(notice).unwrap(),
            "tj review could not keep the computer awake, so it may sleep during the review: \
             the computer didn't answer within 300ms\n"
        );
        // When it does answer later, nothing keeps the hold.
        let (open, opened) = &*gate;
        *open.lock().unwrap() = true;
        opened.notify_all();
        drop(awake);
        for _ in 0..100 {
            if live.load(Ordering::SeqCst) == 0 {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("a hold that came after the wait was kept");
    }

    #[test]
    fn a_wait_that_is_interrupted_ends_at_once_and_says_nothing() {
        let gate = Arc::default();
        let (inhibitor, _) = counting(Answer::Silence(Arc::clone(&gate)));
        let mut notice = Vec::new();
        let started = Instant::now();

        let awake = Awake::hold(inhibitor, LONG, &AtomicBool::new(true), &mut notice);

        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(notice, b"");
        let (open, opened) = &*gate;
        *open.lock().unwrap() = true;
        opened.notify_all();
        drop(awake);
    }
}
