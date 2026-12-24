//! Keeping the computer from idle-sleeping while TJ has work running, and noticing when it slept
//! all the same.
//!
//! Once nobody has touched the computer for its idle time, it sleeps the moment the last hold
//! goes, and macOS then ignores a new one (#686). So work that hands over to other work keeps its
//! hold until the next has its own. Sleep that someone asks for, such as the power menu or
//! closing the lid, is not idle sleep, so it still happens.

use std::{
    io::{self, Write},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use display_full_error::DisplayFullErrorExt as _;

use crate::{
    domain::review::ports::{HoldError, Inhibitor},
    escape::StrExt as _,
    excerpt::StrExt as _,
};

#[cfg(target_os = "linux")]
mod gnome;
/// When a session is due to be told that the computer slept through its turn.
pub mod turns;

/// How often a wait for the computer's answer looks at whether it was interrupted.
const POLL: Duration = Duration::from_millis(100);

/// The operating system's own: a systemd-logind `idle` lock on Linux, with GNOME's own beside it,
/// a power assertion on macOS and an execution state on Windows.
#[derive(Debug, Clone, Copy)]
pub struct System {
    /// Why TJ holds off sleep, as the computer's list of sleep blockers shows it.
    pub reason: &'static str,
}

impl System {
    fn idle(self) -> Result<keepawake::KeepAwake, HoldError> {
        keepawake::Builder::default()
            .idle(true)
            .reason(self.reason)
            .app_name("tj")
            .app_reverse_domain("io.github.tjentic.tj")
            .create()
            .map_err(|error| HoldError(error.into()))
    }
}

#[cfg(not(target_os = "linux"))]
impl Inhibitor for System {
    type Hold = keepawake::KeepAwake;

    fn hold(&self) -> Result<Self::Hold, HoldError> {
        self.idle()
    }
}

#[cfg(target_os = "linux")]
impl Inhibitor for System {
    type Hold = (Option<keepawake::KeepAwake>, Option<gnome::Suspend>);

    /// Both, since GNOME suspends an idle computer without asking logind. Either is enough, and
    /// GNOME is asked on a thread of its own, so one that never answers doesn't cost logind's.
    fn hold(&self) -> Result<Self::Hold, HoldError> {
        let (answer, answered) = mpsc::channel();
        let reason = self.reason;
        thread::spawn(move || {
            // Nobody waits any more for a late hold, which then goes with this message.
            let _ = answer.send(gnome::Suspend::inhibit(reason).ok());
        });
        let idle = self.idle();
        let gnome = answered.recv_timeout(gnome::ANSWER).ok().flatten();
        match idle {
            Ok(idle) => Ok((Some(idle), gnome)),
            Err(_) if gnome.is_some() => Ok((None, gnome)),
            Err(error) => Err(error),
        }
    }
}

/// The computer kept from idle-sleeping for as long as this lives. Dropping it ends the hold,
/// however the work ended, and the operating system ends it if `tj` is killed outright.
/// `None` when no hold was taken.
pub struct Awake(Option<Held>);

/// A hold on sleep, which a thread of its own keeps.
struct Held {
    /// Dropped to end the thread, which drops the hold.
    release: mpsc::Sender<()>,
    holder: JoinHandle<()>,
}

impl Awake {
    /// Hold off idle sleep with `inhibitor`, which a thread of its own takes so that a power
    /// service that never answers can't stop the work: after `within`, or once `interrupted`
    /// is set, the work goes on without it. When it can't hold, write one line to `notice`
    /// saying why: a review that may be slept through is better than none. An interrupted wait
    /// says nothing, since the work stops at its next check.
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
                // The work may have stopped waiting, which closes the answer's channel.
                let _ = answer.send(Ok(()));
                // Until the work drops `release`; the hold is dropped here, where it was made.
                let _ = released.recv();
                drop(hold);
            }
            Err(error) => {
                let _ = answer.send(Err(error));
            }
        });
        let asked = Instant::now();
        let failure = loop {
            match answered.recv_timeout(POLL) {
                Ok(Ok(())) => {
                    return Self(Some(Held { release, holder }));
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
            if asked.elapsed() >= within {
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
        Self(None)
    }

    /// Whether the computer gave a hold.
    pub fn is_held(&self) -> bool {
        self.0.is_some()
    }

    /// [`Self::hold`], saying nothing when the computer can't: for work whose terminal is
    /// another program's, or that nobody watches.
    pub fn quietly(inhibitor: impl Inhibitor, interrupted: &AtomicBool) -> Self {
        Self::hold(inhibitor, ANSWER, interrupted, &mut io::sink())
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(Held { release, holder }) = self.0.take() {
            drop(release);
            // Joined, so the hold is gone before `tj` exits.
            let _ = holder.join();
        }
    }
}

/// How long quiet work waits for the computer to answer.
const ANSWER: Duration = Duration::from_secs(5);

/// How often work that comes and goes is looked at.
pub const LOOK: Duration = Duration::from_millis(500);

/// How long such work must have stopped before its hold goes, so a session that starts its next
/// turn at once is held throughout.
const SETTLED: Duration = Duration::from_secs(5);

/// Hold off idle sleep with `inhibitor` whenever `working` says there is work, until `stopped` is
/// set. `None` from `working` means it couldn't tell, which changes nothing.
pub fn while_working(
    inhibitor: &(impl Inhibitor + Clone),
    working: impl Fn() -> Option<bool>,
    stopped: &AtomicBool,
) {
    let mut held = None;
    let mut last_worked = Instant::now();
    while !stopped.load(Ordering::SeqCst) {
        match working() {
            Some(true) => {
                last_worked = Instant::now();
                // Kept also when the computer refused, so it is asked once for each stretch.
                held.get_or_insert_with(|| Awake::quietly(inhibitor.clone(), stopped));
            }
            Some(false) if last_worked.elapsed() >= SETTLED => held = None,
            Some(false) | None => {}
        }
        thread::sleep(LOOK);
    }
}

/// How long the computer must stay awake after a sleep before work the sleep broke starts again.
pub const SETTLE: Duration = Duration::from_secs(30);

/// The longest that wait gets as sleeps repeat: longer than the three minutes a Mac stays awake at
/// most when it wakes by itself, so a night's wakes start no more.
pub const LONGEST_SETTLE: Duration = Duration::from_mins(4);

/// How often [`Sleeps`] notes the time.
const BEAT: Duration = Duration::from_secs(1);

/// How far apart two notes are only when the computer slept, or stopped this process, between
/// them. A connection may outlive a shorter sleep.
const GAP: Duration = Duration::from_secs(10);

/// Notices that the computer slept, from the time that passed while this process didn't run. No
/// system tells a plain process, and a timer alone can't say: some count sleep and some don't.
pub struct Sleeps(Arc<Mutex<Beat>>);

struct Beat {
    last: SystemTime,
    slept: bool,
}

impl Beat {
    fn note(&mut self, now: SystemTime) {
        // A clock set back is no sleep.
        self.slept |= now
            .duration_since(self.last)
            .is_ok_and(|passed| passed >= GAP);
        self.last = now;
    }
}

impl Sleeps {
    /// Watch from now until this is dropped.
    pub fn watch() -> Self {
        let beat = Arc::new(Mutex::new(Beat {
            last: SystemTime::now(),
            slept: false,
        }));
        let watched = Arc::downgrade(&beat);
        thread::spawn(move || {
            while let Some(beat) = watched.upgrade() {
                beat.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .note(SystemTime::now());
                drop(beat);
                thread::sleep(BEAT);
            }
        });
        Self(beat)
    }

    /// Whether the computer slept since this was last asked.
    pub fn slept(&self) -> bool {
        let mut beat = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Noted here too, since what a sleep broke can fail before the thread's next beat.
        beat.note(SystemTime::now());
        std::mem::take(&mut beat.slept)
    }

    /// Wait until the computer has stayed awake for `settled`, or `interrupted` is set. A Mac
    /// wakes for seconds or minutes in the night, when no hold keeps it from sleeping again.
    pub fn wait_awake(&self, settled: Duration, interrupted: &AtomicBool) {
        let mut since = Instant::now();
        while since.elapsed() < settled && !interrupted.load(Ordering::SeqCst) {
            thread::sleep(POLL);
            if self.slept() {
                since = Instant::now();
            }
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
    #[derive(Clone)]
    enum Answer {
        Holds,
        Refuses(&'static str),
        /// Never, until the test ends.
        Silence(Arc<(Mutex<bool>, Condvar)>),
    }

    #[derive(Clone)]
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
        // The holder lets go of its counter only once it has taken the hold and ended.
        assert!(
            (0..200).any(|_| {
                thread::sleep(Duration::from_millis(50));
                Arc::strong_count(&live) == 1
            }),
            "a hold that came after the wait was kept"
        );
        assert_eq!(live.load(Ordering::SeqCst), 0);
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

    /// Waits up to ten seconds for `live` to count `expected` holds.
    fn settles_at(live: &AtomicU32, expected: u32) -> bool {
        (0..200).any(|_| {
            thread::sleep(Duration::from_millis(50));
            live.load(Ordering::SeqCst) == expected
        })
    }

    #[test]
    fn a_hold_comes_with_work_outlives_a_short_pause_and_goes_once_the_work_has_stopped() {
        let (inhibitor, live) = counting(Answer::Holds);
        let working = Mutex::new(Some(false));
        let stopped = AtomicBool::new(false);
        let set = |state| *working.lock().unwrap() = state;

        thread::scope(|scope| {
            scope.spawn(|| while_working(&inhibitor, || *working.lock().unwrap(), &stopped));

            thread::sleep(LOOK * 2);
            assert_eq!(live.load(Ordering::SeqCst), 0, "held with no work");
            set(Some(true));
            assert!(settles_at(&live, 1), "not held while working");
            // Neither a pause between turns nor a record that can't be read lets go.
            for pause in [Some(false), None] {
                set(pause);
                thread::sleep(LOOK * 3);
                assert_eq!(live.load(Ordering::SeqCst), 1, "{pause:?}");
                set(Some(true));
                thread::sleep(LOOK * 2);
            }
            set(Some(false));
            assert!(settles_at(&live, 0), "still held after the work");
            set(Some(true));
            assert!(settles_at(&live, 1), "not held again");
            stopped.store(true, Ordering::SeqCst);
        });

        assert_eq!(live.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn only_time_that_passed_unnoticed_is_a_sleep() {
        let start = SystemTime::now();
        for (what, passed, slept) in [
            ("a beat", Ok(BEAT), false),
            ("a busy computer", Ok(GAP / 2), false),
            ("a night", Ok(Duration::from_hours(2)), true),
            ("a clock set back", Err(Duration::from_hours(1)), false),
        ] {
            let mut beat = Beat {
                last: start,
                slept: false,
            };
            beat.note(match passed {
                Ok(forward) => start + forward,
                Err(back) => start - back,
            });
            assert_eq!(beat.slept, slept, "{what}");
        }
    }
}
