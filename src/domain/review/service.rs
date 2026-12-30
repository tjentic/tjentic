use std::ops::ControlFlow;

use display_full_error::DisplayFullErrorExt;
use thiserror::Error;

use super::{
    Candidate, Change, Findings, Held, Outcome, Report, Round, Standards, Status,
    ports::{
        Backlog, Checkout, Forge, ForgeError, Keep, KeepError, PassError, Passes, Stage, Unfinished,
    },
    record::{Ledger, Posted, Progress, Record, Settled, Settlement},
    unposted::Unposted,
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
        /// Whether the finished review was kept for the next run to post, when its comment
        /// wasn't posted.
        kept: Option<Result<(), KeepError>>,
    },
}

impl ReviewError {
    /// Whether a finished review whose comment wasn't posted was kept for the next run. `None`
    /// when there was none to keep.
    pub fn kept(&self) -> Option<&Result<(), KeepError>> {
        match self {
            Self::Start(_) => None,
            Self::Finish { kept, .. } => kept.as_ref(),
        }
    }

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
    /// As the status's description says it, before GitHub's length limit cuts it, for the
    /// terminal only: a file it names is escaped, but not made inert for GitHub.
    pub verdict: String,
    /// Where the comment is on GitHub.
    pub comment: String,
    /// Why the review didn't finish, with every error behind it, for the terminal only.
    pub cause: Option<String>,
    /// Why the comment doesn't say what TJ filed after posting it, with every error behind it,
    /// for the terminal only.
    pub stale: Option<String>,
}

/// What a review runs on: GitHub, the client's passes, the checkout they run in, where
/// findings are filed, and where a finished review is kept until GitHub has it.
#[derive(Debug, Clone, Copy)]
pub struct Ports<'a, F, P, C, B, K> {
    /// The pull request on GitHub.
    pub forge: &'a F,
    /// The client's passes.
    pub passes: &'a P,
    /// The checkout the passes run in.
    pub checkout: &'a C,
    /// Where findings are filed.
    pub backlog: &'a B,
    /// Where a finished review is kept until GitHub has it.
    pub keep: &'a K,
}

/// Apply the decisions ticked in `posted`'s comment to its record, filing each finding ticked
/// to follow up in `backlog`.
pub fn decide(backlog: &impl Backlog, posted: Posted) -> Ledger {
    Ledger::decided(posted, |tracked, comment, origin| {
        backlog.follow_up(tracked, comment, origin)
    })
}

/// Whether a comment for `ledger`'s record offers boxes to follow findings up: only when a
/// finding is open to tick, and `backlog` can file it. The tracker is asked only then.
fn follows_up(backlog: &impl Backlog, ledger: &Ledger) -> bool {
    ledger.record().open().next().is_some() && backlog.files()
}

/// Review `candidate` as the next round of `ledger`'s record: set `pending`, review the change
/// and apply the standards in the checkout, checking it after each, merge the answer into the
/// record, file the findings outside the change, then post the comment, with the record at its
/// end, and the final status. Then file the findings that can wait, from the record posted, so
/// a later run finds the same item, and say so in that comment: a failure there leaves the
/// review as it was posted.
///
/// When the passes' model reaches a usage or spend limit, both run again on the next model that
/// stands in for it, until one has room or none is left, and the report says so. This review alone changes model.
///
/// A pass that gives no result TJ can trust, or an answer missing a verdict, ends the review
/// with `error`, reported like a verdict, and posts no record. A failure to report leaves no
/// `pending` behind if GitHub accepts one more status, and an unposted comment's findings
/// for the terminal. When another review posted a newer record first, this one posts nothing
/// and leaves that record's status; boxes ticked meanwhile on the comment it read are applied
/// before it posts. A review that finished is kept before it is posted, and dropped once its
/// comment is, so [`deliver`] can post one GitHub never got.
pub fn review<F: Forge, P: Passes, C: Checkout, B: Backlog, K: Keep>(
    ports: &Ports<'_, F, P, C, B, K>,
    candidate: &Candidate,
    change: &Change,
    standards: &Standards,
    mut ledger: Ledger,
) -> Result<Concluded, ReviewError> {
    let &Ports {
        forge,
        passes,
        checkout,
        backlog,
        keep,
    } = ports;
    if let Err(error) = forge.start(candidate, passes.reviewer()) {
        // `pending` may have reached GitHub before the reply was lost.
        let _ = forge.abandon(candidate.head(), &error.to_string());
        return Err(ReviewError::Start(error));
    }
    let mut attempt = |passes: &P| {
        run(
            passes,
            checkout,
            backlog,
            candidate,
            change,
            standards,
            ledger.record_mut(),
        )
    };
    let mut passed = attempt(passes);
    // A failed pass leaves the record as it was, so the whole review can run again.
    let mut stand_in: Option<P> = None;
    while let Err(Unfinished::Pass(PassError::Failed { limited: true, .. })) = &passed {
        // A failed pass returned before its checkout check. No substitute may inherit
        // changes made by the previous reviewer.
        if let Err(error) = checkout.require_unchanged(Stage::First) {
            passed = Err(Unfinished::Checkout(error));
            break;
        }
        let next = match stand_in.as_ref().unwrap_or(passes).stand_in() {
            Ok(Some(next)) => next,
            Ok(None) => break,
            Err(error) => {
                passed = Err(Unfinished::Pass(error));
                break;
            }
        };
        passed = attempt(&next);
        stand_in = Some(next);
    }
    let reviewer = stand_in.as_ref().unwrap_or(passes).reviewer();
    // Just before posting: a newer record wins, and boxes ticked on the comment read while the
    // review ran are applied to the merged record, counting as if ticked before the round, so
    // no tick is lost.
    let newest = forge.record();
    if let Ok(Some(newest)) = &newest {
        if ledger.is_behind(newest) {
            return yielded(forge, newest.clone(), candidate);
        }
        if let Ok((_, _, Some(progress))) = &mut passed {
            ledger.tick_late(newest, Some(progress), |tracked, comment, origin| {
                backlog.follow_up(tracked, comment, origin)
            });
        }
    }
    let follows_up = passed.is_ok() && follows_up(backlog, &ledger);
    let cause = match &passed {
        Err(error) => Some(error.to_string_full()),
        // Each path quoted and escaped, since the pull request names them.
        Ok((_, findings, _)) if !findings.unread().is_empty() => Some(format!(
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
    let outcome = match &passed {
        Ok((native, findings, _)) => Outcome::Reviewed { findings, native },
        Err(error) => Outcome::Incomplete(error),
    };
    let mut report = Report::new(candidate, reviewer, standards, outcome);
    if let Ok((_, _, Some(progress))) = &passed {
        report = report.with_round(Round::new(&ledger, progress, follows_up));
    }
    let written = forge.write(&report);
    // Before posting, so a run killed while it posts loses nothing. Only a review that finished
    // is worth posting later.
    let mut kept = match (&written, &passed) {
        (Ok(written), Ok((_, _, Some(progress)))) if written.status() != Status::Error => {
            // The run that posts it files nothing, so its status promises no filing.
            let verdict = report
                .with_round(Round::new(&ledger, progress, false))
                .to_string();
            Some(keep.keep(&Unposted::of(
                candidate.head(),
                forge.base(),
                &ledger,
                written.clone().described(verdict),
            )))
        }
        _ => None,
    };
    // Without knowing which record is newest, none can be posted, so the findings go to the
    // terminal instead.
    let posted = match newest {
        Err(error) => Err(error.unposted(forge.draft(&report))),
        Ok(_) => written.and_then(|written| forge.finish(candidate.head(), &written)),
    };
    // Once the comment is posted, it holds the record.
    if posted
        .as_ref()
        .err()
        .is_none_or(|error| error.report().is_none())
    {
        keep.discard();
        kept = None;
    }
    match posted {
        Ok(comment) => {
            let mut concluded = Concluded {
                status: report.status(),
                verdict: report.to_string(),
                comment: comment.url().to_owned(),
                cause,
                stale: None,
            };
            if let Ok((_, _, Some(progress))) = &passed
                && follows_up
                && ledger.waiting().next().is_some()
            {
                ledger.file_waiting(&comment, |tracked, comment, origin| {
                    backlog.follow_up(tracked, comment, origin)
                });
                let report = Report::new(candidate, reviewer, standards, outcome)
                    .with_round(Round::new(&ledger, progress, follows_up));
                match forge.amend(&comment, &report) {
                    Ok(()) => concluded.verdict = report.to_string(),
                    Err(error) => concluded.stale = Some(error.to_string_full()),
                }
            }
            Ok(concluded)
        }
        Err(source) => {
            // The second attempt fails too if GitHub is down; the first error explains why.
            let _ = forge.abandon(candidate.head(), &source.to_string());
            Err(ReviewError::Finish {
                source,
                unfinished: cause,
                kept,
            })
        }
    }
}

/// Post `unposted`, a finished review an earlier run couldn't, with no reviewer. It files nothing
/// more, since only a run that reviewed can name an item in the comment it posted: a finding that
/// can wait stays open, with its boxes. The pull request is read again just before, and a review
/// that no longer fits what it holds, its head, its base branch's tip, its newest record or the
/// boxes ticked there, is dropped with nothing posted: `None`, so the caller reviews as if none
/// had been kept. One GitHub refuses for good is dropped too, so the next run reviews.
pub fn deliver(
    forge: &impl Forge,
    keep: &impl Keep,
    unposted: &Unposted,
) -> Result<Option<Concluded>, ReviewError> {
    let written = unposted.written();
    let failed = |source: ForgeError| {
        let _ = forge.abandon(unposted.head(), &source.to_string());
        let kept = if source.report().is_none() {
            keep.discard();
            None
        } else if source.is_refused() {
            keep.discard();
            Some(Err(KeepError("GitHub refused it again".into())))
        } else {
            Some(Ok(()))
        };
        ReviewError::Finish {
            source,
            unfinished: None,
            kept,
        }
    };
    let unread = |error: ForgeError| failed(error.unposted(written.parts().join("\n")));
    let newest = forge.record().map_err(unread)?;
    let (head, base) = forge.now().map_err(unread)?;
    if !unposted.fits(&head, &base, newest.as_ref()) {
        keep.discard();
        return Ok(None);
    }
    let comment = forge.finish_again(&head, written).map_err(failed)?;
    keep.discard();
    Ok(Some(Concluded {
        status: written.status(),
        verdict: written.verdict().to_owned(),
        comment: comment.url().to_owned(),
        cause: None,
        stale: None,
    }))
}

/// Set the status of a run of `candidate` that reviewed nothing and changed nothing in
/// `ledger`'s record: one that waits for a decision, or finds nothing new since the record.
/// When another review posted a newer record first, that record's status stands instead.
pub fn restate(
    forge: &impl Forge,
    settled: Settled,
    ledger: &Ledger,
    candidate: &Candidate,
) -> Result<Concluded, ReviewError> {
    if let ControlFlow::Break(concluded) = reread(forge, ledger, candidate)? {
        return Ok(concluded);
    }
    settle(forge, Settlement::new(settled, ledger, candidate, false))
}

/// Report a run of `candidate` that reviewed nothing but changed `ledger`'s record: decisions
/// applied, or the record carried to a head whose author changed nothing. It posts a comment
/// with the record, unless another review posted a newer one first, after applying any box
/// ticked since the record was read.
pub fn conclude(
    forge: &impl Forge,
    backlog: &impl Backlog,
    settled: Settled,
    ledger: &mut Ledger,
    candidate: &Candidate,
) -> Result<Concluded, ReviewError> {
    match reread(forge, ledger, candidate)? {
        ControlFlow::Break(concluded) => return Ok(concluded),
        ControlFlow::Continue(Some(newest)) => {
            ledger.tick_late(&newest, None, |tracked, comment, origin| {
                backlog.follow_up(tracked, comment, origin)
            });
        }
        ControlFlow::Continue(None) => {}
    }
    let follows_up = follows_up(backlog, ledger);
    settle(
        forge,
        Settlement::new(settled, ledger, candidate, follows_up),
    )
}

/// The newest record on GitHub, read again just before a run that reviewed nothing reports, so
/// a record another review posted meanwhile wins: the run then ends as [`yielded`] ends it.
fn reread(
    forge: &impl Forge,
    ledger: &Ledger,
    candidate: &Candidate,
) -> Result<ControlFlow<Concluded, Option<Posted>>, ReviewError> {
    match forge.record() {
        Ok(Some(newest)) if ledger.is_behind(&newest) => {
            yielded(forge, newest, candidate).map(ControlFlow::Break)
        }
        Ok(newest) => Ok(ControlFlow::Continue(newest)),
        Err(source) => {
            let _ = forge.abandon(candidate.head(), &source.to_string());
            Err(ReviewError::Finish {
                source,
                unfinished: None,
                kept: None,
            })
        }
    }
}

/// Report `settlement` on GitHub.
fn settle(forge: &impl Forge, settlement: Settlement<'_>) -> Result<Concluded, ReviewError> {
    let comment = forge.settle(&settlement).map_err(|source| {
        let _ = forge.abandon(settlement.head(), &source.to_string());
        ReviewError::Finish {
            source,
            unfinished: None,
            kept: None,
        }
    })?;
    Ok(Concluded {
        status: settlement.status(),
        // The domain names no adapter, so the standard library escapes each file.
        verdict: settlement.description(|file| file.escape_debug().to_string()),
        comment,
        cause: None,
        stale: None,
    })
}

/// Leave `newer`, a record another review posted first, as the word on `candidate`'s head: its
/// status again when it covers that head, and otherwise `error`, since nothing posted covers
/// it.
fn yielded(
    forge: &impl Forge,
    newer: Posted,
    candidate: &Candidate,
) -> Result<Concluded, ReviewError> {
    let head = candidate.head();
    if newer.record().head() == head {
        let ledger = Ledger::kept(newer);
        let mut concluded = settle(
            forge,
            Settlement::new(Settled::Again, &ledger, candidate, false),
        )?;
        concluded.verdict = format!("Another review finished first. {}", concluded.verdict);
        return Ok(concluded);
    }
    let reason = "another review posted a newer record first: run tj review again";
    forge
        .abandon(head, reason)
        .map_err(|source| ReviewError::Finish {
            source,
            unfinished: None,
            kept: None,
        })?;
    Ok(Concluded {
        status: Status::Error,
        verdict: format!("Review did not finish: {reason}"),
        comment: newer.comment().url().to_owned(),
        cause: None,
        stale: None,
    })
}

/// Both passes, with the checkout checked after each, the answer merged into `record`, and the
/// findings outside the change filed once the reviewer has read all of it. A review that
/// didn't read all of it merges nothing.
fn run(
    passes: &impl Passes,
    checkout: &impl Checkout,
    backlog: &impl Backlog,
    candidate: &Candidate,
    change: &Change,
    standards: &Standards,
    record: &mut Record,
) -> Result<(String, Findings, Option<Progress>), Unfinished> {
    let native = passes.review(candidate).map_err(Unfinished::Pass)?;
    checkout
        .require_unchanged(Stage::First)
        .map_err(Unfinished::Checkout)?;
    let mut findings = passes
        .judge(candidate, change, &native, standards, record)
        .map_err(Unfinished::Pass)?
        .read_in_full(change.held().iter().map(Held::path))
        .also_unread(change.unrendered());
    checkout
        .require_unchanged(Stage::Last)
        .map_err(Unfinished::Checkout)?;
    // A review that didn't read the whole change ends in error, so it files nothing.
    if !findings.unread().is_empty() {
        return Ok((native, findings, None));
    }
    let progress = record
        .merge(candidate, &mut findings, &checkout.folder())
        .map_err(Unfinished::Round)?;
    findings.file(
        |finding| backlog.subject(finding),
        |subject| backlog.file(candidate, subject),
    );
    // Whatever isn't filed yet is kept in the record, open, until it is filed or waived.
    record.keep_unfiled(&mut findings, || backlog.files(), &checkout.folder());
    Ok((native, findings, Some(progress)))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use std::num::NonZeroU32;

    use super::*;
    use crate::domain::review::ports::{CheckoutError, FileError, Stage};
    use crate::domain::review::unposted::Written;
    use crate::domain::{
        client::Effort,
        forge::Oid,
        lane::Lane,
        review::{
            Base, Filed, Finding, Findings, Kind, Location, Model, Reviewer, Scope, Severity,
            record::{
                Action, Cap, Comment, Decisions, FindingId, Next, Recommendation, Tracked, Verdict,
            },
        },
        slug::Slug,
        standards::Skills,
    };

    /// What the review did on GitHub, in order.
    struct Recorded {
        calls: RefCell<Vec<String>>,
        base: Base,
        refuse_finish: bool,
        /// Whether reading the newest record fails.
        refuse_newest: bool,
        /// The newest record on GitHub when the review reports: another review's, or the one
        /// it read, with whatever boxes are ticked by then.
        newest: Option<Posted>,
    }

    impl Default for Recorded {
        fn default() -> Self {
            Self {
                calls: RefCell::default(),
                base: Base::new("main".to_owned(), oid('a')),
                refuse_finish: false,
                refuse_newest: false,
                newest: None,
            }
        }
    }

    /// A finished review kept in memory.
    #[derive(Default)]
    struct Shelf(RefCell<Option<Unposted>>);

    impl Keep for Shelf {
        fn keep(&self, unposted: &Unposted) -> Result<(), KeepError> {
            *self.0.borrow_mut() = Some(unposted.clone());
            Ok(())
        }

        fn discard(&self) {
            *self.0.borrow_mut() = None;
        }
    }

    impl Forge for Recorded {
        fn base(&self) -> &Base {
            &self.base
        }

        fn now(&self) -> Result<(Oid, Base), ForgeError> {
            Ok((oid('b'), self.base.clone()))
        }

        fn write(&self, report: &Report<'_>) -> Result<Written, ForgeError> {
            Ok(Written::new(
                report.status(),
                report.to_string(),
                vec![self.draft(report)],
            ))
        }

        fn start(&self, _: &Candidate, _: &Reviewer) -> Result<(), ForgeError> {
            self.calls.borrow_mut().push("pending".to_owned());
            Ok(())
        }

        fn finish(&self, _: &Oid, written: &Written) -> Result<Comment, ForgeError> {
            if self.refuse_finish {
                return Err(ForgeError::new("post the comment", "HTTP 422".into())
                    .unposted(written.parts().join("\n")));
            }
            self.calls.borrow_mut().push(written.status().to_string());
            Ok(Comment::new(
                1,
                "https://github.com/o/r/pull/1#comment".to_owned(),
            ))
        }

        fn finish_again(&self, head: &Oid, written: &Written) -> Result<Comment, ForgeError> {
            self.finish(head, written)
        }

        fn amend(&self, _: &Comment, _: &Report<'_>) -> Result<(), ForgeError> {
            self.calls.borrow_mut().push("amended".to_owned());
            Ok(())
        }

        fn abandon(&self, _: &Oid, reason: &str) -> Result<(), ForgeError> {
            self.calls.borrow_mut().push(format!("error: {reason}"));
            Ok(())
        }

        fn record(&self) -> Result<Option<Posted>, ForgeError> {
            if self.refuse_newest {
                return Err(ForgeError::new("read the review record", "HTTP 502".into()));
            }
            Ok(self.newest.clone())
        }

        fn draft(&self, report: &Report<'_>) -> String {
            let summaries: Vec<&str> = match report.outcome() {
                Outcome::Reviewed { findings, .. } => {
                    findings.kept().iter().map(Finding::summary).collect()
                }
                Outcome::Incomplete(_) => Vec::new(),
            };
            format!("{}: {}", report.status(), summaries.join(", "))
        }

        fn settle(&self, settlement: &Settlement<'_>) -> Result<String, ForgeError> {
            let posted = if settlement.posts() { "posted " } else { "" };
            self.calls
                .borrow_mut()
                .push(format!("{posted}{}", settlement.status()));
            Ok(settlement
                .ledger()
                .read()
                .map_or_else(String::new, |comment| comment.url().to_owned()))
        }
    }

    /// A client whose passes answer as told.
    struct Told {
        interrupted: bool,
        findings: Vec<Finding>,
        verdicts: Vec<(FindingId, bool)>,
        unread: Vec<String>,
        reviewer: Reviewer,
    }

    impl Told {
        fn new(interrupted: bool, findings: Vec<Finding>) -> Self {
            Self {
                interrupted,
                findings,
                verdicts: Vec::new(),
                unread: Vec::new(),
                reviewer: Reviewer::new(
                    Slug::parse("claude").unwrap(),
                    Lane::L4,
                    Model::new("sonnet".to_owned(), Effort::new("high".to_owned()).unwrap())
                        .unwrap(),
                ),
            }
        }
    }

    impl Passes for Told {
        fn reviewer(&self) -> &Reviewer {
            &self.reviewer
        }

        fn stand_in(&self) -> Result<Option<Self>, PassError> {
            Ok(None)
        }

        fn review(&self, _: &Candidate) -> Result<String, PassError> {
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
            _: &Record,
        ) -> Result<Findings, PassError> {
            assert_eq!(native, "[P1] wrong");
            Ok(Findings::new(self.findings.clone(), Vec::new(), Vec::new())
                .with_verdicts(
                    self.verdicts
                        .iter()
                        .map(|(id, fixed)| (*id, verdict(*fixed)))
                        .collect(),
                )
                .also_unread(&self.unread))
        }
    }

    /// A verdict with its evidence, recommending a fix when not fixed.
    fn verdict(fixed: bool) -> Verdict {
        let recommendation =
            (!fixed).then(|| Recommendation::new(Action::Fix, "fix it".to_owned()));
        Verdict::new(fixed, "seen".to_owned(), recommendation)
    }

    /// A checkout that a pass may have changed after `changed_after` checks.
    struct Tree {
        checks: RefCell<u32>,
        changed_after: u32,
    }

    impl Checkout for Tree {
        fn folder(&self) -> Vec<String> {
            vec!["/review/checkout".to_owned()]
        }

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

        fn files(&self) -> bool {
            true
        }

        fn follow_up(&self, tracked: &Tracked, _: &Comment, _: u64) -> Result<Filed, FileError> {
            let mut filed = self.filed.borrow_mut();
            filed.push(tracked.id().to_string());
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

    fn oid(c: char) -> Oid {
        Oid::parse(&c.to_string().repeat(40)).unwrap()
    }

    fn filed_in(
        backlog: &Numbered,
        forge: &Recorded,
        passes: &Told,
        changed_after: u32,
    ) -> Result<Concluded, ReviewError> {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let record = Record::new(NonZeroU32::new(7).unwrap(), Cap::default(), &candidate);
        reviewed_on(
            backlog,
            forge,
            passes,
            changed_after,
            Ledger::first(record, 0),
        )
    }

    fn reviewed_on(
        backlog: &Numbered,
        forge: &Recorded,
        passes: &Told,
        changed_after: u32,
        ledger: Ledger,
    ) -> Result<Concluded, ReviewError> {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let standards = Standards::new(Vec::new(), Skills::new([]), Vec::new());
        let tree = Tree {
            checks: RefCell::new(0),
            changed_after,
        };
        let change = Change::new(vec!["a.rs".to_owned()]);
        let ports = Ports {
            forge,
            passes,
            checkout: &tree,
            backlog,
            keep: &Shelf::default(),
        };
        review(&ports, &candidate, &change, &standards, ledger)
    }

    /// The record after a first review of head `b…` found one blocking finding, R1-1, posted
    /// in comment 1.
    fn posted(decisions: Decisions) -> Posted {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let mut record = Record::new(NonZeroU32::new(7).unwrap(), Cap::default(), &candidate);
        let mut findings = Findings::new(vec![defect()], Vec::new(), Vec::new());
        record.merge(&candidate, &mut findings, &[]).unwrap();
        Posted::new(
            record,
            decisions,
            Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned()),
        )
    }

    #[test]
    fn a_box_ticked_while_the_review_runs_is_applied_before_it_posts() {
        let backlog = Numbered::default();
        let ledger = decide(&backlog, posted(Decisions::default()));
        let waive = FindingId::parse("R1-1").unwrap();
        let forge = Recorded {
            newest: Some(posted(Decisions::new(false, vec![waive], Vec::new()))),
            ..Recorded::default()
        };
        let mut passes = Told::new(false, Vec::new());
        passes.verdicts = vec![(waive, false)];

        let concluded = reviewed_on(&backlog, &forge, &passes, 2, ledger).unwrap();

        assert_eq!(concluded.status, Status::Success, "{}", concluded.verdict);
        assert_eq!(*forge.calls.borrow(), ["pending", "success"]);
    }

    #[test]
    fn a_box_ticked_while_the_review_runs_counts_before_its_round() {
        let backlog = Numbered::default();
        let ledger = decide(&backlog, posted(Decisions::default()));
        let waive = FindingId::parse("R1-1").unwrap();
        let forge = Recorded {
            newest: Some(posted(Decisions::new(false, vec![waive], Vec::new()))),
            ..Recorded::default()
        };
        // Without the waive, this round fixed none of the blockers it began with and raised a
        // new one, so it would hand over.
        let mut passes = Told::new(false, vec![defect()]);
        passes.verdicts = vec![(waive, false)];

        let concluded = reviewed_on(&backlog, &forge, &passes, 2, ledger).unwrap();

        assert_eq!(concluded.status, Status::Failure);
        assert_eq!(
            concluded.verdict,
            "1 blocking finding in aaaaaaa..bbbbbbb after round 2"
        );
    }

    #[test]
    fn a_box_ticked_before_a_recount_posts_is_applied_too() {
        let backlog = Numbered::default();
        let mut ledger = decide(&backlog, posted(Decisions::default()));
        let waive = FindingId::parse("R1-1").unwrap();
        let forge = Recorded {
            newest: Some(posted(Decisions::new(false, vec![waive], Vec::new()))),
            ..Recorded::default()
        };

        let concluded = conclude(
            &forge,
            &backlog,
            Settled::Recount,
            &mut ledger,
            &Candidate::new("main".to_owned(), oid('a'), oid('b')),
        )
        .unwrap();

        assert_eq!(concluded.status, Status::Success, "{}", concluded.verdict);
        assert!(!ledger.record().find(waive).unwrap().is_open());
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
    fn findings_that_cannot_be_posted_for_want_of_the_newest_record_reach_the_terminal() {
        let forge = Recorded {
            refuse_newest: true,
            ..Recorded::default()
        };
        let passes = Told::new(false, vec![defect()]);

        let error = reviewed(&forge, &passes, 2).unwrap_err();

        let ReviewError::Finish { source, .. } = &error else {
            panic!("{error:?}");
        };
        assert!(matches!(error.kept(), Some(Ok(()))));
        assert_eq!(source.report(), Some("failure: HIGH Change"));
        let calls = forge.calls.borrow();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(calls[1].starts_with("error: GitHub could not read the review record"));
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
        assert!(error.kept().is_none(), "nothing finished to post later");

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

    #[test]
    fn a_review_missing_a_verdict_does_not_finish() {
        let forge = Recorded::default();
        let passes = Told::new(false, Vec::new());
        let ledger = Ledger::kept(posted(Decisions::default()));
        let concluded = reviewed_on(&Numbered::default(), &forge, &passes, 2, ledger).unwrap();
        assert_eq!(concluded.status, Status::Error);
        assert_eq!(
            concluded.verdict,
            "Review did not finish: the reviewer gave no verdict on R1-1"
        );
    }

    #[test]
    fn a_later_review_settles_an_earlier_finding_by_its_verdict() {
        let forge = Recorded::default();
        let mut passes = Told::new(false, Vec::new());
        let id = FindingId::parse("R1-1").unwrap();
        passes.verdicts = vec![(id, false)];
        let ledger = Ledger::kept(posted(Decisions::default()));
        let concluded =
            reviewed_on(&Numbered::default(), &forge, &passes, 2, ledger.clone()).unwrap();
        assert_eq!(concluded.status, Status::Failure, "still open");
        passes.verdicts = vec![(id, true)];
        let concluded = reviewed_on(&Numbered::default(), &forge, &passes, 2, ledger).unwrap();
        assert_eq!(concluded.status, Status::Success);
    }

    #[test]
    fn a_review_that_finds_a_newer_record_leaves_that_record_s_status() {
        let forge = Recorded {
            newest: Some(posted(Decisions::default())),
            ..Recorded::default()
        };
        let passes = Told::new(false, Vec::new());
        let concluded = filed_in(&Numbered::default(), &forge, &passes, 2).unwrap();
        assert_eq!(concluded.status, Status::Failure);
        assert!(
            concluded
                .verdict
                .starts_with("Another review finished first.")
        );
        assert_eq!(*forge.calls.borrow(), ["pending", "failure"]);
    }

    #[test]
    fn a_rerun_that_finds_a_newer_record_leaves_that_record_s_status() {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let mut passing = Record::new(NonZeroU32::new(7).unwrap(), Cap::default(), &candidate);
        let mut findings = Findings::new(Vec::new(), Vec::new(), Vec::new());
        passing.merge(&candidate, &mut findings, &[]).unwrap();
        let ledger = Ledger::kept(Posted::new(
            passing,
            Decisions::default(),
            Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned()),
        ));
        // Another machine's review of the same head found a blocker and posted after this run
        // read its record.
        let newer = Posted::new(
            posted(Decisions::default()).record().clone(),
            Decisions::default(),
            Comment::new(2, "https://github.com/o/r/pull/7#issuecomment-2".to_owned()),
        );
        let forge = Recorded {
            newest: Some(newer),
            ..Recorded::default()
        };

        let concluded = restate(&forge, Settled::Again, &ledger, &candidate).unwrap();

        assert_eq!(concluded.status, Status::Failure);
        assert!(
            concluded
                .verdict
                .starts_with("Another review finished first.")
        );
        assert_eq!(*forge.calls.borrow(), ["failure"]);
    }

    #[test]
    fn a_recount_posts_the_decided_record_and_a_rerun_only_sets_the_status() {
        let forge = Recorded::default();
        let ledger = Ledger::kept(posted(Decisions::default()));
        let concluded = restate(
            &forge,
            Settled::Again,
            &ledger,
            &Candidate::new("main".to_owned(), oid('a'), oid('b')),
        )
        .unwrap();
        assert_eq!(concluded.status, Status::Failure);
        assert_eq!(
            concluded.comment,
            "https://github.com/o/r/pull/7#issuecomment-1"
        );
        assert_eq!(*forge.calls.borrow(), ["failure"]);

        let backlog = Numbered::default();
        let earlier = posted(Decisions::default());
        // Hand it over: a second failing review that fixed nothing and raised a blocker.
        let mut record = earlier.record().clone();
        let mut findings = Findings::new(
            vec![finding(Severity::Critical, Scope::Change, false)],
            Vec::new(),
            Vec::new(),
        )
        .with_verdicts([(FindingId::parse("R1-1").unwrap(), verdict(false))].into());
        record
            .merge(
                &Candidate::new("main".to_owned(), oid('a'), oid('c')),
                &mut findings,
                &[],
            )
            .unwrap();
        assert!(record.handover());
        let ticked = Posted::new(
            record,
            Decisions::new(
                false,
                vec![FindingId::parse("R1-1").unwrap()],
                vec![FindingId::parse("R2-1").unwrap()],
            ),
            earlier.comment().clone(),
        );
        let mut ledger = decide(&backlog, ticked);
        assert_eq!(
            ledger.next(&Candidate::new("main".to_owned(), oid('a'), oid('c')), None),
            Next::Recount
        );
        assert_eq!(*backlog.filed.borrow(), ["R2-1"]);
        let forge = Recorded::default();
        let concluded = conclude(
            &forge,
            &backlog,
            Settled::Recount,
            &mut ledger,
            &Candidate::new("main".to_owned(), oid('a'), oid('c')),
        )
        .unwrap();
        assert_eq!(concluded.status, Status::Success);
        assert_eq!(*forge.calls.borrow(), ["posted success"]);
    }
}
