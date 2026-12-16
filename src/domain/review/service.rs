use display_full_error::DisplayFullErrorExt;
use thiserror::Error;

use super::{
    Candidate, Change, Held, Outcome, Report, Standards, Status,
    ports::{Backlog, Checkout, Forge, ForgeError, Passes, Stage, Unfinished},
};

/// The review's result could not be put on the pull request.
#[derive(Debug, Error)]
pub enum ReviewError {
    /// `pending` could not be set, so no pass ran.
    #[error("could not start the review")]
    Start(#[source] ForgeError),
    /// The comment or the final status could not be posted. TJ tried once more to set
    /// `error`, so the head doesn't keep `pending`. The text of a comment GitHub didn't
    /// confirm is [`ForgeError::report`], so its findings aren't lost, and
    /// [`ForgeError::maybe_posted`] says whether GitHub may have posted it all the same.
    #[error("could not report the review")]
    Finish {
        /// Why posting failed.
        #[source]
        source: ForgeError,
        /// Why the review itself didn't finish, when it didn't, for the terminal.
        unfinished: Option<String>,
    },
}

impl ReviewError {
    /// Why the review itself didn't finish, when it got that far and didn't.
    pub fn unfinished(&self) -> Option<&str> {
        match self {
            Self::Start(_) => None,
            Self::Finish { unfinished, .. } => unfinished.as_deref(),
        }
    }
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
    /// Why the review didn't finish, with every error behind it, for the terminal only.
    pub cause: Option<String>,
}

/// Review `candidate`: set `pending`, run the built-in pass and the second pass in the
/// checkout, checking it after each, file the findings outside the change in `backlog`, then
/// post the comment and the final status.
///
/// A pass that gives no result TJ can trust ends the review with `error`, reported like a
/// verdict. A failure to report leaves no `pending` behind if GitHub accepts one more status.
pub fn review(
    forge: &impl Forge,
    passes: &impl Passes,
    checkout: &impl Checkout,
    backlog: &impl Backlog,
    candidate: &Candidate,
    change: &Change,
    standards: &Standards,
) -> Result<Concluded, ReviewError> {
    let reviewer = passes.reviewer();
    if let Err(error) = forge.start(candidate, reviewer) {
        // `pending` may have reached GitHub before the reply was lost.
        let _ = forge.abandon(candidate, &error.to_string());
        return Err(ReviewError::Start(error));
    }
    let passed = run(passes, checkout, backlog, candidate, change, standards);
    let outcome = match &passed {
        Ok((native, findings)) => Outcome::Reviewed { findings, native },
        Err(error) => Outcome::Incomplete(error),
    };
    let report = Report::new(candidate, reviewer, standards, outcome);
    let cause = match &passed {
        Err(error) => Some(error.to_string_full()),
        // Each path quoted and escaped, since the pull request names them.
        Ok((_, findings)) if !findings.unread().is_empty() => Some(format!(
            "the reviewer didn't read all of the change: {}",
            findings
                .unread()
                .iter()
                .map(|path| format!("{path:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Ok(_) => None,
    };
    match forge.finish(&report) {
        Ok(comment) => Ok(Concluded {
            status: report.status(),
            verdict: report.to_string(),
            comment,
            cause,
        }),
        Err(error) => {
            // The second attempt fails too if GitHub is down; the first error explains why.
            let _ = forge.abandon(candidate, &error.to_string());
            Err(ReviewError::Finish {
                source: error,
                unfinished: cause,
            })
        }
    }
}

/// Both passes, with the checkout checked after each, and the findings outside the change
/// filed once the reviewer has read all of it.
fn run(
    passes: &impl Passes,
    checkout: &impl Checkout,
    backlog: &impl Backlog,
    candidate: &Candidate,
    change: &Change,
    standards: &Standards,
) -> Result<(String, super::Findings), Unfinished> {
    let native = passes.native(candidate).map_err(Unfinished::Pass)?;
    checkout
        .require_unchanged(Stage::First)
        .map_err(Unfinished::Checkout)?;
    let mut findings = passes
        .judge(candidate, change, &native, standards)
        .map_err(Unfinished::Pass)?
        .withholding(standards)
        .read_in_full(change.held().iter().map(Held::path))
        .also_unread(change.unrendered());
    checkout
        .require_unchanged(Stage::Last)
        .map_err(Unfinished::Checkout)?;
    // A review that didn't read the whole change ends in error, so it files nothing.
    if findings.unread().is_empty() {
        findings.file(
            |finding| backlog.subject(finding),
            |subject| backlog.file(candidate, subject),
        );
    }
    Ok((native, findings))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::domain::review::ports::{CheckoutError, FileError, PassError, Stage};
    use crate::domain::{
        client::{Client, Effort, Family},
        forge::Oid,
        lane::{Decision, Lane, Setting},
        review::{Filed, Finding, Findings, Kind, Location, Reviewer, Scope, Severity},
        standards::Skills,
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
        unread: Vec<String>,
        reviewer: Reviewer,
    }

    impl Told {
        fn new(interrupted: bool, findings: Vec<Finding>) -> Self {
            Self {
                interrupted,
                findings,
                unread: Vec::new(),
                reviewer: Reviewer::new(
                    Client::Claude,
                    Decision {
                        lane: Lane::L4,
                        setting: Setting::new(
                            Family::Sonnet,
                            Effort::new("high".to_owned()).unwrap(),
                        ),
                        reason: "Ordinary review".to_owned(),
                    },
                ),
            }
        }
    }

    impl Passes for Told {
        fn reviewer(&self) -> &Reviewer {
            &self.reviewer
        }

        fn native(&self, _: &Candidate) -> Result<String, PassError> {
            if self.interrupted {
                Err(PassError::Interrupted)
            } else {
                Ok("[P1] wrong".to_owned())
            }
        }

        fn judge(
            &self,
            _: &Candidate,
            _: &Change,
            native: &str,
            _: &Standards,
        ) -> Result<Findings, PassError> {
            assert_eq!(native, "[P1] wrong");
            Ok(Findings::new(self.findings.clone(), Vec::new(), Vec::new())
                .also_unread(&self.unread))
        }
    }

    /// A checkout that a pass may have changed after `changed_after` checks.
    struct Tree {
        checks: RefCell<u32>,
        changed_after: u32,
    }

    impl Checkout for Tree {
        fn require_unchanged(&self, _: Stage) -> Result<(), CheckoutError> {
            let mut checks = self.checks.borrow_mut();
            *checks += 1;
            if *checks > self.changed_after {
                Err(CheckoutError::Changed)
            } else {
                Ok(())
            }
        }
    }

    /// A tracker that files each finding as the next number, refusing once it has filed
    /// `refuse_after`.
    #[derive(Default)]
    struct Numbered {
        filed: RefCell<Vec<String>>,
        refuse_after: Option<usize>,
        /// How it refuses.
        refusal: Option<fn() -> FileError>,
    }

    impl Backlog for Numbered {
        fn subject(&self, finding: &Finding) -> String {
            format!("{:?}", finding.subject())
        }

        fn file(&self, _: &Candidate, findings: &[&Finding]) -> Result<Filed, FileError> {
            if self.refuse_after == Some(self.filed.borrow().len()) {
                return Err(self.refusal.map_or_else(
                    || FileError::Refused("HTTP 410".into()),
                    |refusal| refusal(),
                ));
            }
            let mut filed = self.filed.borrow_mut();
            filed.push(
                findings
                    .iter()
                    .map(|finding| finding.summary())
                    .collect::<Vec<_>>()
                    .join(" + "),
            );
            Ok(Filed::new(format!("#{}", filed.len()), None))
        }
    }

    /// A finding on a file of its own, so each is filed as its own item.
    fn finding(severity: Severity, scope: Scope, exposes: bool) -> Finding {
        Finding::new(
            Location::new(format!("{severity}-{scope:?}.rs"), None).unwrap(),
            Kind::Defect,
            severity,
            None,
            format!("{severity} {scope:?}"),
            "breaks".to_owned(),
            Some(0),
        )
        .unwrap()
        .reaching(scope, exposes)
    }

    fn defect() -> Finding {
        finding(Severity::High, Scope::Change, false)
    }

    fn reviewed(
        forge: &Recorded,
        passes: &Told,
        changed_after: u32,
    ) -> Result<Concluded, ReviewError> {
        filed_in(&Numbered::default(), forge, passes, changed_after)
    }

    fn filed_in(
        backlog: &Numbered,
        forge: &Recorded,
        passes: &Told,
        changed_after: u32,
    ) -> Result<Concluded, ReviewError> {
        let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
        let candidate = Candidate::new(oid('a'), oid('b'));
        let standards = Standards::new(Vec::new(), Skills::new([]), Vec::new());
        let tree = Tree {
            checks: RefCell::new(0),
            changed_after,
        };
        let change = Change::new(vec!["a.rs".to_owned()]);
        review(
            forge, passes, &tree, backlog, &candidate, &change, &standards,
        )
    }

    #[test]
    fn a_defect_moves_pending_to_failure() {
        let forge = Recorded::default();
        let passes = Told::new(false, vec![defect()]);
        let concluded = reviewed(&forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Failure);
        assert_eq!(*forge.calls.borrow(), ["pending", "failure"]);
    }

    #[test]
    fn a_failed_pass_is_reported_as_error() {
        let forge = Recorded::default();
        let passes = Told::new(true, Vec::new());
        let concluded = reviewed(&forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Error);
        assert_eq!(*forge.calls.borrow(), ["pending", "error"]);
    }

    #[test]
    fn a_pass_that_changed_the_checkout_is_reported_as_error() {
        for changed_after in [0, 1] {
            let forge = Recorded::default();
            let passes = Told::new(false, Vec::new());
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
        let passes = Told::new(false, Vec::new());
        let error = reviewed(&forge, &passes, 2).unwrap_err();
        assert!(matches!(error, ReviewError::Finish { .. }));
        assert_eq!(error.unfinished(), None);
        let calls = forge.calls.borrow();
        assert_eq!(calls[0], "pending");
        assert!(calls[1].starts_with("error: GitHub could not post the comment"));
    }

    #[test]
    fn why_a_review_did_not_finish_outlives_a_failed_report() {
        let forge = Recorded {
            refuse_finish: true,
            ..Recorded::default()
        };
        let passes = Told::new(false, Vec::new());
        let error = reviewed(&forge, &passes, 0).unwrap_err();
        let unfinished = error.unfinished().unwrap();
        assert!(unfinished.contains("changed the checkout"), "{unfinished}");

        let mut passes = Told::new(false, Vec::new());
        passes.unread = vec!["a.rs".to_owned()];
        let error = reviewed(&forge, &passes, 2).unwrap_err();
        assert_eq!(
            error.unfinished(),
            Some("the reviewer didn't read all of the change: \"a.rs\"")
        );
    }

    #[test]
    fn only_a_serious_finding_blocks_and_one_outside_the_change_is_filed() {
        let backlog = Numbered::default();
        let forge = Recorded::default();
        let passes = Told::new(
            false,
            vec![
                finding(Severity::Medium, Scope::Change, false),
                finding(Severity::Low, Scope::Outside, false),
            ],
        );
        let concluded = filed_in(&backlog, &forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Success);
        assert_eq!(
            concluded.verdict,
            "No blocking findings in aaaaaaa..bbbbbbb: 1 to fix in this PR, 1 filed"
        );
        assert_eq!(*backlog.filed.borrow(), ["LOW Outside"]);
    }

    #[test]
    fn a_serious_or_exposing_finding_blocks_and_is_never_filed() {
        for blocking in [
            finding(Severity::Critical, Scope::Outside, false),
            finding(Severity::High, Scope::Outside, false),
            finding(Severity::Low, Scope::Outside, true),
        ] {
            let backlog = Numbered::default();
            let forge = Recorded::default();
            let passes = Told::new(false, vec![blocking.clone()]);
            let concluded = filed_in(&backlog, &forge, &passes, 2).unwrap();
            assert_eq!(concluded.status, Status::Failure, "{blocking:?}");
            assert!(backlog.filed.borrow().is_empty(), "{blocking:?}");
        }
    }

    #[test]
    fn a_finding_that_cannot_be_filed_does_not_change_the_status() {
        let backlog = Numbered {
            refuse_after: Some(1),
            ..Numbered::default()
        };
        let forge = Recorded::default();
        let passes = Told::new(
            false,
            vec![
                finding(Severity::High, Scope::Change, false),
                finding(Severity::Low, Scope::Outside, false),
                finding(Severity::Medium, Scope::Outside, false),
            ],
        );
        let concluded = filed_in(&backlog, &forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Failure);
        assert_eq!(*backlog.filed.borrow(), ["LOW Outside"]);
        assert_eq!(*forge.calls.borrow(), ["pending", "failure"]);
    }

    #[test]
    fn a_stop_while_filing_leaves_the_status_to_the_findings() {
        let backlog = Numbered {
            refuse_after: Some(0),
            refusal: Some(|| FileError::Interrupted(None)),
            ..Numbered::default()
        };
        let forge = Recorded::default();
        let passes = Told::new(false, vec![finding(Severity::Low, Scope::Outside, false)]);
        let concluded = filed_in(&backlog, &forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Success);
        assert!(
            concluded.verdict.ends_with("0 filed, 1 not filed"),
            "{}",
            concluded.verdict
        );
    }

    #[test]
    fn nowhere_to_file_files_nothing_and_does_not_block() {
        let backlog = Numbered {
            refuse_after: Some(0),
            refusal: Some(|| FileError::Unavailable("Issues are off".to_owned())),
            ..Numbered::default()
        };
        let forge = Recorded::default();
        let passes = Told::new(
            false,
            vec![
                finding(Severity::Medium, Scope::Change, false),
                finding(Severity::Low, Scope::Outside, false),
            ],
        );
        let concluded = filed_in(&backlog, &forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Success);
        assert!(
            concluded
                .verdict
                .ends_with(": 1 to fix in this PR, 0 filed, 1 not filed"),
            "{}",
            concluded.verdict
        );
    }
}
