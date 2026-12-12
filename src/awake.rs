//! Keeping the computer from idle-sleeping while a review runs.
//!
//! A review takes longer than the idle timer, and nothing else holds sleep off while it waits:
//! a computer that slept mid-review left its reviewer's connections dead, so the review
//! looked stalled for hours (#492). Sleep that someone asks for, such as the power menu or
//! closing the lid, is not idle sleep, so it still happens.

use std::io::Write;

use crate::{
    domain::review::{
        Candidate, Change, Findings, Reviewer, Standards,
        ports::{Cause, PassError, Passes},
    },
    escape::StrExt as _,
    excerpt::StrExt as _,
};

/// Why TJ holds off sleep, as the computer's list of sleep blockers shows it.
const REASON: &str = "tj review is running";

/// The computer's way to hold off idle sleep.
pub trait Inhibitor {
    /// What keeps sleep held off until it is dropped.
    type Hold;

    /// Hold off idle sleep, until the hold is dropped.
    fn hold(&self) -> Result<Self::Hold, Cause>;
}

/// The operating system's own: systemd-logind on Linux, a power assertion on macOS and a
/// thread's execution state on Windows.
pub struct System;

impl Inhibitor for System {
    type Hold = keepawake::KeepAwake;

    fn hold(&self) -> Result<Self::Hold, Cause> {
        Ok(keepawake::Builder::default()
            .idle(true)
            .reason(REASON)
            .app_name("tj")
            .app_reverse_domain("io.github.tjentic.tj")
            .create()?)
    }
}

/// `passes`, run while the computer is kept from idle-sleeping. Dropping it ends the hold,
/// however the review ended, and the operating system ends it if `tj` is killed outright.
pub struct Awake<P, H> {
    passes: P,
    /// Nothing when the computer offered no way, which the review went on without.
    _hold: Option<H>,
}

impl<P, H> Awake<P, H> {
    /// Hold off idle sleep with `inhibitor`. When it can't, write one line to `notice` saying
    /// why, and go on: a review that may be slept through is better than none.
    pub fn hold(passes: P, inhibitor: &impl Inhibitor<Hold = H>, notice: &mut impl Write) -> Self {
        let hold = match inhibitor.hold() {
            Ok(hold) => Some(hold),
            Err(error) => {
                // A failed write is ignored, because nothing is left to report it to.
                let _ = writeln!(
                    notice,
                    "tj review could not keep the computer awake, so it may sleep during the \
                     review: {}",
                    error.to_string().brief().for_terminal()
                );
                None
            }
        };
        Self {
            passes,
            _hold: hold,
        }
    }
}

impl<P: Passes, H> Passes for Awake<P, H> {
    fn reviewer(&self) -> &Reviewer {
        self.passes.reviewer()
    }

    fn native(&self, candidate: &Candidate) -> Result<String, PassError> {
        self.passes.native(candidate)
    }

    fn judge(
        &self,
        candidate: &Candidate,
        change: &Change,
        native: &str,
        standards: &Standards,
    ) -> Result<Findings, PassError> {
        self.passes.judge(candidate, change, native, standards)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::*;
    use crate::domain::{
        client::{Client, Effort},
        forge::Oid,
        lane::Lane,
        standards::Conventions,
    };

    /// A sleep hold that counts how many are live.
    struct Hold(Rc<Cell<u32>>);

    impl Drop for Hold {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    /// An inhibitor that holds, or refuses with `refusal`.
    struct Counting {
        live: Rc<Cell<u32>>,
        refusal: Option<&'static str>,
    }

    impl Inhibitor for Counting {
        type Hold = Hold;

        fn hold(&self) -> Result<Hold, Cause> {
            if let Some(refusal) = self.refusal {
                return Err(refusal.into());
            }
            self.live.set(self.live.get() + 1);
            Ok(Hold(Rc::clone(&self.live)))
        }
    }

    /// Passes that note how many holds were live when each ran.
    struct Watching {
        live: Rc<Cell<u32>>,
        seen: RefCell<Vec<u32>>,
        reviewer: Reviewer,
    }

    impl Passes for Watching {
        fn reviewer(&self) -> &Reviewer {
            &self.reviewer
        }

        fn native(&self, _: &Candidate) -> Result<String, PassError> {
            self.seen.borrow_mut().push(self.live.get());
            Ok("[P1] wrong".to_owned())
        }

        fn judge(
            &self,
            _: &Candidate,
            _: &Change,
            _: &str,
            _: &Standards,
        ) -> Result<Findings, PassError> {
            self.seen.borrow_mut().push(self.live.get());
            Ok(Findings::new(Vec::new(), Vec::new(), Vec::new()))
        }
    }

    fn watching(live: &Rc<Cell<u32>>) -> Watching {
        Watching {
            live: Rc::clone(live),
            seen: RefCell::default(),
            reviewer: Reviewer::new(
                Client::Claude,
                Lane::L4,
                "sonnet".to_owned(),
                Effort::new("high".to_owned()).unwrap(),
            ),
        }
    }

    /// Runs both passes through `awake`.
    fn review<H>(awake: &Awake<Watching, H>) {
        let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
        let candidate = Candidate::new(oid('a'), oid('b'));
        let standards = Standards::new(Vec::new(), Conventions::new([]), Vec::new());
        let change = Change::new(vec!["a.rs".to_owned()]);
        let native = awake.native(&candidate).unwrap();
        awake
            .judge(&candidate, &change, &native, &standards)
            .unwrap();
    }

    #[test]
    fn sleep_is_held_off_while_both_passes_run_and_released_after() {
        let live = Rc::new(Cell::new(0));
        let inhibitor = Counting {
            live: Rc::clone(&live),
            refusal: None,
        };
        let mut notice = Vec::new();
        let awake = Awake::hold(watching(&live), &inhibitor, &mut notice);

        review(&awake);

        assert_eq!(*awake.passes.seen.borrow(), [1, 1]);
        assert_eq!(notice, b"");
        drop(awake);
        assert_eq!(live.get(), 0);
    }

    #[test]
    fn a_computer_that_cannot_hold_sleep_off_gets_one_line_and_the_review() {
        let live = Rc::new(Cell::new(0));
        let inhibitor = Counting {
            live: Rc::clone(&live),
            refusal: Some("no systemd-logind\non this machine"),
        };
        let mut notice = Vec::new();
        let awake = Awake::hold(watching(&live), &inhibitor, &mut notice);

        review(&awake);

        assert_eq!(*awake.passes.seen.borrow(), [0, 0]);
        assert_eq!(
            String::from_utf8(notice).unwrap(),
            "tj review could not keep the computer awake, so it may sleep during the review: \
             no systemd-logind on this machine\n"
        );
    }
}
