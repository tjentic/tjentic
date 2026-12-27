use std::{error::Error, fmt, time::Duration};

use thiserror::Error;

use crate::domain::forge::Oid;

use super::{
    Base, Candidate, Change, Filed, Finding, Findings, Report, Reviewer, Standards,
    record::{Comment, Posted, Record, RoundError, Settlement, Tracked},
    unposted::{Unposted, Written},
};

/// Where a checkout holds a text rendering of each changed file Git shows as binary, relative
/// to its root. It is inside `.git`, so it is never part of the checkout's status.
pub const RENDERINGS: &str = ".git/tj-binary";

/// The largest binary file TJ renders as text, in bytes. A larger one goes unread, which ends
/// the review in `error`.
pub const RENDERING_LIMIT: u64 = 256 * 1024;

/// What an adapter met, kept as an error's source so its own explanation survives.
pub type Cause = Box<dyn Error + Send + Sync>;

/// Why a pass gave no result TJ can trust. Each one ends the review with `error`.
#[derive(Debug, Error)]
pub enum PassError {
    /// The client could not be started.
    #[error("could not start {program}")]
    Start {
        /// The program TJ ran, such as `claude`.
        program: String,
        /// Why.
        #[source]
        source: Cause,
    },
    /// The client failed, saying `said`, which only the terminal shows: it can hold the
    /// client's account or settings.
    #[error("{program} failed ({status})")]
    Failed {
        /// The program TJ ran.
        program: String,
        /// How it ended, such as `exit status: 1`.
        status: String,
        /// The last line it printed about the failure.
        #[source]
        said: Said,
        /// Whether it stopped because its model reached a usage or spend limit, so the same
        /// pass can still run on another model.
        limited: bool,
    },
    /// The pass ran past its deadline and was stopped, with everything it started.
    #[error("{program} did not finish within {} seconds", .limit.as_secs())]
    Timeout {
        /// The program TJ ran.
        program: String,
        /// The deadline.
        limit: Duration,
    },
    /// The user pressed Ctrl-C, and the pass was stopped.
    #[error("the review was interrupted")]
    Interrupted,
    /// The client could not be waited for, so it was stopped.
    #[error("lost track of {program}")]
    Lost {
        /// The program TJ ran.
        program: String,
        /// Why.
        #[source]
        source: Cause,
    },
    /// The client's output isn't what the pass asked for.
    #[error("the reviewer returned unreadable {what}")]
    Unreadable {
        /// What it returned, such as `findings`.
        what: &'static str,
        /// What is wrong with it.
        #[source]
        source: Cause,
    },
}

/// The checkout can't be trusted after a pass.
#[derive(Debug, Error)]
pub enum CheckoutError {
    /// It moved off the head, or has a file changed or added.
    #[error("the reviewer changed the checkout, so its result can't be trusted")]
    Changed,
    /// Git could not say.
    #[error("could not check the checkout")]
    Unreadable(#[source] Cause),
    /// The user pressed Ctrl-C during the check after the first pass, and it was stopped.
    #[error("the review was interrupted")]
    Interrupted,
}

/// What a failed client printed about its failure.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
#[error("{0}")]
pub struct Said(String);

impl Said {
    /// The client's own words.
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The words.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a review ended without a result TJ can trust.
#[derive(Debug, Error)]
pub enum Unfinished {
    /// A pass failed.
    #[error(transparent)]
    Pass(PassError),
    /// A pass left the checkout changed, or it couldn't be checked.
    #[error(transparent)]
    Checkout(CheckoutError),
    /// The reviewer's answer can't be merged into the record, as when it gave no verdict on
    /// an open finding.
    #[error(transparent)]
    Round(RoundError),
}

impl Unfinished {
    /// Whether the user stopped the review, rather than something failing.
    pub(crate) fn is_stop(&self) -> bool {
        matches!(
            self,
            Self::Pass(PassError::Interrupted) | Self::Checkout(CheckoutError::Interrupted)
        )
    }
}

/// A finding outside the change was not filed.
#[derive(Debug, Error)]
pub enum FileError {
    /// The user pressed Ctrl-C, so TJ filed no more. A request already on its way may have
    /// filed this finding's item, which the next review links.
    #[error("the review was stopped before it filed every finding outside the change")]
    Interrupted(Option<Filed>),
    /// The tracker refused it, or couldn't be reached. TJ files no more in this review.
    #[error("could not file a finding outside the change")]
    Refused(#[source] Cause),
    /// This finding can't be filed as its record holds it, such as one that names no part of
    /// the repository. TJ goes on to file the others.
    #[error(transparent)]
    Unfileable(Cause),
    /// There is no tracker TJ can file in, as the reason says. This review files nothing.
    #[error("{0}")]
    Unavailable(String),
}

/// Where TJ files the findings outside a pull request's change.
pub trait Backlog {
    /// What makes findings one item: equal for each finding of this pull request on the same
    /// file and rule, however the reviewer spelled the file.
    fn subject(&self, finding: &Finding) -> String;

    /// File `findings`, which `candidate`'s review found outside its change on one file and
    /// rule, as one item that describes each.
    fn file(&self, candidate: &Candidate, findings: &[&Finding]) -> Result<Filed, FileError>;

    /// Whether TJ can file here at all, so a comment offers boxes to follow findings up.
    fn files(&self) -> bool;

    /// File `tracked` as its own item, or link the one filed for it already: one the
    /// maintainer ticked to file in `comment`, one outside the change that TJ couldn't file
    /// before, or one that [can wait](Tracked::can_wait), in the `comment` just posted. `origin`,
    /// the comment holding its record's first round, tells its ID apart from the same ID in a
    /// record that was lost.
    fn follow_up(
        &self,
        tracked: &Tracked,
        comment: &Comment,
        origin: u64,
    ) -> Result<Filed, FileError>;
}

/// TJ's two passes with one prepared reviewer.
pub trait Passes {
    /// The agent, lane, model and effort of this attempt.
    fn reviewer(&self) -> &Reviewer;

    /// These passes on the next model that stands in for the lane's, now that theirs reached a
    /// usage or spend limit, if one is left.
    fn stand_in(&self) -> Result<Option<Self>, PassError>
    where
        Self: Sized;

    /// The change review of the range `candidate`'s round reads: the whole pull
    /// request, or the change since the last review, as the text it ends with.
    fn review(&self, candidate: &Candidate) -> Result<String, PassError>;

    /// The second pass: `candidate`, which touches `change`, checked against `standards` after
    /// the change review returned `native`, as findings in TJ's schema, each naming one of the
    /// conventions applied or none, with a verdict on each finding `record` holds open.
    fn judge(
        &self,
        candidate: &Candidate,
        change: &Change,
        native: &str,
        standards: &Standards,
        record: &Record,
    ) -> Result<Findings, PassError>;
}

/// The review's stage at which the checkout is checked: after its first pass or its last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// The built-in reviewer's: a stop may end the check, since the review ends anyway.
    First,
    /// The second pass: a stop then only stops the filing, so the findings still need the
    /// whole check.
    Last,
}

/// The checkout the passes run in.
pub trait Checkout {
    /// Fail unless the checkout is still at the head, with nothing changed or added, when
    /// checked at `stage`.
    fn require_unchanged(&self, stage: Stage) -> Result<(), CheckoutError>;

    /// The checkout's folder, each way a reviewer may spell it, which a finding's file may
    /// start with.
    fn folder(&self) -> Vec<String>;
}

/// GitHub could not do what the review asked, or didn't say whether it had.
#[derive(Debug, Error)]
pub struct ForgeError {
    action: &'static str,
    #[source]
    source: Cause,
    /// The report as it would have been posted, when GitHub didn't confirm posting it.
    unposted: Option<String>,
    /// Whether GitHub may have posted that report all the same, as after a timeout.
    maybe_posted: bool,
    /// Whether GitHub refused it in a way it would again.
    refused: bool,
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.maybe_posted {
            write!(f, "GitHub didn't confirm that it could {}", self.action)
        } else {
            write!(f, "GitHub could not {}", self.action)
        }
    }
}

impl ForgeError {
    /// GitHub could not do `action`, such as `set the review status`, because of `source`.
    pub(crate) fn new(action: &'static str, source: Cause) -> Self {
        Self {
            action,
            source,
            unposted: None,
            maybe_posted: false,
            refused: false,
        }
    }

    /// The error, for a request GitHub refused and would refuse again.
    #[must_use]
    pub(crate) fn refused(mut self) -> Self {
        self.refused = true;
        self
    }

    /// Whether GitHub refused it in a way it would again, so trying later is no use.
    pub(crate) fn is_refused(&self) -> bool {
        self.refused
    }

    /// The error, keeping `report`, the text GitHub never got, for the terminal.
    #[must_use]
    pub(crate) fn unposted(mut self, report: String) -> Self {
        self.unposted = Some(report);
        self
    }

    /// The error, keeping `report`, which GitHub may have posted without saying so, for the
    /// terminal.
    #[must_use]
    pub(crate) fn unconfirmed(mut self, report: String) -> Self {
        self.unposted = Some(report);
        self.maybe_posted = true;
        self
    }

    /// The report GitHub didn't confirm posting, for the terminal: as it would have been posted,
    /// every part of it, after any line naming the parts left on the pull request.
    pub fn report(&self) -> Option<&str> {
        self.unposted.as_deref()
    }

    /// Whether GitHub may have posted [`Self::report`] all the same.
    pub fn maybe_posted(&self) -> bool {
        self.maybe_posted
    }
}

/// The pull request on GitHub: its `review` status and TJ's comment.
pub trait Forge {
    /// The base branch and its tip, as read when the run began.
    fn base(&self) -> &Base;

    /// The head, and the base branch at its tip, as GitHub has them now.
    fn now(&self) -> Result<(Oid, Base), ForgeError>;

    /// Set `pending` on the head, saying who is reviewing.
    fn start(&self, candidate: &Candidate, reviewer: &Reviewer) -> Result<(), ForgeError>;

    /// The report as its comment and status, posting nothing: one comment, or as many as its
    /// findings need with the record in the last.
    fn write(&self, report: &Report<'_>) -> Result<Written, ForgeError>;

    /// Post the comment `written` holds, then set its status on `head`, linked to the first
    /// part, so a verdict is never set
    /// without its findings: if a call fails, `pending` stays until [`Forge::abandon`] replaces
    /// it. Returns the comment: the last part's ID, which holds the record, and the first
    /// part's address. An error for a comment that wasn't posted, or that GitHub may have
    /// posted without saying so, keeps the whole comment, every part, as
    /// [`ForgeError::report`], after a line naming any part TJ posted and left on the pull
    /// request; [`ForgeError::maybe_posted`] says which. An error with no report came after
    /// the comment was posted.
    fn finish(&self, head: &Oid, written: &Written) -> Result<Comment, ForgeError>;

    /// [`Forge::finish`] for a review an earlier run failed to post, after deleting any part of
    /// it that run left on the pull request, so none is there twice.
    fn finish_again(&self, head: &Oid, written: &Written) -> Result<Comment, ForgeError>;

    /// Bring `comment`, which [`Forge::finish`] just posted, up to `report`, once TJ filed
    /// findings from the record it holds, editing each part in place. It refuses when `report`
    /// needs another number of parts than were posted, and when GitHub refuses an edit it puts
    /// back the parts it edited before. The status stays as set, since another
    /// review may have set the head's since.
    fn amend(&self, comment: &Comment, report: &Report<'_>) -> Result<(), ForgeError>;

    /// The report's comment as the terminal shows it when it can't be posted: its findings,
    /// without the record or its boxes.
    fn draft(&self, report: &Report<'_>) -> String;

    /// Set `error` on the head without a comment, saying `reason`, after a failure that
    /// left the review unreported.
    fn abandon(&self, head: &Oid, reason: &str) -> Result<(), ForgeError>;

    /// The newest record posted by someone with write access, with the boxes ticked in its
    /// comment, which has them while any finding is open. A record that doesn't parse is
    /// skipped, but one a newer TJ wrote is an error, since this TJ can't tell what it holds.
    fn record(&self) -> Result<Option<Posted>, ForgeError>;

    /// Report a run that reviewed nothing: post a comment with the record when the run changed
    /// it, continued in more as [`Forge::finish`] does, then set the status on its head.
    /// Returns the first comment's address, which is the earlier one when it posts none.
    fn settle(&self, settlement: &Settlement<'_>) -> Result<String, ForgeError>;
}

/// A finished review couldn't be kept.
#[derive(Debug, Error)]
#[error("could not keep the finished review")]
pub struct KeepError(#[source] pub Cause);

/// Where a pull request's finished review is kept until GitHub has it.
pub trait Keep {
    /// Keep `unposted` in place of any kept before.
    fn keep(&self, unposted: &Unposted) -> Result<(), KeepError>;

    /// Drop the review kept, if one is.
    fn discard(&self);
}

/// The computer offered no way to hold off idle sleep, or refused.
#[derive(Debug, Error)]
#[error("the computer offered no way to hold off sleep")]
pub struct HoldError(#[source] pub Cause);

/// The computer's way to hold off idle sleep while a review runs.
pub trait Inhibitor: Send + 'static {
    /// What keeps sleep held off until it is dropped.
    type Hold;

    /// Hold off idle sleep, until the hold is dropped. It may take as long as the computer's
    /// power service does to answer.
    fn hold(&self) -> Result<Self::Hold, HoldError>;
}
