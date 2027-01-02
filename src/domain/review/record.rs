use std::{collections::BTreeMap, fmt, num::NonZeroU32, ops::RangeInclusive};

use strum::Display;
use thiserror::Error;

use super::{
    Blank, Candidate, Counted, Filed, Finding, Findings, Kind, Location, Severity, Status,
    ports::FileError,
};
use crate::domain::{forge::Oid, lane::Lane, part};

/// How many lines either side of a changed line still count as changed, for a finding's line.
const CONTEXT: u32 = 3;
/// How many failing reviews run whatever is pushed, until the cap is a repository's setting.
const CAP: NonZeroU32 = NonZeroU32::new(3).expect("3 is not 0");

/// A tracked finding's ID, `R<round>-<n>`: the round that raised it and its place among that
/// round's findings, each from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FindingId {
    round: NonZeroU32,
    number: NonZeroU32,
}

/// The text is no finding ID.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{text:?} is no finding ID: write it as R<round>-<n>, each a number from 1")]
pub struct FindingIdError {
    text: String,
}

impl FindingId {
    /// Accept `R<round>-<n>`, such as `R1-2`, each number from 1 and without a leading zero.
    pub fn parse(text: &str) -> Result<Self, FindingIdError> {
        let refused = || FindingIdError {
            text: text.to_owned(),
        };
        let number = |digits: &str| {
            Some(digits)
                .filter(|digits| {
                    !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
                .and_then(|digits| digits.parse::<NonZeroU32>().ok())
        };
        let (round, rest) = text
            .strip_prefix('R')
            .and_then(|rest| rest.split_once('-'))
            .ok_or_else(refused)?;
        Ok(Self {
            round: number(round).ok_or_else(refused)?,
            number: number(rest).ok_or_else(refused)?,
        })
    }

    /// The round that raised it.
    pub(crate) fn round(self) -> u32 {
        self.round.get()
    }
}

impl fmt::Display for FindingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "R{}-{}", self.round, self.number)
    }
}

/// How many failing reviews a pull request gets whatever is pushed, and how many more can each
/// be earned by a push before TJ hands it over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cap(NonZeroU32);

/// A cap that would hand a pull request over before any review.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a cap of {0} failing reviews hands over before any review: give at least 1")]
pub struct CapError(u32);

impl Cap {
    /// Have each round after `reviews` failing ones, at least 1, earned.
    pub fn new(reviews: u32) -> Result<Self, CapError> {
        NonZeroU32::new(reviews).map(Self).ok_or(CapError(reviews))
    }

    /// The number of failing reviews.
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

/// Three failing reviews, until the cap is a repository's setting.
impl Default for Cap {
    fn default() -> Self {
        Self(CAP)
    }
}

/// What the reviewer recommends for a finding, should it reach a handover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
pub enum Action {
    /// Fix it before merging.
    Fix,
    /// Waive it, since it is safe to merge with.
    Waive,
    /// Merge, and file it as a tracker item.
    File,
}

/// A recommendation and its reason, in the reviewer's words.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Recommendation {
    action: Action,
    reason: String,
}

impl Recommendation {
    /// `action`, because of `reason`.
    pub fn new(action: Action, reason: String) -> Self {
        Self { action, reason }
    }

    pub(crate) fn action(&self) -> Action {
        self.action
    }

    /// This recommendation for a finding TJ must not file unasked, such as one that could expose
    /// something: to fix it, rather than file it.
    #[must_use]
    pub(crate) fn for_exposing(self) -> Self {
        match self.action {
            Action::File => Self {
                action: Action::Fix,
                ..self
            },
            Action::Fix | Action::Waive => self,
        }
    }

    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }
}

/// A later review's verdict on an open finding, with its evidence, and for one still open, a
/// current recommendation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Verdict {
    fixed: bool,
    evidence: String,
    recommendation: Option<Recommendation>,
}

impl Verdict {
    /// Fixed or not, as `evidence` shows, recommending `recommendation` when not.
    pub(crate) fn new(
        fixed: bool,
        evidence: String,
        recommendation: Option<Recommendation>,
    ) -> Self {
        Self {
            fixed,
            evidence,
            recommendation,
        }
    }

    pub(crate) fn fixed(&self) -> bool {
        self.fixed
    }

    pub(crate) fn evidence(&self) -> &str {
        &self.evidence
    }
}

/// What a tracked finding says, as TJ shows it. TJ never reads it to decide anything.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wording {
    location: Location,
    label: String,
    /// The convention it breaks, which with its file makes it one item when filed.
    convention: Option<String>,
    summary: String,
    consequence: String,
}

impl Wording {
    /// A finding at `location`, which the reviewer labels `label`, saying `summary` and
    /// `consequence`. It must say what is wrong.
    pub fn new(
        location: Location,
        label: String,
        summary: String,
        consequence: String,
    ) -> Result<Self, Blank> {
        if summary.trim().is_empty() {
            return Err(Blank("summary"));
        }
        Ok(Self {
            location,
            label,
            convention: None,
            summary,
            consequence,
        })
    }

    /// This wording, naming the `convention` the finding breaks, if any.
    #[must_use]
    pub fn breaking(self, convention: Option<String>) -> Self {
        Self { convention, ..self }
    }

    pub(crate) fn location(&self) -> &Location {
        &self.location
    }

    /// The convention it breaks, `<plugin>:<name>`, if any.
    pub(crate) fn convention(&self) -> Option<&str> {
        self.convention.as_deref()
    }

    /// The reviewer's label, such as `HIGH · defect`, shown and never read.
    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    pub(crate) fn summary(&self) -> &str {
        &self.summary
    }

    pub(crate) fn consequence(&self) -> &str {
        &self.consequence
    }
}

/// What a tracked finding is, which the work item TJ files for it records: its kind, its
/// severity and the part of the repository it affects, if the reviewer named one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rating {
    kind: Kind,
    severity: Severity,
    part: Option<part::Name>,
}

impl Rating {
    /// A finding of `kind` and `severity`, affecting `part`.
    pub fn new(kind: Kind, severity: Severity, part: Option<part::Name>) -> Self {
        Self {
            kind,
            severity,
            part,
        }
    }

    /// What it is.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// How serious it is.
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// The part of the repository it affects, if the reviewer named one.
    pub fn part(&self) -> Option<&part::Name> {
        self.part.as_ref()
    }
}

/// What a tracked finding does to the merge, the only things TJ reads of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Effect {
    blocks: bool,
    exposes: bool,
    in_change: bool,
}

impl Effect {
    /// Whether it `blocks` while open, could expose a secret, credential or private file, and
    /// is in the pull request's own change.
    pub fn new(blocks: bool, exposes: bool, in_change: bool) -> Self {
        Self {
            blocks,
            exposes,
            in_change,
        }
    }

    pub(crate) fn blocks(self) -> bool {
        self.blocks
    }

    pub(crate) fn exposes(self) -> bool {
        self.exposes
    }

    pub(crate) fn in_change(self) -> bool {
        self.in_change
    }
}

/// Where a tracked finding stands. Only a later review's verdict fixes one, only new evidence
/// reopens a fixed one, and only the maintainer waives one. The maintainer has one filed, or TJ
/// files one that [can wait](Tracked::can_wait).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Standing {
    /// Not settled.
    Open,
    /// A later review found it fixed, in `round`.
    Fixed {
        /// The round whose verdict settled it.
        round: u32,
    },
    /// Waived at the handover after `round`.
    Waived {
        /// The round whose handover settled it.
        round: u32,
    },
    /// Filed as `item` after `round`, when ticked or because it can wait.
    Filed {
        /// The round after which it was filed.
        round: u32,
        /// Where it was filed.
        item: Filed,
    },
}

impl Standing {
    /// The round that settled it, unless it is open.
    pub(crate) fn settled(&self) -> Option<u32> {
        match self {
            Self::Open => None,
            Self::Fixed { round } | Self::Waived { round } | Self::Filed { round, .. } => {
                Some(*round)
            }
        }
    }
}

impl fmt::Display for Standing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Open => "open",
            Self::Fixed { .. } => "fixed",
            Self::Waived { .. } => "waived",
            Self::Filed { .. } => "filed",
        })
    }
}

/// A finding moved where its standing doesn't allow.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{id} is {from}, so it can't be {to}")]
pub struct TransitionError {
    id: FindingId,
    from: String,
    to: &'static str,
}

/// A finding the record tracks by its ID across reviews. A [`Finding`] is one review's output.
/// It is an entity: two are the same finding when their [`Tracked::id`]s are equal, whatever
/// each says.
#[derive(Debug, Clone)]
pub struct Tracked {
    id: FindingId,
    wording: Wording,
    effect: Effect,
    standing: Standing,
    recommendation: Option<Recommendation>,
    /// What it is, which a record written before work items had fields doesn't hold.
    rating: Option<Rating>,
}

impl Tracked {
    /// A tracked finding as a record read from GitHub holds it. [`Record::restore`] checks it
    /// against the rest of the record.
    pub fn restore(
        id: FindingId,
        wording: Wording,
        effect: Effect,
        standing: Standing,
        recommendation: Option<Recommendation>,
    ) -> Self {
        Self {
            id,
            wording,
            effect,
            standing,
            recommendation,
            rating: None,
        }
    }

    /// This tracked finding, rated as `rating` says.
    #[must_use]
    pub fn rated(self, rating: Option<Rating>) -> Self {
        Self { rating, ..self }
    }

    /// `finding`, which review `id`'s round raised, at its path in the repository, given each
    /// spelling of the `checkout` folder the reviewer read.
    fn raised(id: FindingId, finding: &Finding, checkout: &[String]) -> Self {
        let convention = finding
            .convention()
            .map_or_else(String::new, |convention| format!(" · {convention}"));
        Self {
            id,
            wording: Wording {
                location: finding.location().relative(checkout),
                label: format!("{} · {}{convention}", finding.severity(), finding.kind()),
                convention: finding.convention().map(str::to_owned),
                summary: finding.summary().to_owned(),
                consequence: finding.consequence().to_owned(),
            },
            effect: Effect::new(finding.blocks(), finding.exposes, finding.in_change()),
            standing: Standing::Open,
            recommendation: finding.recommendation.clone().map(|recommendation| {
                if finding.exposes {
                    recommendation.for_exposing()
                } else {
                    recommendation
                }
            }),
            rating: Some(Rating::new(
                finding.kind(),
                finding.severity(),
                finding.part().cloned(),
            )),
        }
    }

    pub(crate) fn id(&self) -> FindingId {
        self.id
    }

    pub(crate) fn wording(&self) -> &Wording {
        &self.wording
    }

    pub(crate) fn effect(&self) -> Effect {
        self.effect
    }

    pub(crate) fn standing(&self) -> &Standing {
        &self.standing
    }

    pub(crate) fn recommendation(&self) -> Option<&Recommendation> {
        self.recommendation.as_ref()
    }

    /// What it is, if the record holds it.
    pub(crate) fn rating(&self) -> Option<&Rating> {
        self.rating.as_ref()
    }

    /// Whether its record holds what its work item needs: its kind, severity and part. One
    /// recorded before the repository listed parts, or before records held them, never does,
    /// as no later review rates it again.
    pub(crate) fn is_fileable(&self) -> bool {
        self.rating
            .as_ref()
            .is_some_and(|rating| rating.part().is_some())
    }

    /// Whether TJ files it as if it had been ticked: the reviewer recommends filing it, it is
    /// open in the change, its record holds what its work item needs, and it neither blocks nor
    /// could expose something. One that blocks waits for the maintainer, whatever is
    /// recommended.
    pub(crate) fn can_wait(&self) -> bool {
        self.is_open()
            && self.effect.in_change
            && !self.effect.blocks
            && !self.effect.exposes
            && self.is_fileable()
            && self
                .recommendation
                .as_ref()
                .is_some_and(|recommendation| recommendation.action == Action::File)
    }

    /// The item it was filed as.
    pub(crate) fn filed(&self) -> Option<&Filed> {
        match &self.standing {
            Standing::Filed { item, .. } => Some(item),
            Standing::Open | Standing::Fixed { .. } | Standing::Waived { .. } => None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.standing == Standing::Open
    }

    /// Whether it blocks the merge now: it blocks, and it is open.
    pub(crate) fn blocks(&self) -> bool {
        self.is_open() && self.effect.blocks
    }

    /// Move it from `from` to `to`, or refuse.
    fn moved(
        &mut self,
        from: fn(&Standing) -> bool,
        to: Standing,
        name: &'static str,
    ) -> Result<(), TransitionError> {
        if !from(&self.standing) {
            return Err(TransitionError {
                id: self.id,
                from: self.standing.to_string(),
                to: name,
            });
        }
        self.standing = to;
        Ok(())
    }

    fn fix(&mut self, round: u32) -> Result<(), TransitionError> {
        self.moved(
            |standing| *standing == Standing::Open,
            Standing::Fixed { round },
            "fixed",
        )
    }

    /// Reopen it as `finding` says it came back: its effect, wording and recommendation are
    /// the new finding's.
    fn reopen(&mut self, finding: &Finding, checkout: &[String]) -> Result<(), TransitionError> {
        self.moved(
            |standing| matches!(standing, Standing::Fixed { .. }),
            Standing::Open,
            "reopened",
        )?;
        *self = Self::raised(self.id, finding, checkout);
        Ok(())
    }

    fn waive(&mut self, round: u32) -> Result<(), TransitionError> {
        self.moved(
            |standing| *standing == Standing::Open,
            Standing::Waived { round },
            "waived",
        )
    }

    fn file(&mut self, round: u32, item: Filed) -> Result<(), TransitionError> {
        self.moved(
            |standing| *standing == Standing::Open,
            Standing::Filed { round, item },
            "filed",
        )
    }
}

/// The lines a change touches, by file, as a later review reads them to tell which of its
/// findings are in that change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Hunks(BTreeMap<String, Vec<RangeInclusive<u32>>>);

impl Hunks {
    /// `file` is changed, though no line of it may be: a binary file or a change of mode has
    /// no hunk, and then every line counts.
    pub fn touch(&mut self, file: &str) {
        self.0.entry(file.to_owned()).or_default();
    }

    /// `file` holds `count` changed lines from `start`, as a hunk's `+start,count` names them.
    /// A hunk of no lines removes lines after `start`.
    pub fn add(&mut self, file: &str, start: u32, count: u32) {
        let end = start.saturating_add(count.saturating_sub(1));
        self.0.entry(file.to_owned()).or_default().push(start..=end);
    }

    /// Add the hunks of `diff`, a unified diff of `file` alone, from each `@@ -a,b +c,d @@`
    /// header: only those lines are read, so no line of the file's text passes for one. A file
    /// with no hunk is touched.
    pub fn read(&mut self, file: &str, diff: &str) {
        self.touch(file);
        for header in diff.lines().filter_map(|line| line.strip_prefix("@@ -")) {
            let Some(added) = header
                .split_once(" +")
                .and_then(|(_, rest)| rest.split_once(" @@"))
                .map(|(added, _)| added)
            else {
                continue;
            };
            let (start, count) = added.split_once(',').unwrap_or((added, "1"));
            if let (Ok(start), Ok(count)) = (start.parse(), count.parse()) {
                self.add(file, start, count);
            }
        }
    }

    /// Whether the change covers `location`: its file, and a line within [`CONTEXT`] lines of a
    /// changed one, or any line of a file with no hunk. A finding with no line covers its file.
    /// The reviewer may spell the file in any way [`Location::relative`] reads, given each
    /// spelling of the `checkout` folder it read.
    pub fn covers(&self, location: &Location, checkout: &[String]) -> bool {
        let location = location.relative(checkout);
        let Some(ranges) = self.0.get(location.file()) else {
            return false;
        };
        let Some(line) = location.line else {
            return true;
        };
        ranges.is_empty()
            || ranges.iter().any(|range| {
                range.start().saturating_sub(CONTEXT) <= line
                    && line <= range.end().saturating_add(CONTEXT)
            })
    }

    /// Whether the change adds, edits, renames or deletes `file`, a path from the repository's
    /// root.
    fn touches(&self, file: &str) -> bool {
        self.0.contains_key(file)
    }

    /// Whether the change touches nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What a later review reads: the change since the head an earlier round reviewed, with that
/// head moved onto today's base, so a merge of the base branch drops out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Since {
    previous: Oid,
    round: u32,
    tree: Oid,
    hunks: Hunks,
}

impl Since {
    /// The change from `tree`, the head `previous` that `round` reviewed as moved onto today's
    /// base, to the head under review, touching `hunks`.
    pub fn new(previous: Oid, round: u32, tree: Oid, hunks: Hunks) -> Self {
        Self {
            previous,
            round,
            tree,
            hunks,
        }
    }

    /// The head the earlier round reviewed.
    pub(crate) fn previous(&self) -> &Oid {
        &self.previous
    }

    /// The round that reviewed it.
    pub(crate) fn round(&self) -> u32 {
        self.round
    }

    /// That head, moved onto today's base, as a tree.
    pub(crate) fn tree(&self) -> &Oid {
        &self.tree
    }

    /// Whether the author changed nothing since: only the base branch was merged in.
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    fn hunks(&self) -> &Hunks {
        &self.hunks
    }
}

/// The boxes ticked in a record's comment: to waive or file an open finding, and while the
/// pull request waits to allow another round.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Decisions {
    another_round: bool,
    waive: Vec<FindingId>,
    file: Vec<FindingId>,
}

impl Decisions {
    /// Allow `another_round`, `waive` findings and `file` others as tracker items.
    pub fn new(another_round: bool, waive: Vec<FindingId>, file: Vec<FindingId>) -> Self {
        Self {
            another_round,
            waive,
            file,
        }
    }

    /// Whether another round is allowed.
    pub fn another_round(&self) -> bool {
        self.another_round
    }

    /// The findings to waive.
    pub fn waive(&self) -> &[FindingId] {
        &self.waive
    }

    /// The findings to file.
    pub fn file(&self) -> &[FindingId] {
        &self.file
    }

    /// Whether nothing is ticked.
    pub fn is_empty(&self) -> bool {
        !self.another_round && self.waive.is_empty() && self.file.is_empty()
    }

    /// The boxes ticked here that weren't in `earlier`, a read of the same comment.
    fn since(&self, earlier: &Self) -> Self {
        let new = |ids: &[FindingId], before: &[FindingId]| {
            ids.iter()
                .filter(|id| !before.contains(id))
                .copied()
                .collect()
        };
        Self {
            another_round: self.another_round && !earlier.another_round,
            waive: new(&self.waive, &earlier.waive),
            file: new(&self.file, &earlier.file),
        }
    }
}

/// What applying the decisions did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Decided {
    another_round: bool,
    waived: Vec<FindingId>,
    filed: Vec<(FindingId, Filed)>,
    /// The findings ticked to file that weren't, and why, in TJ's own words.
    unfiled: Option<(Vec<FindingId>, String)>,
    /// The findings ticked to file that can't be filed as their records hold them, each with
    /// why; the others are still filed.
    unfileable: Vec<(FindingId, String)>,
}

impl Decided {
    /// Add what `later` decided, the boxes ticked after these were applied.
    fn add(&mut self, later: Self) {
        self.another_round |= later.another_round;
        self.waived.extend(later.waived);
        self.filed.extend(later.filed);
        if later.unfiled.is_some() {
            self.unfiled = later.unfiled;
        }
        self.unfileable.extend(later.unfileable);
    }

    /// Whether nothing was decided.
    pub fn is_empty(&self) -> bool {
        !self.another_round
            && self.waived.is_empty()
            && self.filed.is_empty()
            && self.unfiled.is_none()
            && self.unfileable.is_empty()
    }

    pub(crate) fn another_round(&self) -> bool {
        self.another_round
    }

    pub(crate) fn waived(&self) -> &[FindingId] {
        &self.waived
    }

    pub(crate) fn filed(&self) -> &[(FindingId, Filed)] {
        &self.filed
    }

    /// The findings ticked to file that can't be filed as their records hold them, which stay
    /// open, each with why.
    pub(crate) fn unfileable(&self) -> &[(FindingId, String)] {
        &self.unfileable
    }

    /// The findings ticked to file that TJ didn't file, which stay open, and why.
    pub(crate) fn unfiled(&self) -> Option<(&[FindingId], &str)> {
        self.unfiled
            .as_ref()
            .map(|(ids, why)| (ids.as_slice(), why.as_str()))
    }
}

/// What a pull request that waits is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Awaited {
    /// A push that changes the file of every open blocker, which earns the next round.
    Fixes,
    /// The maintainer's decision: as many failing reviews as the cap followed the limit.
    Decision,
}

/// What a run of `tj review` does next, once any decisions ticked are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Next {
    /// Waiting for fixes or a decision, with a blocking finding still open and no round allowed
    /// or earned: no review runs.
    Wait,
    /// Nothing new since the record: no review runs.
    Again,
    /// Nothing new since the record, but the lane stated is more capable than the one that
    /// reviewed it: review the whole pull request again.
    Reread,
    /// Waiting, or nothing new, but decisions changed the record: post it, with no review.
    Recount,
    /// Review what changed, or carry the record if nothing did.
    Proceed,
}

/// What one review did to the record, for its comment, and how the record stood when it began,
/// so boxes ticked while it ran count before it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Progress {
    earlier: Vec<FindingId>,
    stalled: bool,
    /// The blocking findings open when it began.
    started: Vec<FindingId>,
    /// Whether it raised a new blocking finding after a push, or as the first review. One of what
    /// the review before it read says nothing about the author's fixes.
    regressed: bool,
    /// The failing reviews before it.
    failing_before: u32,
    /// Whether a push earned it, after the limit or a review without progress.
    earned: bool,
}

impl Progress {
    /// The findings open when the review began, each of which it gave a verdict on.
    pub(crate) fn earlier(&self) -> &[FindingId] {
        &self.earlier
    }

    /// Whether it fixed none of the blocking findings it began with, and raised a new one.
    pub(crate) fn stalled(&self) -> bool {
        self.stalled
    }

    /// Whether TJ allowed it itself, for a push made while the pull request waited for fixes.
    pub(crate) fn earned(&self) -> bool {
        self.earned
    }
}

/// A review's answer can't be merged into the record, so the review didn't finish.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RoundError {
    /// The reviewer gave no verdict on these open findings.
    #[error(
        "the reviewer gave no verdict on {}",
        .0.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
    )]
    Missing(Vec<FindingId>),
    /// The reviewer gave a verdict on a finding that isn't open.
    #[error("the reviewer gave a verdict on {0}, which isn't open")]
    Unknown(FindingId),
    /// A verdict moved a finding its standing doesn't allow.
    #[error(transparent)]
    Transition(TransitionError),
}

/// A record read from GitHub breaks one of its rules, so it isn't one TJ wrote.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RestoreError {
    /// It reviewed nothing.
    #[error("the record names round 0")]
    NoRound,
    /// It counts more failing reviews than reviews.
    #[error("the record counts {failing} failing reviews in {round} rounds")]
    Failing {
        /// Failing reviews.
        failing: u32,
        /// Reviews.
        round: u32,
    },
    /// It hands over sooner than its cap.
    #[error("the record hands over at {limit} failing reviews, under its cap of {cap}")]
    Limit {
        /// The failing reviews at which it hands over.
        limit: u32,
        /// Its cap.
        cap: u32,
    },
    /// It tracks one ID twice.
    #[error("the record tracks {0} twice")]
    Twice(FindingId),
    /// A finding was raised or settled after the record's round, or settled before it was
    /// raised.
    #[error("the record's round {round} can't hold {id}, {standing}")]
    Round {
        /// The finding.
        id: FindingId,
        /// Its standing.
        standing: String,
        /// The record's round.
        round: u32,
    },
}

/// A record as [`Record::restore`] takes it from GitHub.
#[derive(Debug, Clone)]
pub struct Saved {
    /// The pull request's number.
    pub pull: NonZeroU32,
    /// The reviews that finished.
    pub round: u32,
    /// The head the last review covered.
    pub head: Oid,
    /// The name of the base branch it was reviewed against.
    pub base: String,
    /// Its merge base with the base branch.
    pub merge_base: Oid,
    /// The least capable lane any of the change was reviewed on, unless the record was written
    /// before records held it.
    pub lane: Option<Lane>,
    /// The ID of the comment that holds this record's first round, once read.
    pub origin: Option<u64>,
    /// The reviews that ended with a blocking finding open.
    pub failing: u32,
    /// The failing reviews that run whatever is pushed, and that can then be earned.
    pub cap: Cap,
    /// The failing reviews from which a round has to be earned: the cap, or what a later
    /// decision raised it to.
    pub limit: u32,
    /// Whether the pull request waits, for fixes or a decision.
    pub handover: bool,
    /// Its findings.
    pub tracked: Vec<Tracked>,
}

/// A pull request's review record: every finding tracked by ID, the reviews so far, the cap
/// and whether it waits for fixes or a decision. TJ keeps it at the end of its comment on the pull
/// request, so every machine sees it.
#[derive(Debug, Clone)]
pub struct Record {
    pull: NonZeroU32,
    round: u32,
    head: Oid,
    base: String,
    merge_base: Oid,
    lane: Option<Lane>,
    origin: Option<u64>,
    failing: u32,
    cap: Cap,
    limit: u32,
    handover: bool,
    tracked: Vec<Tracked>,
}

impl Record {
    /// Pull request `pull`'s record before its first review, of `candidate`, with `cap`.
    pub fn new(pull: NonZeroU32, cap: Cap, candidate: &Candidate) -> Self {
        Self {
            pull,
            round: 0,
            head: candidate.head().clone(),
            base: candidate.base().to_owned(),
            merge_base: candidate.merge_base().clone(),
            lane: None,
            origin: None,
            failing: 0,
            cap,
            limit: cap.get(),
            handover: false,
            tracked: Vec::new(),
        }
    }

    /// A record as read from GitHub, refused unless it has reviewed something, counts no more
    /// failing reviews than reviews, hands over no sooner than the cap, and tracks each ID
    /// once, raised and settled within its rounds.
    pub fn restore(saved: Saved) -> Result<Self, RestoreError> {
        if saved.round == 0 {
            return Err(RestoreError::NoRound);
        }
        if saved.limit < saved.cap.get() {
            return Err(RestoreError::Limit {
                limit: saved.limit,
                cap: saved.cap.get(),
            });
        }
        if saved.failing > saved.round {
            return Err(RestoreError::Failing {
                failing: saved.failing,
                round: saved.round,
            });
        }
        for (at, tracked) in saved.tracked.iter().enumerate() {
            if saved.tracked[..at]
                .iter()
                .any(|other| other.id == tracked.id)
            {
                return Err(RestoreError::Twice(tracked.id));
            }
            let raised = tracked.id.round();
            let settled = tracked.standing.settled().unwrap_or(raised);
            if raised > saved.round || settled > saved.round || settled < raised {
                return Err(RestoreError::Round {
                    id: tracked.id,
                    standing: tracked.standing.to_string(),
                    round: saved.round,
                });
            }
        }
        Ok(Self {
            pull: saved.pull,
            round: saved.round,
            head: saved.head,
            base: saved.base,
            merge_base: saved.merge_base,
            lane: saved.lane,
            origin: saved.origin,
            failing: saved.failing,
            cap: saved.cap,
            limit: saved.limit,
            handover: saved.handover,
            tracked: saved.tracked,
        })
    }

    /// The pull request's number.
    pub fn pull(&self) -> NonZeroU32 {
        self.pull
    }

    /// The ID of the comment that holds this record's first round, once read: what makes its
    /// finding IDs unique, as they restart when a record is lost.
    pub fn origin(&self) -> Option<u64> {
        self.origin
    }

    /// The reviews that finished.
    pub fn round(&self) -> u32 {
        self.round
    }

    /// The head the last review covered.
    pub fn head(&self) -> &Oid {
        &self.head
    }

    /// The name of the base branch the last review was against.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The last review's merge base.
    pub fn merge_base(&self) -> &Oid {
        &self.merge_base
    }

    /// The least capable lane any of the change was reviewed on: a later round reads only what
    /// changed, so it can't raise the lane of the rest. `None` when a round ran before records
    /// held their lane.
    pub fn lane(&self) -> Option<Lane> {
        self.lane
    }

    /// Whether `lane` is more capable than one that reviewed any of the change, as it is taken
    /// to be when the record doesn't hold which did.
    pub fn is_outranked_by(&self, lane: Lane) -> bool {
        self.lane.is_none_or(|reviewed| lane < reviewed)
    }

    /// The lanes that reviewed the change, in words, when the record holds the least capable.
    pub fn reviewed_on(&self) -> Option<String> {
        self.lane.map(|lane| match lane {
            Lane::L1 => format!("lane {lane}"),
            _ => format!("lane {lane} or a more capable one"),
        })
    }

    /// The reviews that ended with a blocking finding open.
    pub(crate) fn failing(&self) -> u32 {
        self.failing
    }

    pub(crate) fn cap(&self) -> Cap {
        self.cap
    }

    /// The failing reviews from which a round has to be earned: the cap, one more than the
    /// failing reviews when another round was last allowed, or the failing reviews when ticks
    /// last cleared every blocker.
    pub(crate) fn limit(&self) -> u32 {
        self.limit
    }

    /// Whether the pull request waits, for fixes or a decision.
    pub fn handover(&self) -> bool {
        self.handover
    }

    /// What the pull request waits for, when it waits: fixes until as many failing reviews as
    /// the cap have followed the limit, and then a decision.
    pub(crate) fn awaited(&self) -> Option<Awaited> {
        self.handover.then(|| {
            if self.failing < self.limit.saturating_add(self.cap.get()) {
                Awaited::Fixes
            } else {
                Awaited::Decision
            }
        })
    }

    /// Its findings, in the order they were raised.
    pub(crate) fn tracked(&self) -> &[Tracked] {
        &self.tracked
    }

    /// The finding `id`.
    pub(crate) fn find(&self, id: FindingId) -> Option<&Tracked> {
        self.tracked.iter().find(|tracked| tracked.id == id)
    }

    /// The findings that block the merge now.
    pub(crate) fn blockers(&self) -> impl Iterator<Item = &Tracked> {
        self.tracked.iter().filter(|tracked| tracked.blocks())
    }

    /// The open blockers whose file `since` leaves alone.
    pub(crate) fn untouched<'a>(&'a self, since: &'a Since) -> impl Iterator<Item = &'a Tracked> {
        self.blockers()
            .filter(|tracked| !since.hunks().touches(tracked.wording.location().file()))
    }

    /// The findings still open, blocking or not.
    pub(crate) fn open(&self) -> impl Iterator<Item = &Tracked> {
        self.tracked.iter().filter(|tracked| tracked.is_open())
    }

    /// `failure` while a finding blocks, and `success` otherwise.
    pub fn status(&self) -> Status {
        if self.blockers().next().is_some() {
            Status::Failure
        } else {
            Status::Success
        }
    }

    /// Whether a round reviewed `candidate` as it is: the same head, base branch and merge base.
    fn covers(&self, candidate: &Candidate) -> bool {
        self.round > 0
            && *candidate.head() == self.head
            && candidate.base() == self.base
            && *candidate.merge_base() == self.merge_base
    }

    /// What a run of `candidate` on `lane` does once the ticked decisions are applied, given
    /// `since`, what its author changed since the record's head, when TJ could find it. A pull
    /// request that waits for fixes is reviewed once a push changes the file of every open blocker, or
    /// once one can't be compared, and one that waits for a decision isn't. Otherwise the
    /// change the record covers, at the same head, base branch and merge base, is not reviewed
    /// again, and any other is. The one it covers, there or with only the base branch merged in
    /// since, is reviewed again once `lane` [outranks](Self::is_outranked_by) the record's.
    /// `changed` says whether the ticked decisions changed anything, so it must be posted: that
    /// run starts no review of what the record covers, whatever its lane.
    pub fn next(
        &self,
        candidate: &Candidate,
        since: Option<&Since>,
        lane: Lane,
        changed: bool,
    ) -> Next {
        let same = self.covers(candidate);
        let next = match self.awaited() {
            Some(Awaited::Fixes)
                if *candidate.head() != self.head
                    && since.is_none_or(|since| self.untouched(since).next().is_none()) =>
            {
                Next::Proceed
            }
            Some(Awaited::Fixes | Awaited::Decision) => Next::Wait,
            None if !changed
                && (same || since.is_some_and(Since::is_empty))
                && self.is_outranked_by(lane) =>
            {
                Next::Reread
            }
            None if same => Next::Again,
            None => Next::Proceed,
        };
        match next {
            Next::Wait | Next::Again if changed => Next::Recount,
            next => next,
        }
    }

    /// Apply the `decisions` ticked in the record's comment: file each finding ticked to follow
    /// up with `follow_up`, waive each ticked to waive, and, while the pull request waits, allow
    /// another round when ticked. Following up wins over waiving one finding. Only an open finding is
    /// settled, and one that could expose something is never filed. Filing stops at the first
    /// the tracker refuses, leaving the rest open, and passes over one that can't be filed as
    /// its record holds it; an item filed before a stop is kept. A waiting pull request still
    /// waits while a blocking finding is open, unless another round is allowed: one review,
    /// whatever was pushed, and if it fails as many more can be earned as the cap says. Settling
    /// the last blocker ends the wait too, and starts that count again.
    pub(crate) fn apply(
        &mut self,
        decisions: &Decisions,
        mut follow_up: impl FnMut(&Tracked) -> Result<Filed, FileError>,
    ) -> Decided {
        let mut decided = Decided::default();
        let round = self.round;
        for tracked in &mut self.tracked {
            if !tracked.is_open() {
                continue;
            }
            if decisions.file.contains(&tracked.id) && !tracked.effect.exposes {
                if let Some((unfiled, _)) = &mut decided.unfiled {
                    unfiled.push(tracked.id);
                    continue;
                }
                match follow_up(tracked) {
                    Ok(item) => {
                        if tracked.file(round, item.clone()).is_ok() {
                            decided.filed.push((tracked.id, item));
                        }
                    }
                    // The item was filed before the stop came: it's kept, and no more is filed.
                    Err(FileError::Interrupted(Some(item))) => {
                        if tracked.file(round, item.clone()).is_ok() {
                            decided.filed.push((tracked.id, item));
                        }
                        decided.unfiled =
                            Some((Vec::new(), FileError::Interrupted(None).to_string()));
                    }
                    Err(error @ FileError::Unfileable(_)) => {
                        decided.unfileable.push((tracked.id, error.to_string()));
                    }
                    Err(error) => decided.unfiled = Some((vec![tracked.id], error.to_string())),
                }
                continue;
            }
            if decisions.waive.contains(&tracked.id) && tracked.waive(round).is_ok() {
                decided.waived.push(tracked.id);
            }
        }
        if self.handover && decisions.another_round {
            self.allow_another_round(self.failing);
            decided.another_round = true;
        }
        if self.handover && self.blockers().next().is_none() {
            self.limit = self.limit.max(self.failing);
            self.handover = false;
        }
        decided
    }

    /// Allow one round after `failing` failing reviews, whatever is pushed.
    fn allow_another_round(&mut self, failing: u32) {
        self.limit = failing.saturating_add(1);
        self.handover = false;
    }

    /// Merge one finished review of `candidate` on `lane`, which returned `findings`, into the
    /// record as its next round. Each open finding needs exactly one verdict. A finding that
    /// reopens a fixed one reopens it under its ID, as the new finding says it; one that names a waived
    /// or filed finding stays settled, as the maintainer left it, and one that names a finding
    /// already open is tracked as its own. Paths are read from the repository's root, given
    /// each spelling of the `checkout` folder the reviewer read. A new finding is tracked when
    /// it blocks, or is in the change and in what this round reviewed: the whole pull request,
    /// or the change since the last reviewed head. Each finding tracked gets its ID. The pull
    /// request then waits when this review fails at the limit, or fixed none of the blocking
    /// findings it began with, though something was pushed, and raised a new one. A review of a pull request that was waiting
    /// is one a push earned.
    ///
    /// # Errors
    ///
    /// [`RoundError`] when a verdict is missing or names a finding that isn't open, which
    /// leaves the record as it was.
    pub(crate) fn merge(
        &mut self,
        candidate: &Candidate,
        lane: Lane,
        findings: &mut Findings,
        checkout: &[String],
    ) -> Result<Progress, RoundError> {
        let earlier: Vec<FindingId> = self.open().map(Tracked::id).collect();
        let missing: Vec<FindingId> = earlier
            .iter()
            .filter(|id| !findings.verdicts.contains_key(id))
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(RoundError::Missing(missing));
        }
        if let Some(id) = findings.verdicts.keys().find(|id| !earlier.contains(id)) {
            return Err(RoundError::Unknown(*id));
        }
        let started: Vec<FindingId> = self.blockers().map(|tracked| tracked.id).collect();
        let round = self.round + 1;
        let unchanged = self.covers(candidate);
        for (id, verdict) in &findings.verdicts {
            let Some(tracked) = self.tracked.iter_mut().find(|tracked| tracked.id == *id) else {
                continue;
            };
            if verdict.fixed {
                tracked.fix(round).map_err(RoundError::Transition)?;
            // A verdict that recommends nothing leaves the finding's earlier recommendation.
            } else if let Some(recommendation) = &verdict.recommendation {
                let recommendation = recommendation.clone();
                tracked.recommendation = Some(if tracked.effect.exposes {
                    recommendation.for_exposing()
                } else {
                    recommendation
                });
            }
        }
        let pushed = candidate.since().map(Since::hunks);
        let mut raised = 0;
        let mut raised_blocking = false;
        for finding in &mut findings.kept {
            // A finding that names one already open, such as one reopened by an earlier finding
            // of this answer, or one settled by a decision, which stays as the maintainer left
            // it, is tracked as its own with its own effect, so neither is lost.
            let mut named_unfixed = false;
            if let Some(named) = finding.reopens
                && let Some(tracked) = self.tracked.iter_mut().find(|tracked| tracked.id == named)
            {
                if matches!(tracked.standing, Standing::Fixed { .. }) {
                    tracked
                        .reopen(finding, checkout)
                        .map_err(RoundError::Transition)?;
                    finding.tracked = Some(named);
                    // A fixed blocker brought back is a new one, as far as progress goes.
                    raised_blocking |= finding.blocks();
                    continue;
                }
                named_unfixed = true;
            }
            let counts = named_unfixed
                || finding.blocks()
                || (finding.in_change()
                    && pushed.is_none_or(|hunks| hunks.covers(finding.location(), checkout)));
            if !counts {
                continue;
            }
            raised += 1;
            let id = FindingId {
                round: NonZeroU32::new(round).expect("a round after another is never 0"),
                number: NonZeroU32::new(raised).expect("counted from 1"),
            };
            raised_blocking |= finding.blocks();
            let mut tracked = Tracked::raised(id, finding, checkout);
            // It may repeat one already filed or waived, so the maintainer decides.
            if named_unfixed {
                tracked.recommendation = tracked.recommendation.map(Recommendation::for_exposing);
            }
            self.tracked.push(tracked);
            finding.tracked = Some(id);
        }
        self.round = round;
        self.head = candidate.head().clone();
        candidate.base().clone_into(&mut self.base);
        self.merge_base = candidate.merge_base().clone();
        self.lane = match candidate.since() {
            None => Some(lane),
            // The least lane is the most capable.
            Some(_) => self.lane.map(|reviewed| reviewed.max(lane)),
        };
        let mut progress = Progress {
            earlier,
            stalled: false,
            started,
            regressed: raised_blocking && !unchanged,
            failing_before: self.failing,
            earned: self.handover,
        };
        self.count(&mut progress);
        Ok(progress)
    }

    /// Count the round `progress` began, the record's last, from its findings as they stand:
    /// whether it failed, stalled and leaves the pull request waiting. A finding a decision
    /// waived or filed since it began no longer counts as one it began with, so boxes ticked
    /// while it ran count as if ticked before it: ones that settled every blocker an earned
    /// round began with ended the wait it ran in.
    fn count(&mut self, progress: &mut Progress) {
        let failing = self.blockers().next().is_some();
        self.failing = progress.failing_before + u32::from(failing);
        let mut started = progress
            .started
            .iter()
            .filter_map(|id| self.find(*id))
            .filter(|tracked| {
                !matches!(
                    tracked.standing,
                    Standing::Waived { .. } | Standing::Filed { .. }
                )
            })
            .peekable();
        let settled = progress.earned && started.peek().is_none();
        progress.stalled = failing
            && progress.regressed
            && started.peek().is_some()
            && started.all(Tracked::is_open);
        if settled {
            self.limit = self.limit.max(progress.failing_before);
        }
        self.handover = failing && (self.failing >= self.limit() || progress.stalled);
    }

    /// Track each of `findings` that would be lost otherwise, open and not blocking: one outside
    /// the change that this round couldn't file, which a tick files, and one in the change on
    /// lines this round didn't review that the reviewer recommends filing, where TJ `files`,
    /// which is asked only for such a one. Its path is read as [`Record::merge`] reads one.
    pub(crate) fn keep_unfiled(
        &mut self,
        findings: &mut Findings,
        files: impl Fn() -> bool,
        checkout: &[String],
    ) {
        let Some(round) = NonZeroU32::new(self.round) else {
            return;
        };
        let mut raised = self
            .tracked
            .iter()
            .filter(|tracked| tracked.id.round == round)
            .count();
        for finding in &mut findings.kept {
            let lost = if finding.in_change() {
                finding.wants_item() && files()
            } else {
                finding.filed().is_none()
            };
            if !lost || finding.blocks() || finding.tracked.is_some() {
                continue;
            }
            raised += 1;
            let id = FindingId {
                round,
                number: u32::try_from(raised)
                    .ok()
                    .and_then(NonZeroU32::new)
                    .expect("counted from 1, and far fewer than u32::MAX"),
            };
            self.tracked.push(Tracked::raised(id, finding, checkout));
            finding.tracked = Some(id);
        }
    }

    /// Move the record to `candidate`, whose author changed nothing since its head: only the
    /// base branch was merged in.
    pub fn carry(&mut self, candidate: &Candidate) {
        self.head = candidate.head().clone();
        candidate.base().clone_into(&mut self.base);
        self.merge_base = candidate.merge_base().clone();
    }

    /// The settled findings, oldest first, which leave a record that has grown too large.
    pub(crate) fn without_settled(&self, count: usize) -> Self {
        let mut dropped = 0;
        let tracked = self
            .tracked
            .iter()
            .filter(|tracked| {
                if !tracked.is_open() && dropped < count {
                    dropped += 1;
                    false
                } else {
                    true
                }
            })
            .cloned()
            .collect();
        Self {
            tracked,
            ..self.clone()
        }
    }
}

/// A record as TJ posted it, with the boxes ticked in its comment since.
#[derive(Debug, Clone)]
pub struct Posted {
    record: Record,
    decisions: Decisions,
    comment: Comment,
    skipped: usize,
}

impl Posted {
    /// `record`, at the end of `comment`, whose boxes say `decisions`.
    pub fn new(mut record: Record, decisions: Decisions, comment: Comment) -> Self {
        // The first record read from a comment starts its chain there.
        record.origin.get_or_insert(comment.id());
        Self {
            record,
            decisions,
            comment,
            skipped: 0,
        }
    }

    /// This record, read after `skipped` newer ones that couldn't be read.
    #[must_use]
    pub fn after_skipping(self, skipped: usize) -> Self {
        Self { skipped, ..self }
    }

    /// The record as posted, before its boxes are applied.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// The boxes ticked in its comment.
    pub fn decisions(&self) -> &Decisions {
        &self.decisions
    }

    /// The comment that holds it.
    pub fn comment(&self) -> &Comment {
        &self.comment
    }
}

/// A comment on the pull request: its ID, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Comment {
    id: u64,
    url: String,
}

impl Comment {
    /// Comment `id`, at `url`.
    pub fn new(id: u64, url: String) -> Self {
        Self { id, url }
    }

    /// Its ID on GitHub, which orders comments.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Its address.
    pub fn url(&self) -> &str {
        &self.url
    }
}

/// The record a run builds on, the comment it was read from, the newer records skipped as
/// unreadable, and the decisions applied to it since.
#[derive(Debug, Clone)]
pub struct Ledger {
    record: Record,
    read: Option<Comment>,
    skipped: usize,
    /// The boxes of that comment already applied to the record.
    ticked: Decisions,
    decided: Decided,
}

impl Ledger {
    /// A first review's `record`, which no comment holds yet, after `skipped` records that
    /// couldn't be read.
    pub fn first(record: Record, skipped: usize) -> Self {
        Self {
            record,
            read: None,
            skipped,
            ticked: Decisions::default(),
            decided: Decided::default(),
        }
    }

    /// `posted`'s record as it stands, applying none of the decisions ticked in its comment.
    pub fn kept(posted: Posted) -> Self {
        Self {
            record: posted.record,
            read: Some(posted.comment),
            skipped: posted.skipped,
            ticked: Decisions::default(),
            decided: Decided::default(),
        }
    }

    /// `posted`'s record, with the decisions ticked in its comment applied, filing each
    /// finding ticked to file with `follow_up`.
    pub(crate) fn decided(
        posted: Posted,
        follow_up: impl FnMut(&Tracked, &Comment, u64) -> Result<Filed, FileError>,
    ) -> Self {
        let Posted {
            mut record,
            decisions,
            comment,
            skipped,
        } = posted;
        let mut follow_up = follow_up;
        let origin = record.origin.unwrap_or(comment.id());
        let decided = record.apply(&decisions, |tracked| follow_up(tracked, &comment, origin));
        Self {
            record,
            read: Some(comment),
            skipped,
            ticked: decisions,
            decided,
        }
    }

    /// Whether `newest`, the newest record on GitHub, was posted after the one this ledger
    /// read, or after none: another review finished first.
    pub(crate) fn is_behind(&self, newest: &Posted) -> bool {
        self.read
            .as_ref()
            .is_none_or(|read| newest.comment().id() > read.id())
    }

    /// Apply the boxes ticked on the comment this ledger read since it was read, as `newest`,
    /// that comment read again, shows them, filing with `follow_up`, so a tick made during a
    /// review isn't lost when its comment stops counting.
    ///
    /// When `round` is the progress of a round merged since, they count as if ticked before
    /// it, and the round is counted again. An earned round ran with the handover still
    /// standing, so "Allow another round" makes it the round allowed. Any other round ran once
    /// the handover that box answered had been lifted, so the box is ignored.
    pub(crate) fn tick_late(
        &mut self,
        newest: &Posted,
        round: Option<&mut Progress>,
        mut follow_up: impl FnMut(&Tracked, &Comment, u64) -> Result<Filed, FileError>,
    ) {
        if self
            .read
            .as_ref()
            .is_none_or(|read| read.id() != newest.comment().id())
        {
            return;
        }
        let mut late = newest.decisions().since(&self.ticked);
        let allows = late.another_round && round.as_ref().is_some_and(|round| round.earned);
        if round.is_some() {
            // Applied below, to the count before the round rather than after it.
            late.another_round = false;
        }
        if late.is_empty() && !allows {
            return;
        }
        let comment = newest.comment();
        let origin = self.record.origin.unwrap_or(comment.id());
        let limit = self.record.limit;
        let mut decided = self
            .record
            .apply(&late, |tracked| follow_up(tracked, comment, origin));
        if let Some(progress) = round {
            // Counted as ticked before the round, so the round itself raises no limit.
            self.record.limit = limit;
            if allows {
                self.record.allow_another_round(progress.failing_before);
                progress.earned = false;
                decided.another_round = true;
            }
            self.record.count(progress);
        }
        self.decided.add(decided);
        self.ticked = newest.decisions().clone();
    }

    /// The findings that [can wait](Tracked::can_wait) for TJ to file: none once an item
    /// couldn't be filed, since the tracker would refuse these too.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = &Tracked> {
        self.record
            .open()
            .filter(|tracked| self.decided.unfiled.is_none() && tracked.can_wait())
    }

    /// File with `follow_up` each finding [waiting](Self::waiting) in the record, which `comment`
    /// now holds, as if it had been ticked there.
    pub(crate) fn file_waiting(
        &mut self,
        comment: &Comment,
        mut follow_up: impl FnMut(&Tracked, &Comment, u64) -> Result<Filed, FileError>,
    ) {
        let waiting = self.waiting().map(Tracked::id).collect();
        let origin = *self.record.origin.get_or_insert(comment.id());
        let decided = self
            .record
            .apply(&Decisions::new(false, Vec::new(), waiting), |tracked| {
                follow_up(tracked, comment, origin)
            });
        self.decided.add(decided);
    }

    /// The record.
    pub fn record(&self) -> &Record {
        &self.record
    }

    pub(crate) fn record_mut(&mut self) -> &mut Record {
        &mut self.record
    }

    /// The comment the record was read from, unless this is a first review.
    pub(crate) fn read(&self) -> Option<&Comment> {
        self.read.as_ref()
    }

    /// How many newer records couldn't be read.
    pub(crate) fn skipped(&self) -> usize {
        self.skipped
    }

    /// Whether this is a first review, with no record read.
    pub(crate) fn is_first(&self) -> bool {
        self.read.is_none()
    }

    /// The boxes of the comment the record was read from that are applied to it.
    pub(crate) fn ticked(&self) -> &Decisions {
        &self.ticked
    }

    pub(crate) fn decisions_applied(&self) -> &Decided {
        &self.decided
    }

    /// What a run of `candidate` on `lane` does next, with the decisions applied, given `since`
    /// as [`Record::next`] takes it.
    pub fn next(&self, candidate: &Candidate, since: Option<&Since>, lane: Lane) -> Next {
        self.record
            .next(candidate, since, lane, !self.decided.is_empty())
    }

    /// Move the record to `candidate`, whose author changed nothing since its head.
    pub fn carry(&mut self, candidate: &Candidate) {
        self.record.carry(candidate);
    }
}

/// How a run that reviewed nothing ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Settled {
    /// It waits for fixes or a decision.
    Wait,
    /// Nothing new since the record.
    Again,
    /// Decisions applied, with no review.
    Recount,
    /// The author changed nothing since: the record moved to the new head.
    Carry,
}

/// A run that reviewed nothing: how it ended, the record it leaves, and the head the status
/// goes on.
#[derive(Debug, Clone, Copy)]
pub struct Settlement<'a> {
    settled: Settled,
    ledger: &'a Ledger,
    candidate: &'a Candidate,
    follows_up: bool,
}

impl<'a> Settlement<'a> {
    /// `ledger`'s record after a run of `candidate` that `settled`, where TJ can file ticked
    /// findings when `follows_up`.
    pub(crate) fn new(
        settled: Settled,
        ledger: &'a Ledger,
        candidate: &'a Candidate,
        follows_up: bool,
    ) -> Self {
        Self {
            settled,
            ledger,
            candidate,
            follows_up,
        }
    }

    pub(crate) fn settled(&self) -> Settled {
        self.settled
    }

    pub(crate) fn ledger(&self) -> &'a Ledger {
        self.ledger
    }

    /// The head the status goes on.
    pub(crate) fn head(&self) -> &'a Oid {
        self.candidate.head()
    }

    /// Whether the change was let past the gate it sets.
    pub(crate) fn unheld(&self) -> bool {
        self.candidate.unheld()
    }

    /// Whether TJ can file a finding ticked to file, so its comment offers that box.
    pub(crate) fn follows_up(&self) -> bool {
        self.follows_up
    }

    /// Whether it posts a comment: only when it changed the record.
    pub(crate) fn posts(&self) -> bool {
        matches!(self.settled, Settled::Recount | Settled::Carry)
    }

    /// Whether the pull request changed since the record in a way no reviewer read: its head,
    /// base branch or merge base moved, and the run waited, or applied decisions, rather than
    /// carrying the record to the head.
    pub(crate) fn unreviewed(&self) -> bool {
        let record = &self.ledger.record;
        self.settled != Settled::Carry
            && (*self.candidate.head() != record.head
                || self.candidate.base() != record.base
                || *self.candidate.merge_base() != record.merge_base)
    }

    /// `failure` while a finding blocks, or while the head holds commits no reviewer read, so
    /// a push is never passed unread, and `success` otherwise.
    pub(crate) fn status(&self) -> Status {
        if self.unreviewed() {
            Status::Failure
        } else {
            self.ledger.record.status()
        }
    }

    /// The status's description, with `show` writing the file of each blocker it names as still
    /// to change. The pull request names those files, so none reaches any text unless its
    /// caller says how it is made safe there.
    pub(crate) fn description(&self, show: impl Fn(&str) -> String) -> String {
        let record = &self.ledger.record;
        let round = record.round;
        let blocking = record.blockers().count();
        match record.awaited() {
            Some(Awaited::Decision) => {
                return format!(
                    "Waiting for a decision on {} after round {round}",
                    Counted(blocking, "blocking finding")
                );
            }
            Some(Awaited::Fixes) => {
                // Nothing pushed leaves every blocker's file alone.
                let left: Vec<&Tracked> = match self.candidate.since() {
                    Some(since) => record.untouched(since).collect(),
                    None => record.blockers().collect(),
                };
                let left: Vec<String> = left
                    .iter()
                    .map(|tracked| {
                        let file = show(tracked.wording.location().file());
                        format!("{} in {file}", tracked.id)
                    })
                    .collect();
                // Boxes ticked during the run may have settled each one left alone.
                if !left.is_empty() {
                    return format!(
                        "Waiting for fixes after round {round}: still to change {}",
                        left.join(", ")
                    );
                }
            }
            None => {}
        }
        if self.unreviewed() {
            return format!(
                "Decisions applied after round {round}: what changed since isn't reviewed yet, \
                 so run tj review again"
            );
        }
        let lead = match self.settled {
            Settled::Carry => "Only the base branch merged in since".to_owned(),
            Settled::Recount => "Decisions applied".to_owned(),
            Settled::Wait | Settled::Again => record.reviewed_on().map_or_else(
                || "Already reviewed".to_owned(),
                |lanes| format!("Already reviewed on {lanes}"),
            ),
        };
        match blocking {
            0 => format!("{lead}: no blocking findings after round {round}"),
            _ => format!(
                "{lead}: {} open after round {round}",
                Counted(blocking, "blocking finding")
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::review::{Kind, Scope, Severity};

    fn oid(c: char) -> Oid {
        Oid::parse(&c.to_string().repeat(40)).unwrap()
    }

    fn candidate(head: char) -> Candidate {
        Candidate::new("main".to_owned(), oid('a'), oid(head))
    }

    fn id(text: &str) -> FindingId {
        FindingId::parse(text).unwrap()
    }

    /// What changed since a round: line 1 of each of `files`.
    fn since(files: &[&str]) -> Since {
        let mut hunks = Hunks::default();
        for file in files {
            hunks.add(file, 1, 1);
        }
        Since::new(oid('d'), 3, oid('e'), hunks)
    }

    fn record() -> Record {
        Record::new(NonZeroU32::new(7).unwrap(), Cap::default(), &candidate('b'))
    }

    /// A finding on `file` at `line`, rated `severity`, in the change unless `outside`.
    fn finding(file: &str, line: u32, severity: Severity, scope: Scope) -> Finding {
        Finding::new(
            Location::new(file.to_owned(), Some(line)).unwrap(),
            Kind::Defect,
            severity,
            None,
            format!("{file}:{line}"),
            "breaks".to_owned(),
            None,
        )
        .unwrap()
        .reaching(scope, false)
    }

    fn high(file: &str, line: u32) -> Finding {
        finding(file, line, Severity::High, Scope::Change)
    }

    fn reviewed(kept: Vec<Finding>, verdicts: &[(&str, bool)]) -> Findings {
        Findings::new(kept, Vec::new(), Vec::new()).with_verdicts(
            verdicts
                .iter()
                .map(|(text, fixed)| {
                    let recommendation =
                        (!fixed).then(|| Recommendation::new(Action::Fix, "fix it".to_owned()));
                    (
                        id(text),
                        Verdict::new(*fixed, "seen".to_owned(), recommendation),
                    )
                })
                .collect(),
        )
    }

    /// Absorb `kept` with `verdicts` into `record` as a review of `head`.
    fn merge(
        record: &mut Record,
        head: char,
        kept: Vec<Finding>,
        verdicts: &[(&str, bool)],
    ) -> Result<(Progress, Findings), RoundError> {
        let mut findings = reviewed(kept, verdicts);
        record
            .merge(&candidate(head), Lane::L4, &mut findings, &[])
            .map(|progress| (progress, findings))
    }

    fn standing(record: &Record, text: &str) -> Standing {
        record.find(id(text)).unwrap().standing.clone()
    }

    #[test]
    fn a_finding_id_is_r_round_dash_number_each_from_one() {
        let parsed = id("R12-3");
        assert_eq!(parsed.round(), 12);
        assert_eq!(parsed.to_string(), "R12-3");
        for text in [
            "R0-1", "R1-0", "R01-1", "r1-1", "R1", "R1-", "R-1", "R1-1x", "R+1-1",
        ] {
            assert!(FindingId::parse(text).is_err(), "{text}");
        }
        assert!(id("R1-2") < id("R1-10") && id("R1-10") < id("R2-1"));
    }

    #[test]
    fn a_cap_is_at_least_one_and_three_by_default() {
        assert_eq!(Cap::default().get(), 3);
        assert_eq!(Cap::new(0), Err(CapError(0)));
        assert_eq!(Cap::new(1).unwrap().get(), 1);
    }

    #[test]
    fn hunks_cover_a_finding_within_three_lines_of_a_change() {
        let mut hunks = Hunks::default();
        hunks.add("a.rs", 10, 2);
        hunks.add("a.rs", 40, 0);
        hunks.touch("logo.png");
        let at = |file: &str, line: Option<u32>| {
            hunks.covers(&Location::new(file.to_owned(), line).unwrap(), &[])
        };
        for line in [7, 10, 11, 14, 37, 43] {
            assert!(at("a.rs", Some(line)), "{line}");
            assert!(at("./a.rs", Some(line)), "{line}");
        }
        for line in [6, 15, 36, 44] {
            assert!(!at("a.rs", Some(line)), "{line}");
        }
        assert!(at("a.rs", None));
        assert!(at("logo.png", Some(900)));
        assert!(!at("b.rs", None));
        assert!(!hunks.is_empty() && Hunks::default().is_empty());
    }

    #[test]
    fn hunks_are_read_from_a_file_s_headers_alone() {
        let mut hunks = Hunks::default();
        hunks.read(
            "a.rs",
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1 @@ fn a\n-x\n+@@ -1 +900,1 @@\n@@ -20,0 +30,4 @@\n",
        );
        hunks.read(
            "logo.png",
            "Binary files a/logo.png and b/logo.png differ\n",
        );
        let at = |file: &str, line: u32| {
            hunks.covers(&Location::new(file.to_owned(), Some(line)).unwrap(), &[])
        };
        assert!(at("a.rs", 1) && at("a.rs", 4) && at("a.rs", 33) && at("a.rs", 36));
        assert!(!at("a.rs", 900) && !at("a.rs", 26) && !at("a.rs", 37));
        assert!(at("logo.png", 1));
    }

    #[test]
    fn the_first_review_tracks_blocking_findings_and_those_in_the_change() {
        let mut record = record();
        let (progress, findings) = merge(
            &mut record,
            'b',
            vec![
                high("a.rs", 1),
                finding("a.rs", 9, Severity::Low, Scope::Change),
                finding("old.rs", 2, Severity::Low, Scope::Outside),
                finding("old.rs", 3, Severity::High, Scope::Outside),
            ],
            &[],
        )
        .unwrap();
        let ids: Vec<Option<String>> = findings
            .kept
            .iter()
            .map(|finding| finding.tracked.map(|id| id.to_string()))
            .collect();
        assert_eq!(
            ids,
            [
                Some("R1-1".to_owned()),
                Some("R1-2".to_owned()),
                None,
                Some("R1-3".to_owned())
            ]
        );
        assert_eq!(progress.earlier(), []);
        assert_eq!((record.round(), record.failing()), (1, 1));
        assert_eq!(record.status(), Status::Failure);
        assert!(!record.handover());
        assert_eq!(
            record.find(id("R1-1")).unwrap().wording.label,
            "HIGH · defect"
        );
    }

    #[test]
    fn a_later_review_fixes_by_id_and_tracks_only_what_the_push_touched() {
        let mut record = record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        let mut hunks = Hunks::default();
        hunks.add("a.rs", 1, 1);
        let since = Since::new(oid('b'), 1, oid('e'), hunks);
        let mut findings = reviewed(
            vec![
                finding("a.rs", 2, Severity::Low, Scope::Change),
                finding("b.rs", 50, Severity::Medium, Scope::Change),
            ],
            &[("R1-1", true)],
        );
        let progress = record
            .merge(
                &candidate('c').with_since(since),
                Lane::L4,
                &mut findings,
                &[],
            )
            .unwrap();
        assert_eq!(progress.earlier(), [id("R1-1")]);
        assert_eq!(standing(&record, "R1-1"), Standing::Fixed { round: 2 });
        assert_eq!(findings.kept[0].tracked, Some(id("R2-1")));
        assert_eq!(findings.kept[1].tracked, None, "outside the push");
        assert_eq!(record.status(), Status::Success);
        assert_eq!((record.round(), record.failing()), (2, 1));
        assert_eq!(record.head(), &oid('c'));
    }

    #[test]
    fn a_not_fixed_verdict_that_recommends_nothing_keeps_the_earlier_recommendation() {
        let mut record = record();
        let earlier =
            high("a.rs", 1).following(None, Recommendation::new(Action::Waive, "safe".to_owned()));
        merge(&mut record, 'b', vec![earlier], &[]).unwrap();
        let mut findings = Findings::new(Vec::new(), Vec::new(), Vec::new()).with_verdicts(
            [(
                id("R1-1"),
                Verdict::new(false, "still there".to_owned(), None),
            )]
            .into_iter()
            .collect(),
        );

        record
            .merge(&candidate('c'), Lane::L4, &mut findings, &[])
            .unwrap();

        assert_eq!(standing(&record, "R1-1"), Standing::Open);
        let kept = record.find(id("R1-1")).unwrap().recommendation().unwrap();
        assert_eq!(kept.action(), Action::Waive);
    }

    #[test]
    fn a_review_with_a_verdict_missing_or_unknown_changes_nothing() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![high("a.rs", 1), high("b.rs", 1)],
            &[],
        )
        .unwrap();
        let before = record.clone();
        assert_eq!(
            merge(&mut record, 'c', Vec::new(), &[("R1-1", true)]).unwrap_err(),
            RoundError::Missing(vec![id("R1-2")])
        );
        assert_eq!(
            merge(
                &mut record,
                'c',
                Vec::new(),
                &[("R1-1", true), ("R1-2", false), ("R1-3", true)]
            )
            .unwrap_err(),
            RoundError::Unknown(id("R1-3"))
        );
        // Every field, each finding's wording, effect and standing included.
        assert_eq!(format!("{record:?}"), format!("{before:?}"));
        assert_eq!(
            RoundError::Missing(vec![id("R1-1"), id("R1-2")]).to_string(),
            "the reviewer gave no verdict on R1-1, R1-2"
        );
    }

    #[test]
    fn a_fixed_finding_reopens_under_its_id_and_a_blocker_naming_a_settled_one_still_blocks() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![high("a.rs", 1), high("b.rs", 1)],
            &[],
        )
        .unwrap();
        merge(
            &mut record,
            'c',
            Vec::new(),
            &[("R1-1", true), ("R1-2", true)],
        )
        .unwrap();
        let mut back = high("a.rs", 1);
        back.reopens = Some(id("R1-1"));
        let (_, findings) = merge(&mut record, 'd', vec![back], &[]).unwrap();
        assert_eq!(standing(&record, "R1-1"), Standing::Open);
        assert_eq!(findings.kept[0].tracked, Some(id("R1-1")));
        assert_eq!(record.tracked().len(), 2);

        let mut record = self::record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", false)]).unwrap();
        record.apply(
            &Decisions::new(false, vec![id("R1-1")], vec![id("R2-1")]),
            |_| Ok(Filed::new("#1".to_owned(), None)),
        );
        let mut back = high("a.rs", 1);
        back.reopens = Some(id("R1-1"));
        let mut again = high("b.rs", 1);
        again.reopens = Some(id("R2-1"));
        let (_, findings) = merge(&mut record, 'd', vec![back, again], &[]).unwrap();
        assert_eq!(standing(&record, "R1-1"), Standing::Waived { round: 2 });
        assert!(matches!(
            record.find(id("R2-1")).unwrap().standing,
            Standing::Filed { .. }
        ));
        assert_eq!(findings.kept[0].tracked, Some(id("R3-1")));
        assert_eq!(findings.kept[1].tracked, Some(id("R3-2")));
        assert_eq!(record.status(), Status::Failure);
    }

    #[test]
    fn a_round_that_fixes_nothing_and_brings_a_fixed_blocker_back_hands_over_early() {
        let mut record = Record::new(
            NonZeroU32::new(7).unwrap(),
            Cap::new(5).unwrap(),
            &candidate('b'),
        );
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", true)]).unwrap();
        assert!(!record.handover());
        let mut back = high("a.rs", 1);
        back.reopens = Some(id("R1-1"));

        let (progress, _) = merge(&mut record, 'd', vec![back], &[("R2-1", false)]).unwrap();

        assert!(progress.stalled());
        assert!(record.handover());
        assert_eq!(record.failing(), 3);
    }

    #[test]
    fn a_reopened_finding_takes_the_new_findings_effect_wording_and_exposing_advice() {
        let mut record = record();
        let small = finding("a.rs", 1, Severity::Low, Scope::Change)
            .following(None, Recommendation::new(Action::File, "later".to_owned()));
        merge(&mut record, 'b', vec![small], &[]).unwrap();
        merge(&mut record, 'c', Vec::new(), &[("R1-1", true)]).unwrap();
        let mut back = Finding::new(
            Location::new("b.rs".to_owned(), Some(9)).unwrap(),
            Kind::Defect,
            Severity::Critical,
            None,
            "Logs the token.".to_owned(),
            "It leaks.".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Change, true)
        .following(None, Recommendation::new(Action::File, "later".to_owned()));
        back.reopens = Some(id("R1-1"));

        merge(&mut record, 'd', vec![back], &[]).unwrap();

        let tracked = record.find(id("R1-1")).unwrap();
        assert!(tracked.blocks() && tracked.effect().exposes());
        assert_eq!(tracked.wording().summary(), "Logs the token.");
        assert_eq!(tracked.wording().location().to_string(), "b.rs:9");
        assert!(tracked.wording().label().starts_with("CRITICAL"));
        assert_eq!(tracked.recommendation().unwrap().action(), Action::Fix);
        assert_eq!(record.status(), Status::Failure);
    }

    #[test]
    fn a_finding_at_an_open_ones_file_and_line_is_tracked_as_its_own() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![finding("a.rs", 10, Severity::Low, Scope::Change)],
            &[],
        )
        .unwrap();
        let leak = finding("a.rs", 10, Severity::Low, Scope::Change).reaching(Scope::Change, true);

        let (_, findings) = merge(&mut record, 'c', vec![leak], &[("R1-1", false)]).unwrap();

        assert_eq!(findings.kept[0].tracked, Some(id("R2-1")));
        let leak = record.find(id("R2-1")).unwrap();
        assert!(leak.blocks() && leak.effect().exposes());
        // Fixing the first leaves the second blocking.
        merge(
            &mut record,
            'd',
            Vec::new(),
            &[("R1-1", true), ("R2-1", false)],
        )
        .unwrap();
        assert_eq!(record.status(), Status::Failure);
    }

    #[test]
    fn two_findings_reopening_one_id_reopen_it_once_and_track_the_other() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![finding("a.rs", 1, Severity::Low, Scope::Change)],
            &[],
        )
        .unwrap();
        merge(&mut record, 'c', Vec::new(), &[("R1-1", true)]).unwrap();
        let mut small = finding("a.rs", 1, Severity::Low, Scope::Change);
        small.reopens = Some(id("R1-1"));
        let mut serious = high("a.rs", 2);
        serious.reopens = Some(id("R1-1"));

        let (_, findings) = merge(&mut record, 'd', vec![small, serious], &[]).unwrap();

        assert_eq!(findings.kept[0].tracked, Some(id("R1-1")));
        assert_eq!(findings.kept[1].tracked, Some(id("R3-1")));
        assert_eq!(standing(&record, "R1-1"), Standing::Open);
        assert!(record.find(id("R3-1")).unwrap().blocks());
        assert_eq!(record.status(), Status::Failure);
    }

    #[test]
    fn a_finding_outside_the_change_that_wasnt_filed_is_kept_until_ticked() {
        let mut record = record();
        let mut findings = reviewed(
            vec![
                finding("old.rs", 1, Severity::Low, Scope::Outside),
                finding("filed.rs", 1, Severity::Low, Scope::Outside),
            ],
            &[],
        );
        record
            .merge(&candidate('b'), Lane::L4, &mut findings, &[])
            .unwrap();
        findings.kept[1].filed = Some(Filed::new("#4".to_owned(), None));

        record.keep_unfiled(&mut findings, || false, &[]);

        assert_eq!(findings.kept[0].tracked, Some(id("R1-1")));
        assert_eq!(findings.kept[1].tracked, None);
        let kept = record.find(id("R1-1")).unwrap();
        assert!(kept.is_open() && !kept.blocks() && !kept.effect().in_change());
        assert_eq!(record.status(), Status::Success);
        // Nothing ticked files nothing; a tick files it.
        let decided = record.apply(&Decisions::default(), |_| unreachable!("not ticked"));
        assert!(decided.is_empty());
        let decided = record.apply(
            &Decisions::new(false, Vec::new(), vec![id("R1-1")]),
            |tracked| Ok(Filed::new(format!("#{}", tracked.id()), None)),
        );
        assert_eq!(decided.filed()[0].0, id("R1-1"));
    }

    #[test]
    fn an_item_filed_before_a_stop_settles_its_finding_and_files_no_more() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![high("a.rs", 1), high("b.rs", 1)],
            &[],
        )
        .unwrap();
        let mut asked = Vec::new();

        let decided = record.apply(
            &Decisions::new(false, Vec::new(), vec![id("R1-1"), id("R1-2")]),
            |tracked| {
                asked.push(tracked.id());
                Err(FileError::Interrupted(Some(Filed::new(
                    "#8".to_owned(),
                    None,
                ))))
            },
        );

        assert_eq!(asked, [id("R1-1")]);
        assert_eq!(decided.filed()[0].0, id("R1-1"));
        assert!(matches!(standing(&record, "R1-1"), Standing::Filed { .. }));
        assert_eq!(decided.unfiled().unwrap().0, [id("R1-2")]);
        assert_eq!(standing(&record, "R1-2"), Standing::Open);
    }

    #[test]
    fn a_small_finding_on_a_changed_line_is_tracked_however_its_file_is_spelled() {
        let mut hunks = Hunks::default();
        hunks.add("icons/a@2x.svg", 4, 1);
        let checkout = [
            "/review/checkout".to_owned(),
            r"C:\review\checkout".to_owned(),
        ];
        for file in [
            "icons/a@2x.svg",
            "./icons/a\u{ff20}2x.svg",
            "/review/checkout/icons/a@2x.svg",
            r"C:\review\checkout\icons\a@2x.svg",
            "icons\\a\u{ff20}2x.svg",
        ] {
            let location = Location::new(file.to_owned(), Some(4)).unwrap();
            assert!(hunks.covers(&location, &checkout), "{file}");
        }
        assert!(!hunks.covers(
            &Location::new("/elsewhere/icons/a@2x.svg".to_owned(), Some(4)).unwrap(),
            &checkout
        ));

        let mut record = record();
        merge(&mut record, 'b', Vec::new(), &[]).unwrap();
        let since = Since::new(oid('b'), 1, oid('f'), hunks);
        let mut findings = reviewed(
            vec![finding(
                "/review/checkout/icons/a\u{ff20}2x.svg",
                4,
                Severity::Low,
                Scope::Change,
            )],
            &[],
        );
        record
            .merge(
                &candidate('c').with_since(since),
                Lane::L4,
                &mut findings,
                &checkout,
            )
            .unwrap();
        assert_eq!(findings.kept[0].tracked, Some(id("R2-1")));
        assert_eq!(
            record.find(id("R2-1")).unwrap().wording().location().file(),
            "icons/a@2x.svg"
        );
    }

    #[test]
    fn another_base_branch_or_merge_base_at_the_same_head_is_reviewed_again() {
        let mut record = record();
        merge(&mut record, 'b', Vec::new(), &[]).unwrap();
        assert_eq!(
            record.next(&candidate('b'), None, Lane::L4, false),
            Next::Again
        );
        let retargeted = Candidate::new("release".to_owned(), oid('a'), oid('b'));
        assert_eq!(
            record.next(&retargeted, None, Lane::L4, false),
            Next::Proceed
        );
        assert_eq!(
            record.next(&retargeted, None, Lane::L4, true),
            Next::Proceed
        );
        // The base branch was force-pushed back, so the pull request holds commits no round read.
        let rewound = Candidate::new("main".to_owned(), oid('9'), oid('b'));
        assert_eq!(record.next(&rewound, None, Lane::L4, false), Next::Proceed);
    }

    #[test]
    fn a_more_capable_lane_reviews_again_what_a_less_capable_one_read() {
        let mut record = record();
        assert_eq!(
            record.next(&candidate('b'), None, Lane::L2, false),
            Next::Proceed,
            "nothing reviewed yet"
        );
        merge(&mut record, 'b', Vec::new(), &[]).unwrap();
        let next = |record: &Record, lane, changed| {
            // At the reviewed head, and with only the base branch merged in since.
            let merged = record.next(&candidate('c'), Some(&since(&[])), lane, changed);
            (record.next(&candidate('b'), None, lane, changed), merged)
        };
        for lane in [Lane::L4, Lane::L5] {
            assert_eq!(next(&record, lane, false), (Next::Again, Next::Proceed));
        }
        assert_eq!(next(&record, Lane::L3, false), (Next::Reread, Next::Reread));
        // Ticked boxes apply with no reviewer, whatever the lane.
        assert_eq!(
            next(&record, Lane::L3, true),
            (Next::Recount, Next::Proceed)
        );
        let pushed = since(&["a.rs"]);
        assert_eq!(
            record.next(&candidate('c'), Some(&pushed), Lane::L3, false),
            Next::Proceed,
            "a push is reviewed as any other"
        );

        // A record from before records held a lane may have been reviewed on any.
        record.lane = None;
        assert_eq!(next(&record, Lane::L6, false), (Next::Reread, Next::Reread));
    }

    #[test]
    fn a_record_holds_the_least_capable_lane_that_read_any_of_the_change() {
        let mut record = record();
        let review = |record: &mut Record, candidate: Candidate, lane| {
            record
                .merge(&candidate, lane, &mut reviewed(Vec::new(), &[]), &[])
                .unwrap();
            record.lane()
        };
        let pushed = || candidate('c').with_since(since(&["a.rs"]));
        assert_eq!(
            review(&mut record, candidate('b'), Lane::L4),
            Some(Lane::L4)
        );
        assert_eq!(review(&mut record, pushed(), Lane::L2), Some(Lane::L4));
        assert_eq!(
            review(&mut record, candidate('c'), Lane::L2),
            Some(Lane::L2)
        );
        assert_eq!(review(&mut record, pushed(), Lane::L5), Some(Lane::L5));
        // A later round can't say on which lane an older `tj` reviewed the rest.
        record.lane = None;
        assert_eq!(review(&mut record, pushed(), Lane::L1), None);
    }

    #[test]
    fn a_second_review_of_the_same_change_is_not_one_without_progress() {
        let mut record = record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();

        let (progress, _) =
            merge(&mut record, 'b', vec![high("b.rs", 1)], &[("R1-1", false)]).unwrap();

        assert!(!progress.stalled() && !record.handover());
        assert_eq!(record.failing(), 2);
    }

    #[test]
    fn a_waiting_pull_request_waits_on_every_lane() {
        let record = handed_over();
        assert_eq!(
            record.next(&candidate('d'), None, Lane::L1, false),
            Next::Wait
        );
    }

    #[test]
    fn another_round_allows_exactly_one_more_failing_review_after_an_early_handover() {
        let mut record = record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", false)]).unwrap();
        assert!(record.handover());
        assert_eq!(record.failing(), 2);

        record.apply(&Decisions::new(true, Vec::new(), Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!(record.limit(), 3);
        assert!(!record.handover());
        merge(
            &mut record,
            'd',
            Vec::new(),
            &[("R1-1", false), ("R2-1", true)],
        )
        .unwrap();

        assert_eq!(record.failing(), 3);
        assert!(record.handover(), "one more failing review, not two");
    }

    /// A record waiting at the cap: three failing reviews, each raising one blocker, the last
    /// on `c.rs`.
    fn handed_over() -> Record {
        let mut record = record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", true)]).unwrap();
        merge(&mut record, 'd', vec![high("c.rs", 1)], &[("R2-1", true)]).unwrap();
        record
    }

    #[test]
    fn after_the_third_failing_review_only_a_push_to_every_blocker_s_file_is_reviewed() {
        let record = handed_over();
        assert_eq!((record.round(), record.failing()), (3, 3));
        assert_eq!(record.awaited(), Some(Awaited::Fixes));
        assert_eq!(
            record.next(&candidate('d'), None, Lane::L4, false),
            Next::Wait
        );
        let pushed = candidate('e');
        for (changed, next) in [
            (&["c.rs"][..], Next::Proceed),
            (&["c.rs", "b.rs"], Next::Proceed),
            (&["b.rs"], Next::Wait),
            (&[], Next::Wait),
        ] {
            let since = since(changed);
            assert_eq!(
                record.next(&pushed, Some(&since), Lane::L4, false),
                next,
                "{changed:?}"
            );
        }
        // A push TJ can't compare, as after a rebase.
        assert_eq!(record.next(&pushed, None, Lane::L4, false), Next::Proceed);
    }

    #[test]
    fn each_open_blocker_s_file_must_change() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![
                high("a.rs", 1),
                high("b.rs", 90),
                finding("c.rs", 1, Severity::Low, Scope::Change),
            ],
            &[],
        )
        .unwrap();
        let left = |changed: &[&str]| -> Vec<String> {
            let since = since(changed);
            record
                .untouched(&since)
                .map(|tracked| tracked.id.to_string())
                .collect()
        };
        assert_eq!(left(&[]), ["R1-1", "R1-2"]);
        // Any line of the file counts, and a small finding's file doesn't.
        assert_eq!(left(&["b.rs", "c.rs"]), ["R1-1"]);
        assert_eq!(left(&["a.rs", "b.rs"]), Vec::<String>::new());
    }

    /// Fail round after round, each fixing the blocker before it and raising another on a new
    /// line, until `failing` rounds have failed.
    fn fail_until(record: &mut Record, failing: u32) {
        while record.failing() < failing {
            let open: Vec<String> = record
                .open()
                .map(|tracked| tracked.id.to_string())
                .collect();
            let verdicts: Vec<(&str, bool)> = open.iter().map(|id| (id.as_str(), true)).collect();
            merge(record, 'd', vec![high("c.rs", 1)], &verdicts).unwrap();
        }
    }

    /// The failing reviews at which a waiting `record` needs a decision.
    fn decides_at(mut record: Record) -> u32 {
        while record.awaited() != Some(Awaited::Decision) {
            let next = record.failing() + 1;
            fail_until(&mut record, next);
        }
        record.failing()
    }

    #[test]
    fn a_person_is_needed_after_as_many_more_failing_reviews_as_the_cap() {
        let mut record = handed_over();
        assert_eq!(decides_at(record.clone()), 6);
        fail_until(&mut record, 6);
        assert_eq!(
            record.next(&candidate('e'), Some(&since(&["c.rs"])), Lane::L4, false),
            Next::Wait
        );
        assert_eq!(
            record.next(&candidate('e'), None, Lane::L4, false),
            Next::Wait
        );

        // Another round, and as many more can be earned.
        let mut another = record.clone();
        another.apply(&Decisions::new(true, Vec::new(), Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!(another.limit(), 7);
        assert_eq!(decides_at_after_one(another), 10);

        // Settling every blocker starts the count again.
        record.apply(&Decisions::new(false, vec![id("R6-1")], Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!((record.limit(), record.awaited()), (6, None));
        assert_eq!(decides_at_after_one(record), 9);
    }

    /// [`decides_at`], once one more review has failed.
    fn decides_at_after_one(mut record: Record) -> u32 {
        let next = record.failing() + 1;
        fail_until(&mut record, next);
        assert_eq!(record.awaited(), Some(Awaited::Fixes));
        decides_at(record)
    }

    #[test]
    fn a_review_a_push_earned_says_so_and_late_ticks_count_as_made_before_it() {
        let mut record = handed_over();
        let (progress, _) = merge(&mut record, 'e', Vec::new(), &[("R3-1", false)]).unwrap();
        assert!(progress.earned());

        // A fourth failing review, so the count stands past the cap.
        let mut fourth = handed_over();
        fail_until(&mut fourth, 4);
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let posted = |decisions| Posted::new(fourth.clone(), decisions, comment.clone());
        let mut ledger = Ledger::kept(posted(Decisions::default()));
        let (mut progress, _) =
            merge(ledger.record_mut(), 'e', Vec::new(), &[("R4-1", false)]).unwrap();
        ledger.tick_late(
            &posted(Decisions::new(false, vec![id("R4-1")], Vec::new())),
            Some(&mut progress),
            |_, _, _| unreachable!("nothing is followed up"),
        );
        // As if waived before the round: the count starts again at the four that had failed.
        let record = ledger.record();
        assert_eq!(
            (record.failing(), record.limit(), record.awaited()),
            (4, 4, None)
        );

        assert!(
            !merge(&mut self::record(), 'b', vec![high("a.rs", 1)], &[])
                .unwrap()
                .0
                .earned()
        );
    }

    #[test]
    fn another_round_ticked_while_an_earned_round_runs_counts_as_ticked_before_it() {
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let mut fifth = handed_over();
        fail_until(&mut fifth, 5);
        let posted = |decisions| Posted::new(fifth.clone(), decisions, comment.clone());
        let mut ledger = Ledger::kept(posted(Decisions::default()));
        let (mut progress, _) =
            merge(ledger.record_mut(), 'e', Vec::new(), &[("R5-1", false)]).unwrap();
        assert!(progress.earned());
        assert_eq!(ledger.record().awaited(), Some(Awaited::Decision));

        ledger.tick_late(
            &posted(Decisions::new(true, Vec::new(), Vec::new())),
            Some(&mut progress),
            |_, _, _| unreachable!("nothing is followed up"),
        );

        // As if ticked before the round: it was the round allowed, and three more can be earned.
        assert!(!progress.earned());
        assert!(ledger.decisions_applied().another_round());
        let record = ledger.record();
        assert_eq!(
            (record.failing(), record.limit(), record.awaited()),
            (6, 6, Some(Awaited::Fixes))
        );
    }

    #[test]
    fn a_review_that_fixed_nothing_and_raised_a_blocker_hands_over_early() {
        let mut record = record();
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        let (progress, _) =
            merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", false)]).unwrap();
        assert!(progress.stalled() && record.handover());

        // Not when it began with no blocker open.
        let mut record = self::record();
        merge(
            &mut record,
            'b',
            vec![finding("a.rs", 1, Severity::Low, Scope::Change)],
            &[],
        )
        .unwrap();
        let (progress, _) =
            merge(&mut record, 'c', vec![high("b.rs", 1)], &[("R1-1", false)]).unwrap();
        assert!(!progress.stalled() && !record.handover());
    }

    #[test]
    fn what_a_run_does_follows_from_the_record_once_decisions_apply() {
        let mut record = record();
        assert_eq!(
            record.next(&candidate('b'), None, Lane::L4, false),
            Next::Proceed,
            "nothing reviewed yet"
        );
        merge(&mut record, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        assert_eq!(
            record.next(&candidate('b'), None, Lane::L4, false),
            Next::Again
        );
        assert_eq!(
            record.next(&candidate('c'), None, Lane::L4, false),
            Next::Proceed
        );

        let waive = |ids: &[&str]| {
            Decisions::new(false, ids.iter().map(|text| id(text)).collect(), Vec::new())
        };
        let mut all = handed_over();
        all.apply(&waive(&["R3-1"]), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!(
            all.next(&candidate('d'), None, Lane::L4, true),
            Next::Recount
        );
        assert_eq!(
            all.next(&candidate('e'), None, Lane::L4, true),
            Next::Proceed
        );
        let mut another = handed_over();
        another.apply(&Decisions::new(true, Vec::new(), Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!(
            another.next(&candidate('e'), None, Lane::L4, true),
            Next::Proceed
        );
        let mut partly = handed_over();
        partly.apply(&waive(&["R9-9"]), |_| {
            unreachable!("nothing is followed up")
        });
        let elsewhere = since(&["a.rs"]);
        assert_eq!(
            partly.next(&candidate('e'), Some(&elsewhere), Lane::L4, false),
            Next::Wait
        );
    }

    #[test]
    fn ticks_settle_findings_before_any_handover_and_follow_up_wins_over_waive() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![
                high("a.rs", 1),
                finding("b.rs", 1, Severity::Low, Scope::Change),
            ],
            &[],
        )
        .unwrap();
        assert!(!record.handover());
        let decided = record.apply(
            &Decisions::new(true, vec![id("R1-1"), id("R1-2")], vec![id("R1-1")]),
            |tracked| Ok(Filed::new(format!("#{}", tracked.id()), None)),
        );
        assert_eq!(decided.filed()[0].0, id("R1-1"));
        assert_eq!(decided.waived(), [id("R1-2")]);
        assert!(!decided.another_round(), "only at a handover");
        assert_eq!(record.limit(), 3);
        assert_eq!(record.status(), Status::Success);
    }

    #[test]
    fn a_box_ticked_while_a_round_runs_counts_as_ticked_before_it() {
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let mut first = record();
        merge(&mut first, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        let read = || {
            Ledger::kept(Posted::new(
                first.clone(),
                Decisions::default(),
                comment.clone(),
            ))
        };
        let late = Posted::new(
            first.clone(),
            Decisions::new(false, vec![id("R1-1")], Vec::new()),
            comment.clone(),
        );
        let follow_up = |_: &Tracked, _: &Comment, _: u64| -> Result<Filed, FileError> {
            unreachable!("nothing is followed up")
        };

        // Waived, R1-1 no longer blocks, so the round that left it open didn't fail.
        let mut ledger = read();
        let (mut progress, _) =
            merge(ledger.record_mut(), 'c', Vec::new(), &[("R1-1", false)]).unwrap();
        ledger.tick_late(&late, Some(&mut progress), follow_up);
        assert_eq!(ledger.record().failing(), 1);
        assert_eq!(ledger.record().status(), Status::Success);

        // A round that also raised a blocker didn't stall: once R1-1 is waived, it began with
        // no blocker to fix.
        let mut ledger = read();
        let (mut progress, _) = merge(
            ledger.record_mut(),
            'c',
            vec![high("b.rs", 1)],
            &[("R1-1", false)],
        )
        .unwrap();
        assert!(progress.stalled() && ledger.record().handover());
        ledger.tick_late(&late, Some(&mut progress), follow_up);
        assert!(!progress.stalled());
        assert!(!ledger.record().handover());
        assert_eq!(ledger.record().failing(), 2);
    }

    #[test]
    fn another_round_ticked_while_a_round_runs_leaves_that_round_s_handover() {
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let mut first = Record::new(
            NonZeroU32::new(7).unwrap(),
            Cap::new(1).unwrap(),
            &candidate('b'),
        );
        merge(&mut first, 'b', vec![high("a.rs", 1)], &[]).unwrap();
        assert!(first.handover());
        let follow_up = |_: &Tracked, _: &Comment, _: u64| -> Result<Filed, FileError> {
            unreachable!("nothing is followed up")
        };
        // Waiving R1-1 lifts the handover, so round 2 runs, fails and hands over itself.
        let mut ledger = Ledger::decided(
            Posted::new(
                first.clone(),
                Decisions::new(false, vec![id("R1-1")], Vec::new()),
                comment.clone(),
            ),
            follow_up,
        );
        let (mut progress, _) =
            merge(ledger.record_mut(), 'c', vec![high("b.rs", 1)], &[]).unwrap();
        assert!(ledger.record().handover());

        // The tick answered round 1's handover, which nothing waits on any more.
        let late = Posted::new(
            first,
            Decisions::new(true, vec![id("R1-1")], Vec::new()),
            comment,
        );
        ledger.tick_late(&late, Some(&mut progress), follow_up);

        assert!(ledger.record().handover());
        assert_eq!(ledger.record().limit(), 1);
        assert!(!ledger.decisions_applied().another_round());
    }

    #[test]
    fn decisions_waive_file_and_allow_another_round() {
        let mut record = handed_over();
        let decided = record.apply(&Decisions::new(false, vec![id("R3-1")], Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert_eq!(decided.waived(), [id("R3-1")]);
        assert_eq!(record.status(), Status::Success);
        assert!(!record.handover());

        let mut record = handed_over();
        let decided = record.apply(
            &Decisions::new(false, Vec::new(), vec![id("R3-1")]),
            |tracked| Ok(Filed::new(format!("#{}", tracked.id()), None)),
        );
        assert_eq!(decided.filed()[0].0, id("R3-1"));
        assert!(matches!(
            standing(&record, "R3-1"),
            Standing::Filed { round: 3, .. }
        ));

        let mut record = handed_over();
        let decided = record.apply(&Decisions::new(true, Vec::new(), Vec::new()), |_| {
            unreachable!("nothing is followed up")
        });
        assert!(decided.another_round() && !record.handover());
        assert_eq!((record.limit(), record.status()), (4, Status::Failure));
        // A round after the cap that still fails hands over again.
        merge(&mut record, 'e', Vec::new(), &[("R3-1", false)]).unwrap();
        assert!(record.handover());
    }

    #[test]
    fn a_follow_up_that_cannot_be_filed_stays_open_and_the_pull_request_waits() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![high("a.rs", 1), high("b.rs", 1)],
            &[],
        )
        .unwrap();
        merge(
            &mut record,
            'c',
            vec![high("c.rs", 1)],
            &[("R1-1", false), ("R1-2", false)],
        )
        .unwrap();
        assert!(record.handover());
        let mut asked = 0;
        let decided = record.apply(
            &Decisions::new(false, Vec::new(), vec![id("R1-1"), id("R1-2"), id("R2-1")]),
            |_| {
                asked += 1;
                Err(FileError::Unavailable("Issues are off".to_owned()))
            },
        );
        assert_eq!(asked, 1);
        let (unfiled, why) = decided.unfiled().unwrap();
        assert_eq!(unfiled, [id("R1-1"), id("R1-2"), id("R2-1")]);
        assert_eq!(why, "Issues are off");
        assert!(record.handover());
    }

    #[test]
    fn a_finding_that_cannot_be_filed_as_recorded_stays_open_and_the_others_are_filed() {
        let mut record = record();
        merge(
            &mut record,
            'b',
            vec![high("a.rs", 1), high("b.rs", 1)],
            &[],
        )
        .unwrap();
        let decided = record.apply(
            &Decisions::new(false, Vec::new(), vec![id("R1-1"), id("R1-2")]),
            |tracked| {
                if tracked.id() == id("R1-1") {
                    Err(FileError::Unfileable("it names no part".into()))
                } else {
                    Ok(Filed::new("#9".to_owned(), None))
                }
            },
        );
        assert_eq!(
            decided.unfileable(),
            [(id("R1-1"), "it names no part".to_owned())]
        );
        assert_eq!(standing(&record, "R1-1"), Standing::Open);
        assert_eq!(decided.filed()[0].0, id("R1-2"));
        assert_eq!(decided.unfiled(), None);
    }

    #[test]
    fn a_finding_that_could_expose_something_is_never_filed() {
        let mut record = record();
        let exposing =
            finding("a.rs", 1, Severity::Low, Scope::Change).reaching(Scope::Change, true);
        let another =
            finding("b.rs", 1, Severity::Low, Scope::Change).reaching(Scope::Change, true);
        merge(&mut record, 'b', vec![exposing], &[]).unwrap();
        merge(&mut record, 'c', vec![another], &[("R1-1", false)]).unwrap();
        assert!(record.handover());
        let follow_up = Decisions::new(false, Vec::new(), vec![id("R1-1")]);
        let decided = record.apply(&follow_up, |_| unreachable!("never filed"));
        assert!(decided.is_empty());
        assert_eq!(standing(&record, "R1-1"), Standing::Open);
        assert_eq!(
            record.next(&candidate('c'), None, Lane::L4, false),
            Next::Wait
        );
    }

    #[test]
    fn a_restored_record_keeps_its_rules() {
        let tracked = |text: &str, standing: Standing| {
            Tracked::restore(
                id(text),
                Wording::new(
                    Location::new("a.rs".to_owned(), None).unwrap(),
                    String::new(),
                    "x".to_owned(),
                    String::new(),
                )
                .unwrap(),
                Effect::new(true, false, true),
                standing,
                None,
            )
        };
        let saved = |round: u32, failing: u32, tracked: Vec<Tracked>| Saved {
            pull: NonZeroU32::new(7).unwrap(),
            round,
            head: oid('b'),
            base: "main".to_owned(),
            merge_base: oid('a'),
            lane: None,
            origin: Some(1),
            failing,
            cap: Cap::default(),
            limit: 3,
            handover: false,
            tracked,
        };
        assert!(
            Record::restore(saved(
                2,
                1,
                vec![tracked("R1-1", Standing::Fixed { round: 2 })]
            ))
            .is_ok()
        );
        assert_eq!(
            Record::restore(saved(0, 0, Vec::new())).unwrap_err(),
            RestoreError::NoRound
        );
        assert!(matches!(
            Record::restore(saved(1, 2, Vec::new())),
            Err(RestoreError::Failing { .. })
        ));
        assert_eq!(
            Record::restore(Saved {
                limit: 2,
                ..saved(1, 1, Vec::new())
            })
            .unwrap_err(),
            RestoreError::Limit { limit: 2, cap: 3 }
        );
        assert_eq!(
            Record::restore(saved(
                1,
                1,
                vec![
                    tracked("R1-1", Standing::Open),
                    tracked("R1-1", Standing::Open)
                ]
            ))
            .unwrap_err(),
            RestoreError::Twice(id("R1-1"))
        );
        // Raised after the record's round, settled after it, and settled before it was raised.
        for (round, text, standing) in [
            (1, "R2-1", Standing::Open),
            (2, "R1-1", Standing::Fixed { round: 3 }),
            (2, "R2-1", Standing::Waived { round: 1 }),
        ] {
            let restored = Record::restore(saved(round, 0, vec![tracked(text, standing.clone())]));
            assert!(
                matches!(restored, Err(RestoreError::Round { .. })),
                "{text} {standing}"
            );
        }
    }

    #[test]
    fn settled_findings_leave_a_large_record_first() {
        let record = handed_over();
        let smaller = record.without_settled(1);
        let ids: Vec<String> = smaller.tracked().iter().map(|t| t.id.to_string()).collect();
        assert_eq!(ids, ["R2-1", "R3-1"]);
    }

    #[test]
    fn a_settlement_waits_while_handed_over_and_otherwise_follows_the_findings() {
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let posted = |decisions| Posted::new(handed_over(), decisions, comment.clone());
        let waiting = Ledger::decided(posted(Decisions::default()), |_, _, _| {
            unreachable!("nothing is followed up")
        });
        let (pushed, same) = (candidate('e').with_since(since(&["a.rs"])), candidate('d'));
        let settlement = Settlement::new(Settled::Wait, &waiting, &pushed, true);
        assert_eq!(settlement.status(), Status::Failure);
        assert!(!settlement.posts());
        assert_eq!(
            settlement.description(str::to_owned),
            "Waiting for fixes after round 3: still to change R3-1 in c.rs"
        );
        let mut six = handed_over();
        fail_until(&mut six, 6);
        let decision = Ledger::kept(Posted::new(six, Decisions::default(), comment.clone()));
        assert_eq!(
            Settlement::new(Settled::Wait, &decision, &pushed, true).description(str::to_owned),
            "Waiting for a decision on 1 blocking finding after round 6"
        );
        let waived = Ledger::decided(
            posted(Decisions::new(false, vec![id("R3-1")], Vec::new())),
            |_, _, _| unreachable!("nothing is followed up"),
        );
        let recount = Settlement::new(Settled::Recount, &waived, &same, true);
        assert_eq!(recount.status(), Status::Success);
        assert!(recount.posts());
        assert_eq!(
            recount.description(str::to_owned),
            "Decisions applied: no blocking findings after round 3"
        );
        // Ticks that clear the last blocker never pass what no reviewer read: a head pushed
        // since, a retarget with nothing pushed, or a base branch that moved under the head.
        let retargeted = Candidate::new("release".to_owned(), oid('a'), oid('d'));
        let rebased_base = Candidate::new("main".to_owned(), oid('f'), oid('d'));
        for moved in [&pushed, &retargeted, &rebased_base] {
            let unread = Settlement::new(Settled::Recount, &waived, moved, true);
            assert_eq!(unread.status(), Status::Failure, "{moved:?}");
            assert_eq!(
                unread.description(str::to_owned),
                "Decisions applied after round 3: what changed since isn't reviewed yet, so run \
                 tj review again"
            );
        }
    }

    #[test]
    fn an_exposing_finding_is_never_recommended_for_a_follow_up() {
        let mut record = record();
        let exposing = finding("a.rs", 1, Severity::Low, Scope::Change)
            .reaching(Scope::Change, true)
            .following(None, Recommendation::new(Action::File, "later".to_owned()));
        merge(&mut record, 'b', vec![exposing], &[]).unwrap();
        let tracked = record.find(id("R1-1")).unwrap();
        assert_eq!(tracked.recommendation().unwrap().action(), Action::Fix);
    }
}
