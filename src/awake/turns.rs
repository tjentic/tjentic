use std::time::{Duration, Instant};

use super::{LONGEST_SETTLE, SETTLE};

/// How long a turn may work on after a sleep before what ends it is no longer the sleep's doing.
const RECOVERED: Duration = Duration::from_mins(10);

/// Follows a session's turns, to say when one that the computer slept through has come to rest.
pub struct Turns {
    /// Whether the session worked when last seen.
    worked: bool,
    /// When the computer last woke from a sleep that may have broken a turn.
    woke: Option<Instant>,
    /// How long the computer must then stay awake.
    settle: Duration,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            worked: false,
            woke: None,
            settle: SETTLE,
        }
    }
}

impl Turns {
    /// Take in whether the computer slept since the last look and whether the session works, or
    /// `None` where that can't be read. Returns whether the session rests after a turn that a
    /// sleep may have broken, with the computer awake for long enough since. It stays so until
    /// [`Self::settled`].
    pub fn look(&mut self, now: Instant, slept: bool, working: Option<bool>) -> bool {
        // Whether it worked as the computer slept is what the look before the sleep saw.
        if slept && (self.worked || self.woke.is_some()) {
            self.woke = Some(now);
        }
        let awake = self.woke.map(|woke| now.duration_since(woke));
        match working {
            None => false,
            Some(true) => {
                self.worked = true;
                if awake.is_some_and(|awake| awake >= RECOVERED) {
                    self.woke = None;
                }
                false
            }
            Some(false) => {
                if self.worked && awake.is_none() {
                    self.settle = SETTLE;
                }
                self.worked = false;
                awake.is_some_and(|awake| awake >= self.settle)
            }
        }
    }

    /// The turn that came to rest was dealt with: the session was `told` to go on, or had no need
    /// to be. Each turn in a row that a sleep breaks waits twice as long as the one before.
    pub fn settled(&mut self, told: bool) {
        self.woke = None;
        self.settle = if told {
            (self.settle * 2).min(LONGEST_SETTLE)
        } else {
            SETTLE
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKS: Option<bool> = Some(true);
    const RESTS: Option<bool> = Some(false);

    /// Looks at each of `looks`, given as the seconds since the start, whether the computer slept
    /// before it and what the session does, and returns the seconds of those that were due. Each
    /// of those is told to go on.
    fn due(looks: &[(u64, bool, Option<bool>)]) -> Vec<u64> {
        let start = Instant::now();
        let mut turns = Turns::default();
        looks
            .iter()
            .filter(|(at, slept, working)| {
                let due = turns.look(start + Duration::from_secs(*at), *slept, *working);
                if due {
                    turns.settled(true);
                }
                due
            })
            .map(|(at, _, _)| *at)
            .collect()
    }

    #[test]
    fn only_a_turn_the_computer_slept_through_is_due_and_once_it_stayed_awake() {
        for (what, looks, expected) in [
            (
                "a turn broken by a sleep",
                &[
                    (0, false, WORKS),
                    (1, true, RESTS),
                    (30, false, RESTS),
                    (31, false, RESTS),
                ][..],
                &[31][..],
            ),
            (
                "a sleep while the session rested",
                &[(0, false, RESTS), (1, true, RESTS), (60, false, RESTS)],
                &[],
            ),
            (
                "a turn no sleep touched",
                &[(0, false, WORKS), (1, false, RESTS), (60, false, RESTS)],
                &[],
            ),
            (
                "a computer that sleeps again before it settles",
                &[
                    (0, false, WORKS),
                    (1, true, RESTS),
                    (20, true, RESTS),
                    (40, false, RESTS),
                    (50, false, RESTS),
                ],
                &[50],
            ),
            (
                "a record that can't be read as it settles",
                &[
                    (0, false, WORKS),
                    (1, true, None),
                    (40, false, None),
                    (41, false, RESTS),
                ],
                &[41],
            ),
            (
                "a second sleep in a turn the user started",
                &[
                    (0, false, WORKS),
                    (1, true, RESTS),
                    (10, false, WORKS),
                    (20, true, WORKS),
                    (60, false, RESTS),
                ],
                &[60],
            ),
            (
                "a turn that worked on for long after the sleep",
                &[
                    (0, false, WORKS),
                    (1, true, WORKS),
                    (601, false, WORKS),
                    (602, false, RESTS),
                ],
                &[],
            ),
        ] {
            assert_eq!(due(looks), expected, "{what}");
        }
    }

    #[test]
    fn turns_broken_in_a_row_wait_longer_each_time_until_one_ends_untouched() {
        let broken_twice = [
            (0, false, WORKS),
            (1, true, RESTS),
            (31, false, RESTS),
            (32, false, WORKS),
            (40, true, RESTS),
            (70, false, RESTS),
            (100, false, RESTS),
        ];
        assert_eq!(due(&broken_twice), [31, 100]);

        let whole_between = [
            (0, false, WORKS),
            (1, true, RESTS),
            (31, false, RESTS),
            (32, false, WORKS),
            (33, false, RESTS),
            (34, false, WORKS),
            (40, true, RESTS),
            (70, false, RESTS),
        ];
        assert_eq!(due(&whole_between), [31, 70]);
    }
}
