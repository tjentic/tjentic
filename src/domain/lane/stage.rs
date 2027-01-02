//! What a session's own work is now, as it was last judged, so that TJ can ask again when the
//! work becomes another kind: a design that goes on into its build.

use super::{Lane, judgement::Work};

/// The work a session does itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    lane: Lane,
    is_code: bool,
}

impl Stage {
    /// Work on `lane` that nobody judged as writing code, such as what a handoff gave a new tab.
    pub fn on(lane: Lane) -> Self {
        Self {
            lane,
            is_code: false,
        }
    }

    /// `work`, which its agent judged to stay with it on `lane`.
    pub fn judged(lane: Lane, work: &Work) -> Self {
        Self {
            lane,
            is_code: matches!(work, Work::Code(_)),
        }
    }

    /// Its lane.
    pub fn lane(self) -> Lane {
        self.lane
    }

    /// Whether code is part of it: its agent judged the code itself, or its lane is for work that
    /// writes some, as neither of the two for design, judgment and review is.
    pub fn has_code(self) -> bool {
        self.is_code || self.lane >= Lane::L3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn design_and_review_have_no_code_until_the_code_is_judged() {
        let task = Work::Task("Design the export".to_owned());
        let code = Work::Code("Write export.rs".to_owned());
        for (stage, expected) in [
            (Stage::on(Lane::L1), false),
            (Stage::on(Lane::L2), false),
            (Stage::on(Lane::L3), true),
            (Stage::judged(Lane::L1, &task), false),
            (Stage::judged(Lane::L6, &task), true),
            (Stage::judged(Lane::L1, &code), true),
        ] {
            assert_eq!(stage.has_code(), expected, "{stage:?}");
        }
    }
}
