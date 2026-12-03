use display_full_error::DisplayFullErrorExt;
use thiserror::Error;

use super::{
    Brief, Candidate, Change, Outcome, Report, Reviewer, Standards, Status,
    ports::{Checkout, Forge, ForgeError, Passes, Unfinished},
};

/// The review's result could not be put on the pull request.
#[derive(Debug, Error)]
pub enum ReviewError {
    /// `pending` could not be set, so no pass ran.
    #[error("could not start the review")]
    Start(#[source] ForgeError),
    /// The comment or the final status could not be posted. TJ tried once more to set
    /// `error`, so the head doesn't keep `pending`.
    #[error("could not report the review")]
    Finish(#[source] ForgeError),
}

/// How a reported review ended.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Concluded {
    /// Its exit code is the command's.
    pub status: Status,
    /// As the status's description says it, before GitHub's length limit cuts it.
    pub verdict: String,
    /// Where the comment is on GitHub.
    pub comment: String,
}

/// Review `candidate`: set `pending`, run the built-in pass and the second pass in the
/// checkout, checking it after each, then post the comment and the final status.
///
/// A pass that gives no result TJ can trust ends the review with `error`, reported like a
/// verdict. A failure to report leaves no `pending` behind if GitHub accepts one more status.
pub fn review(
    forge: &impl Forge,
    passes: &impl Passes,
    checkout: &impl Checkout,
    candidate: &Candidate,
    change: &Change,
    reviewer: &Reviewer,
    standards: &Standards,
) -> Result<Concluded, ReviewError> {
    if let Err(error) = forge.start(candidate, reviewer) {
        // `pending` may have reached GitHub before the reply was lost.
        let _ = forge.abandon(candidate, &error.to_string_full());
        return Err(ReviewError::Start(error));
    }
    let passed = run(passes, checkout, candidate, change, standards);
    let outcome = match &passed {
        Ok((native, findings)) => Outcome::Reviewed { findings, native },
        Err(error) => Outcome::Incomplete(error),
    };
    let report = Report::new(candidate, reviewer, standards, outcome);
    match forge.finish(&report) {
        Ok(comment) => Ok(Concluded {
            status: report.status(),
            verdict: report.to_string(),
            comment,
        }),
        Err(error) => {
            // The second attempt fails too if GitHub is down; the first error explains why.
            let _ = forge.abandon(candidate, &error.to_string_full());
            Err(ReviewError::Finish(error))
        }
    }
}

/// Both passes, with the checkout checked after each.
fn run(
    passes: &impl Passes,
    checkout: &impl Checkout,
    candidate: &Candidate,
    change: &Change,
    standards: &Standards,
) -> Result<(String, super::Findings), Unfinished> {
    let native = passes.native(candidate).map_err(Unfinished::Pass)?;
    checkout.require_unchanged().map_err(Unfinished::Checkout)?;
    let brief = Brief::new(candidate, change, &native, standards).to_string();
    let findings = passes
        .judge(&brief)
        .map_err(Unfinished::Pass)?
        .read_in_full(change.held())
        .also_unread(change.unrendered());
    checkout.require_unchanged().map_err(Unfinished::Checkout)?;
    Ok((native, findings))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::domain::review::ports::{CheckoutError, PassError};
    use crate::domain::{
        client::{Client, Effort},
        forge::Oid,
        lane::Lane,
        review::{Finding, Findings, Kind, Location, Severity},
        standards::Conventions,
    };

    /// What the review did on GitHub, in order.
    #[derive(Default)]
    struct Recorded {
        calls: RefCell<Vec<String>>,
        refuse_finish: bool,
    }

    impl Forge for Recorded {
        fn start(&self, _: &Candidate, _: &Reviewer) -> Result<(), ForgeError> {
            self.calls.borrow_mut().push("pending".to_owned());
            Ok(())
        }

        fn finish(&self, report: &Report<'_>) -> Result<String, ForgeError> {
            if self.refuse_finish {
                return Err(ForgeError::new("post the comment", "HTTP 422".into()));
            }
            self.calls.borrow_mut().push(report.status().to_string());
            Ok("https://github.com/o/r/pull/1#comment".to_owned())
        }

        fn abandon(&self, _: &Candidate, reason: &str) -> Result<(), ForgeError> {
            self.calls.borrow_mut().push(format!("error: {reason}"));
            Ok(())
        }
    }

    /// A client whose passes answer as told.
    struct Told {
        interrupted: bool,
        findings: Vec<Finding>,
    }

    impl Passes for Told {
        fn native(&self, _: &Candidate) -> Result<String, PassError> {
            if self.interrupted {
                Err(PassError::Interrupted)
            } else {
                Ok("[P1] wrong".to_owned())
            }
        }

        fn judge(&self, brief: &str) -> Result<Findings, PassError> {
            assert!(brief.contains("<native-review>"));
            Ok(Findings::new(self.findings.clone(), Vec::new(), Vec::new()))
        }
    }

    /// A checkout that a pass may have changed after `changed_after` checks.
    struct Tree {
        checks: RefCell<u32>,
        changed_after: u32,
    }

    impl Checkout for Tree {
        fn require_unchanged(&self) -> Result<(), CheckoutError> {
            let mut checks = self.checks.borrow_mut();
            *checks += 1;
            if *checks > self.changed_after {
                Err(CheckoutError::Changed)
            } else {
                Ok(())
            }
        }
    }

    fn defect() -> Finding {
        Finding::new(
            Location::new("a.rs".to_owned(), None).unwrap(),
            Kind::Defect,
            Severity::High,
            None,
            "wrong".to_owned(),
            "breaks".to_owned(),
            Some(0),
        )
        .unwrap()
    }

    fn reviewed(
        forge: &Recorded,
        passes: &Told,
        changed_after: u32,
    ) -> Result<Concluded, ReviewError> {
        let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
        let candidate = Candidate::new(oid('a'), oid('b'));
        let reviewer = Reviewer::new(
            Client::Claude,
            Lane::L4,
            "sonnet".to_owned(),
            Effort::new("high".to_owned()).unwrap(),
        );
        let standards = Standards::new(Vec::new(), Conventions::new([]), None);
        let tree = Tree {
            checks: RefCell::new(0),
            changed_after,
        };
        let change = Change::new(vec!["a.rs".to_owned()]);
        review(
            forge, passes, &tree, &candidate, &change, &reviewer, &standards,
        )
    }

    #[test]
    fn a_defect_moves_pending_to_failure() {
        let forge = Recorded::default();
        let passes = Told {
            interrupted: false,
            findings: vec![defect()],
        };
        let concluded = reviewed(&forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Failure);
        assert_eq!(*forge.calls.borrow(), ["pending", "failure"]);
    }

    #[test]
    fn a_failed_pass_is_reported_as_error() {
        let forge = Recorded::default();
        let passes = Told {
            interrupted: true,
            findings: Vec::new(),
        };
        let concluded = reviewed(&forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Error);
        assert_eq!(*forge.calls.borrow(), ["pending", "error"]);
    }

    #[test]
    fn a_pass_that_changed_the_checkout_is_reported_as_error() {
        for changed_after in [0, 1] {
            let forge = Recorded::default();
            let passes = Told {
                interrupted: false,
                findings: Vec::new(),
            };
            let concluded = reviewed(&forge, &passes, changed_after).unwrap();
            assert_eq!(concluded.status, Status::Error, "{changed_after}");
            assert!(concluded.verdict.contains("changed the checkout"));
        }
    }

    #[test]
    fn a_review_that_cannot_be_reported_still_replaces_pending() {
        let forge = Recorded {
            refuse_finish: true,
            ..Recorded::default()
        };
        let passes = Told {
            interrupted: false,
            findings: Vec::new(),
        };
        let error = reviewed(&forge, &passes, 2).unwrap_err();
        assert!(matches!(error, ReviewError::Finish(_)));
        let calls = forge.calls.borrow();
        assert_eq!(calls[0], "pending");
        assert!(calls[1].starts_with("error: GitHub could not post the comment"));
    }
}
