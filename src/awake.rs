//! Keeping the computer from idle-sleeping while a review runs.
//!
//! A review takes longer than the idle timer, and nothing else holds sleep off while it waits:
//! a computer that slept mid-review left its reviewer's connections dead, so the review
//! looked stalled for hours (#492). Sleep that someone asks for, such as the power menu or
//! closing the lid, is not idle sleep, so it still happens.

use std::io::Write;

use display_full_error::DisplayFullErrorExt as _;
use thiserror::Error;

use crate::{domain::review::ports::Cause, escape::StrExt as _, excerpt::StrExt as _};

/// Why TJ holds off sleep, as the computer's list of sleep blockers shows it.
const REASON: &str = "tj review is running";

/// The computer offered no way to hold off idle sleep, or refused.
#[derive(Debug, Error)]
#[error("the computer offered no way to hold off sleep")]
pub struct HoldError(#[source] pub Cause);

/// The computer's way to hold off idle sleep.
pub trait Inhibitor {
    /// What keeps sleep held off until it is dropped.
    type Hold;

    /// Hold off idle sleep, until the hold is dropped.
    fn hold(&self) -> Result<Self::Hold, HoldError>;
}

/// The operating system's own: a systemd-logind `idle` lock on Linux, a power assertion on
/// macOS and an execution state on Windows. On Linux, a desktop that decides automatic suspend
/// from its own session inhibitors rather than logind's, as GNOME may, can still suspend: only
/// KDE Plasma has been checked.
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
pub struct Awake<H> {
    /// Nothing when the computer offered no way, which the review went on without.
    _hold: Option<H>,
}

impl<H> Awake<H> {
    /// Hold off idle sleep with `inhibitor`. When it can't, write one line to `notice` saying
    /// why, and go on: a review that may be slept through is better than none.
    pub fn hold(inhibitor: &impl Inhibitor<Hold = H>, notice: &mut impl Write) -> Self {
        let hold = match inhibitor.hold() {
            Ok(hold) => Some(hold),
            Err(error) => {
                // A failed write is ignored, because nothing is left to report it to.
                let _ = writeln!(
                    notice,
                    "tj review could not keep the computer awake, so it may sleep during the \
                     review: {}",
                    error.to_string_full().brief().for_terminal()
                );
                None
            }
        };
        Self { _hold: hold }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;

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

        fn hold(&self) -> Result<Hold, HoldError> {
            if let Some(refusal) = self.refusal {
                return Err(HoldError(refusal.into()));
            }
            self.live.set(self.live.get() + 1);
            Ok(Hold(Rc::clone(&self.live)))
        }
    }

    #[test]
    fn sleep_is_held_off_for_as_long_as_it_lives_and_released_after() {
        let live = Rc::new(Cell::new(0));
        let inhibitor = Counting {
            live: Rc::clone(&live),
            refusal: None,
        };
        let mut notice = Vec::new();

        let awake = Awake::hold(&inhibitor, &mut notice);

        assert_eq!(live.get(), 1);
        assert_eq!(notice, b"");
        drop(awake);
        assert_eq!(live.get(), 0);
    }

    #[test]
    fn a_computer_that_cannot_hold_sleep_off_gets_one_line_with_the_cause() {
        let inhibitor = Counting {
            live: Rc::default(),
            refusal: Some("no systemd-logind\non this machine"),
        };
        let mut notice = Vec::new();

        let awake = Awake::hold(&inhibitor, &mut notice);

        assert_eq!(inhibitor.live.get(), 0);
        assert_eq!(
            String::from_utf8(notice).unwrap(),
            "tj review could not keep the computer awake, so it may sleep during the review: \
             the computer offered no way to hold off sleep: no systemd-logind on this machine\n"
        );
        drop(awake);
    }
}
