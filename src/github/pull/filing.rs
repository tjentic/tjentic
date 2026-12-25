//! Filing a review's findings outside the pull request's change as tracker items, and the
//! tracked findings the maintainer ticks to file.

use std::{
    cell::{Cell, RefCell},
    fs::{File, TryLockError},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use chrono::{DateTime, Utc};
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{CHECKOUT, Pull, StrExt as _};
use crate::domain::{
    item::{
        Gap, Item, Kind as ItemKind, Placement, Progress, Request, Title,
        description::{Description, Details, DoneWhen, Problem},
        ports::{Requests, StoreError, Tracker},
        service::{CreateError, Outcome, Source},
    },
    part::{Needs, Parts},
    priority::Priority,
    review::{
        Candidate, Filed, Finding, Kind,
        ports::{Backlog, FileError},
        record::{Comment, Rating, Tracked},
    },
    tracker::Reference,
};
use crate::escape::{INERT_AT, StrExt as _};
use crate::excerpt::StrExt as _;
use crate::github::issues::Issues;

/// The most of a finding's summary an item's title holds, in characters.
const TITLE_ROOM: usize = 80;
/// The longest title every tracker TJ files in takes, in characters: Azure Boards' 255, one
/// less than GitHub's.
const TITLE_LIMIT: usize = 255;
/// The longest description every tracker TJ files in takes, in characters: GitHub's 65,536,
/// less than Azure Boards'.
const DESCRIPTION_LIMIT: usize = 65_536;
/// How often a review waiting for another's turn to file checks for a stop.
const LOCK_POLL: Duration = Duration::from_millis(100);
/// How each marker starts.
const MARK: &str = "tjreview";
/// Why [`Backlog::file`] never gets an empty group.
const GROUPED: &str = "a review groups the findings it files by subject, each group from its first";
/// The room a description keeps to say how many findings it left out.
const LEFT_OUT_ROOM: usize = 100;

/// The room the Details heading takes in a description.
const DETAILS_ROOM: usize = 20;

/// A finding to file names no part of the repository, which its work item needs.
#[derive(Debug, Error)]
#[error("the reviewer named no part of the repository for a finding TJ files")]
struct Unparted;

/// A ticked finding's record, written before work items had fields, doesn't say what it is.
#[derive(Debug, Error)]
#[error(
    "the review record doesn't say this finding's kind, severity and part, which its work item needs, and no later review adds them: file it with `tj item create`"
)]
struct Unrated;

/// Where a review files its findings outside the change.
pub enum Target {
    /// This tracker.
    Tracker(Box<dyn Tracker>),
    /// These GitHub issues, once GitHub says the repository has them turned on, or nowhere,
    /// saying so with `more`.
    Issues {
        /// The issues.
        issues: Issues,
        /// What the comment adds when Issues are off, such as why TJ files there.
        more: String,
    },
    /// Nowhere, such as where the tracker selection can't be used. The review goes on and
    /// files nothing.
    Unavailable {
        /// Why, in TJ's own words, which the comment shows.
        reason: String,
        /// The error behind it, which may name things on your machine, so it is shown only to
        /// you.
        detail: Option<String>,
    },
}

impl Target {
    /// Nowhere, for `reason`, which the comment shows, because of `error`, which only you see.
    pub fn unavailable(reason: impl Into<String>, error: Option<&dyn std::error::Error>) -> Self {
        Self::Unavailable {
            reason: reason.into(),
            detail: error.map(DisplayFullErrorExt::to_string_full),
        }
    }
}

/// A review's findings outside the pull request's change, filed as items in a tracker
/// through TJ's item service, as `tj item create` files them. A finding this pull request's
/// reviews already filed, on the same file and rule, is linked to its open item instead.
pub struct Filing<'a, R> {
    pull: &'a Pull,
    /// The parts the base branch lists, one of which each filed work item affects.
    parts: Parts,
    /// Checked when the review first files, so a review with nothing to file asks nothing of
    /// the tracker.
    target: RefCell<Target>,
    checked: Cell<bool>,
    /// Whether the review tried to file, so the terminal hears why it couldn't.
    tried: Cell<bool>,
    /// TJ's record of each item request, without which it files nothing.
    requests: Option<RefCell<R>>,
    /// The file each review on this machine locks while it searches for an item and files it,
    /// so two reviews of one pull request don't both file one.
    lock: PathBuf,
    /// When an item request is recorded.
    clock: fn() -> DateTime<Utc>,
    interrupted: Arc<AtomicBool>,
    /// Each error that stopped the filing, in full, for you alone, in the order it happened:
    /// the boxes ticked before the review, the findings outside the change and the boxes ticked
    /// late each file again after an earlier one stopped.
    stops: RefCell<Vec<String>>,
    /// What went wrong without stopping the filing, or what a filed item lacks, in full, for
    /// you alone, in the order it happened.
    notes: RefCell<Vec<String>>,
    /// Where each item this review filed or linked is.
    places: RefCell<Vec<String>>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(
        pull: &'a Pull,
        parts: Parts,
        target: Target,
        requests: Option<R>,
        lock: PathBuf,
        clock: fn() -> DateTime<Utc>,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pull,
            parts,
            target: RefCell::new(target),
            checked: Cell::new(false),
            tried: Cell::new(false),
            requests: requests.map(RefCell::new),
            lock,
            clock,
            interrupted,
            stops: RefCell::new(Vec::new()),
            notes: RefCell::new(Vec::new()),
            places: RefCell::new(Vec::new()),
        }
    }

    /// Where each item this review filed or linked is, for your terminal when the comment that
    /// names them can't be posted.
    pub fn places(&self) -> Vec<String> {
        self.places.borrow().clone()
    }

    /// What went wrong without stopping the filing, or what a filed item lacks, in full. Each
    /// may name things on your machine, so they are for your terminal, never the comment.
    pub fn notes(&self) -> Vec<String> {
        self.notes.borrow().clone()
    }

    /// Each error that stopped the filing, in full, when the review tried to file anything, or
    /// why the tracker is unavailable. They may name things on your machine, so they are for
    /// your terminal, never the comment.
    pub fn stops(&self) -> Vec<String> {
        if !self.tried.get() {
            return Vec::new();
        }
        let stops = self.stops.borrow().clone();
        if !stops.is_empty() {
            return stops;
        }
        match &*self.target.borrow() {
            Target::Unavailable {
                detail: Some(detail),
                ..
            } => vec![detail.clone()],
            Target::Unavailable { detail: None, .. }
            | Target::Tracker(_)
            | Target::Issues { .. } => Vec::new(),
        }
    }

    /// Check, once, that the tracker takes the items TJ files, a Bug for a defect and a Task for
    /// anything else, which carry none of the fields a project declares. One that
    /// refuses them, such as a repository with Issues turned off, an Azure Boards project that
    /// declares fields or one TJ has no credential for, becomes [`Target::Unavailable`], so the
    /// review files nothing.
    fn check(&self) {
        if self.checked.replace(true) {
            return;
        }
        let mut target = self.target.borrow_mut();
        *target = match std::mem::replace(&mut *target, Target::unavailable("", None)) {
            Target::Issues { issues, more } => {
                let repository = issues.repository().clone();
                match issues.turned_on() {
                    Ok(true) => Target::Tracker(Box::new(issues)),
                    Ok(false) => Target::unavailable(
                        format!("{repository} has Issues turned off{more}"),
                        None,
                    ),
                    Err(error) => Target::unavailable(
                        format!("GitHub didn't say whether {repository} has Issues turned on"),
                        Some(&error),
                    ),
                }
            }
            settled => settled,
        };
        let Target::Tracker(tracker) = &*target else {
            return;
        };
        let refusal: Option<Box<dyn std::error::Error + Send + Sync>> =
            [ItemKind::Bug, ItemKind::Task]
                .into_iter()
                .find_map(|kind| match self.sample(kind) {
                    Ok(item) => tracker
                        .check(&item, &Placement::default())
                        .err()
                        .map(Into::into),
                    Err(error) => Some(error),
                });
        if let Some(refusal) = refusal {
            *target = Target::unavailable(
                "the tracker can't take the items TJ files from this machine",
                Some(refusal.as_ref()),
            );
        }
    }

    /// A work item of `kind` as long as any TJ files, with every field, for the tracker to
    /// check.
    fn sample(&self, kind: ItemKind) -> Result<Item, Box<dyn std::error::Error + Send + Sync>> {
        let part = self.parts.names().into_iter().take(1).collect::<Vec<_>>();
        Ok(Item::new(
            Title::parse(
                &self
                    .pull
                    .title(&self.pull.outside(), &"x".repeat(TITLE_ROOM + 1)),
            )?,
            kind,
            Priority::P3,
            self.parts.affects(&part, false)?,
            Needs::none(),
            Description::new(Problem::new("x")?, DoneWhen::new(&["x"])?, None, None),
        ))
    }

    /// The word TJ writes into the item for `finding`, the same for each finding of this pull
    /// request with the same subject, so a later review finds the item and files no other.
    fn marker(&self, finding: &Finding) -> String {
        let (_, rule) = finding.subject();
        let file = self.path(finding);
        // The pull request as `owner/repo#N`: no reader sees the key.
        let subject = format!(
            "{}#{}\n{file}\n{rule}",
            self.pull.repository(),
            self.pull.reference().number()
        );
        format!(
            "{MARK}{}",
            Uuid::new_v5(&Uuid::NAMESPACE_URL, subject.as_bytes()).simple()
        )
    }

    /// `finding`'s file in the repository, as its marker and its work item name it.
    fn path(&self, finding: &Finding) -> String {
        // A reviewer may name the file by its path in the checkout, which differs each review,
        // or spell it as the brief shows it, so the key takes its path in the repository.
        let checkout: Vec<String> = self
            .pull
            .hidden
            .0
            .iter()
            .filter(|(_, shown)| *shown == CHECKOUT)
            .map(|(folder, _)| folder.clone())
            .chain([CHECKOUT.to_owned()])
            .collect();
        // A path outside the checkout keeps no local folder either.
        self.pull
            .hidden
            .apply(finding.location().relative(&checkout).file())
    }

    /// The work item for `findings`, which share a file and rule, naming the `earlier` item TJ
    /// filed for them, which its search no longer finds open: a Bug for a defect and a Task
    /// otherwise, P2 for a `MEDIUM` finding and P3 for a `LOW` one, affecting the parts the
    /// reviewer named and needing none. Its problem is the first finding's summary and
    /// consequence, and its details today's text with the marker. Reviewer text is shown as
    /// code, as in the comment, since the pull request can steer it and the item is filed as
    /// you.
    fn work_item(
        &self,
        candidate: &Candidate,
        findings: &[&Finding],
        marker: &str,
        earlier: Option<&str>,
    ) -> Result<Item, FileError> {
        let refused = FileError::Refused;
        let first = findings.first().expect(GROUPED);
        let title = Title::parse(&self.pull.title(&self.pull.outside(), first.summary()))
            .map_err(|error| refused(error.into()))?;
        let kind = if findings
            .iter()
            .any(|finding| finding.kind() == Kind::Defect)
        {
            ItemKind::Bug
        } else {
            ItemKind::Task
        };
        let priority = findings
            .iter()
            .filter_map(|finding| finding.severity().priority())
            .max()
            .expect("only findings that don't block are filed, and those are MEDIUM or LOW");
        let parts = findings
            .iter()
            .map(|finding| finding.part().map(|part| part.as_str().to_owned()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| refused(Box::new(Unparted)))?;
        let affects = self
            .parts
            .affects(&parts, false)
            .map_err(|error| refused(error.into()))?;
        let shown = |text: &str| self.pull.hidden.apply(text).cut(2_000).unmarked().inline();
        let mut problem = shown(first.summary());
        if !first.consequence().trim().is_empty() {
            problem = format!("{problem}\n\n{}", shown(first.consequence()));
        }
        if findings.len() > 1 {
            problem = format!(
                "{problem}\n\nThe details name {} more findings on this file and rule.",
                findings.len() - 1
            );
        }
        let problem = Problem::new(&problem).map_err(|error| refused(error.into()))?;
        let done_when = DoneWhen::new(&[format!(
            "A review no longer reports this at {}",
            self.path(first).visible().unmarked().inline()
        )])
        .map_err(|error| refused(error.into()))?;
        let bare = Description::new(problem, done_when, None, None);
        let earlier = earlier
            .map_or_default(|earlier| format!("TJ filed {earlier} for this before, which its search no longer finds open, so this item tracks it now.\n\n"));
        let lead = format!(
            "TJ's review of {} at {} found what follows outside the pull request's change: \
             each was there before, and the change doesn't worsen it.\n\n",
            self.pull.reference(),
            candidate.head().as_str(),
        );
        let close = format!(
            "Close it once the base branch no longer has what it describes.\n\n\
             {earlier}\
             TJ links a later review's finding of this pull request on the same file and rule \
             here instead of filing another: {marker}\n"
        );
        let room = DESCRIPTION_LIMIT.saturating_sub(
            bare.render().chars().count()
                + DETAILS_ROOM
                + lead.chars().count()
                + close.chars().count(),
        );
        let body = self.described(findings, room);
        let details = Details::new(&format!("{lead}{body}\n{close}"));
        Ok(Item::new(
            title,
            kind,
            priority,
            affects,
            Needs::none(),
            Description::new(
                bare.problem().clone(),
                bare.done_when().clone(),
                None,
                details,
            ),
        ))
    }

    /// `findings` described within `room` characters, each summary and consequence on one
    /// line of at most 2,000 characters, as in the comment: cut further only as far as `room`
    /// needs, the longest first, and only when even their places don't fit, as many as fit and
    /// how many more there are.
    fn described(&self, findings: &[&Finding], room: usize) -> String {
        let body = |findings: &[&Finding], cap: usize| -> String {
            findings
                .iter()
                .map(|finding| self.describe(finding, cap))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let fits = |findings: &[&Finding], cap: usize, room: usize| {
            body(findings, cap).chars().count() < room
        };
        if fits(findings, usize::MAX, room) {
            return body(findings, usize::MAX);
        }
        if fits(findings, 0, room) {
            // The largest cap that fits, so text a short finding doesn't use goes to the
            // longer ones.
            let (mut fitting, mut over) = (0, self.longest(findings));
            while over - fitting > 1 {
                let cap = fitting + (over - fitting) / 2;
                if fits(findings, cap, room) {
                    fitting = cap;
                } else {
                    over = cap;
                }
            }
            return body(findings, fitting);
        }
        let room = room.saturating_sub(LEFT_OUT_ROOM);
        let mut used = 0;
        let kept: Vec<String> = findings
            .iter()
            .map(|finding| self.describe(finding, 0))
            .take_while(|text| {
                used += text.chars().count() + 1;
                used <= room
            })
            .collect();
        format!(
            "{}\nTJ left out {} more of these findings, to keep within the tracker's limit.\n",
            kept.join("\n"),
            findings.len() - kept.len()
        )
    }

    /// The longest summary or consequence among `findings` once local folders are hidden, in
    /// characters.
    fn longest(&self, findings: &[&Finding]) -> usize {
        findings
            .iter()
            .flat_map(|finding| [finding.summary(), finding.consequence()])
            .map(|text| self.pull.hidden.apply(text).chars().count())
            .max()
            .unwrap_or_default()
    }

    /// `finding` as its item describes it, with its summary and consequence each cut to `cap`
    /// characters once local folders are hidden, so no cut leaves part of one.
    fn describe(&self, finding: &Finding, cap: usize) -> String {
        let shown =
            |text: &str, cap: usize| self.pull.hidden.apply(text).cut(cap).unmarked().inline();
        let convention = finding
            .convention()
            .map_or_default(|convention| format!(", convention {}", shown(convention, usize::MAX)));
        format!(
            "- Where: {}\n\
             - Rated: {}, {}{convention}\n\
             - Finding: {}\n\
             - Consequence: {}\n",
            self.pull
                .hidden
                .path(&finding.location().to_string())
                .unmarked()
                .inline(),
            finding.kind(),
            finding.severity(),
            shown(finding.summary(), cap),
            shown(finding.consequence(), cap),
        )
    }

    /// The item marked `marker`: the open one, or a new one that `draft` writes, given the
    /// earlier item TJ filed for it that is no longer open.
    fn item(
        &self,
        tracker: &dyn Tracker,
        marker: &str,
        draft: impl Fn(Option<&str>) -> Result<Item, FileError>,
    ) -> Result<Filed, FileError> {
        // Held until the item is filed; closing the file releases it.
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.lock)
            .map_err(|error| FileError::Refused(error.into()))?;
        // Waiting for another review's turn ends at a stop.
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {
                    if self.interrupted.load(Ordering::SeqCst) {
                        return Err(FileError::Interrupted(None));
                    }
                    thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::Error(error)) => return Err(FileError::Refused(error.into())),
            }
        }
        let filed = self.search_or_file(tracker, marker, draft);
        drop(lock);
        filed
    }

    /// Repeat the request that created `item`, if this machine's is still unfinished, as when
    /// an earlier review couldn't read the item back, so it is read back and finished now, and
    /// keep for your terminal what it lacks. The item is found, so the review names it
    /// whatever happens here: a failure is only kept for your terminal too.
    fn unfinished(&self, tracker: &dyn Tracker, item: &Reference) {
        let Some(requests) = self.requests.as_ref() else {
            return;
        };
        let mut recorded = requests.borrow_mut();
        let keep = |text: String| self.notes.borrow_mut().push(text);
        let request = match recorded.owner(item).and_then(|id| match id {
            Some(id) => recorded
                .request(id)
                .map(|request| request.map(|request| (id, request))),
            None => Ok(None),
        }) {
            Ok(Some((id, request))) if matches!(request.progress(), Progress::Created { .. }) => {
                (id, request)
            }
            Ok(_) => return,
            Err(error) => return keep(error.to_string_full()),
        };
        let (id, request) = request;
        let mut stoppable = Stoppable {
            requests: &mut *recorded,
            interrupted: &self.interrupted,
        };
        match request.item().clone().submit(
            &mut stoppable,
            tracker,
            &self.parts,
            request.placement().clone(),
            Some(id),
            self.clock,
        ) {
            Ok(outcome) => self.lacking(item, &outcome.lacks),
            Err(error) => keep(error.to_string_full()),
        }
    }

    /// Keep for your terminal what `item` lacks, its `gaps`, and how to add it.
    fn lacking(&self, item: &Reference, gaps: &[Gap]) {
        if gaps.is_empty() {
            return;
        }
        let gaps: Vec<String> = gaps.iter().map(ToString::to_string).collect();
        self.notes
            .borrow_mut()
            .push(format!("{item} lacks {}. {}", gaps.join(", "), Gap::ADVICE));
    }

    /// The open item marked `marker`, or a new one `draft` writes, while this review holds the
    /// lock.
    fn search_or_file(
        &self,
        tracker: &dyn Tracker,
        marker: &str,
        draft: impl Fn(Option<&str>) -> Result<Item, FileError>,
    ) -> Result<Filed, FileError> {
        let found = tracker
            .open_marked(marker)
            .map_err(|error| FileError::Refused(error.into()))?;
        if let Some(item) = found.first() {
            self.unfinished(tracker, item.reference());
            return Ok(Filed::new(
                item.reference().to_string(),
                item.url().map(str::to_owned),
            ));
        }
        let requests = self.requests.as_ref().ok_or_else(|| {
            FileError::Unavailable("TJ's state can't record what it files".to_owned())
        })?;
        let mut earlier = None;
        loop {
            // The search can take a while, and a stop must come before anything is created.
            if self.interrupted.load(Ordering::SeqCst) {
                return Err(FileError::Interrupted(None));
            }
            let item = draft(earlier.as_deref())?;
            let mut recorded = requests.borrow_mut();
            let mut stoppable = Stoppable {
                requests: &mut *recorded,
                interrupted: &self.interrupted,
            };
            let submitted = item.submit(
                &mut stoppable,
                tracker,
                &self.parts,
                Placement::default(),
                None,
                self.clock,
            );
            let Outcome {
                request,
                source,
                lacks,
            } = match submitted {
                Ok(outcome) => outcome,
                // The item exists, so the review names it; reading it back failed or was
                // stopped, which only the terminal hears, and a later review that finds it
                // repeats the request to finish it.
                Err(error @ CreateError::Finish { .. }) => {
                    let CreateError::Finish { item, .. } = &error else {
                        unreachable!("the arm matched a finish failure");
                    };
                    let filed = Filed::new(item.to_string(), None);
                    self.notes.borrow_mut().push(error.to_string_full());
                    return Ok(filed);
                }
                // Only the wait for another request stops for Ctrl-C; any other failure keeps
                // its cause for the terminal.
                Err(CreateError::Lock(_)) if self.interrupted.load(Ordering::SeqCst) => {
                    return Err(FileError::Interrupted(None));
                }
                Err(error) => return Err(FileError::Refused(error.into())),
            };
            let item = request
                .progress()
                .item()
                .expect("a request that finished holds its item");
            self.lacking(item.reference(), &lacks);
            // An item TJ recorded for this same draft that the search didn't find open is
            // closed, so TJ files another, naming it.
            if source == Source::Recorded {
                earlier = Some(
                    item.url()
                        .map_or_else(|| item.reference().to_string(), str::to_owned),
                );
                continue;
            }
            return Ok(Filed::new(
                item.reference().to_string(),
                item.url().map(str::to_owned),
            ));
        }
    }
}

impl<R: Requests> Filing<'_, R> {
    /// File in the checked tracker the item marked `marker`, which `draft` writes, keeping
    /// the error for your terminal and the item's place.
    fn filed(
        &self,
        marker: &str,
        draft: impl Fn(Option<&str>) -> Result<Item, FileError>,
    ) -> Result<Filed, FileError> {
        self.tried.set(true);
        // Before and after the check, which can take a while, so a stop asks the tracker
        // nothing more.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(None));
        }
        self.check();
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(None));
        }
        let target = self.target.borrow();
        let tracker = match &*target {
            Target::Tracker(tracker) => tracker.as_ref(),
            Target::Unavailable { reason, .. } => {
                return Err(FileError::Unavailable(reason.clone()));
            }
            Target::Issues { .. } => unreachable!("checking settles the target"),
        };
        // Only an unfileable finding lets the review file the rest, so any other error is the one
        // that stopped it.
        let filed = self.item(tracker, marker, draft).inspect_err(|error| {
            let text = error.to_string_full();
            if matches!(error, FileError::Unfileable(_)) {
                self.notes.borrow_mut().push(text);
            } else if !self.stops.borrow().contains(&text) {
                self.stops.borrow_mut().push(text);
            }
        });
        if let Ok(filed) = &filed {
            self.places.borrow_mut().push(filed.place().to_owned());
        }
        // A stop during the request stops the filing, keeping what the request filed.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(filed.ok()));
        }
        filed
    }

    /// The word TJ writes into the item for `tracked`: the pull request, `origin`, the comment
    /// that holds its record's first round, the finding's ID and its place and summary,
    /// whichever comment it was ticked in. A rerun after a failure, or a tick on a newer
    /// comment, links the item instead of filing another. IDs that restart after a lost record
    /// never match it, and neither does an ID a round after a fallback to an earlier record of
    /// the same chain gives another finding. Local folders are hidden first, as the comment
    /// hides them, so the finding a comment gives back has the marker it was filed with.
    fn ticked_marker(&self, tracked: &Tracked, origin: u64) -> String {
        let wording = tracked.wording();
        let subject = format!(
            "{}#{}\n{origin}\n{}\n{}\n{}",
            self.pull.repository(),
            self.pull.reference().number(),
            tracked.id(),
            self.pull.hidden.apply(&wording.location().to_string()),
            self.pull.hidden.apply(wording.summary()),
        );
        format!(
            "{MARK}{}",
            Uuid::new_v5(&Uuid::NAMESPACE_URL, subject.as_bytes()).simple()
        )
    }

    /// The item for `tracked`, which the maintainer ticked to file in `comment`, which TJ
    /// found outside the change and files again, or which can wait, naming the `earlier` item TJ filed for it,
    /// which its search no longer finds open.
    fn ticked_item(
        &self,
        tracked: &Tracked,
        comment: &Comment,
        marker: &str,
        earlier: Option<&str>,
    ) -> Result<Item, FileError> {
        let wording = tracked.wording();
        let rating = tracked
            .rating()
            .ok_or_else(|| FileError::Unfileable(Box::new(Unrated)))?;
        let lead = format!(
            "Review finding {} in {}: ",
            tracked.id(),
            self.pull.reference()
        );
        let title = Title::parse(&self.pull.title(&lead, wording.summary()))
            .map_err(|error| FileError::Refused(error.into()))?;
        let shown = |text: &str| {
            let mut kept: String = self
                .pull
                .hidden
                .apply(text)
                .chars()
                .take(super::ITEM_LIMIT)
                .collect();
            kept = kept.unmarked();
            kept.inline()
        };
        let recommendation = tracked
            .recommendation()
            .map_or_else(String::new, |recommendation| {
                format!(
                    "- Recommendation: {}, {}\n",
                    recommendation.action(),
                    shown(recommendation.reason())
                )
            });
        let earlier = earlier
            .map_or_else(String::new, |earlier| format!("TJ filed {earlier} for this before, which its search no longer finds open, so this item tracks it now.\n\n"));
        let why = if tracked.can_wait() {
            format!(
                "TJ's review of {} ({}) found {}, which doesn't block the merge, and recommends \
                 filing it, so it is fixed here rather than in the pull request.",
                self.pull.reference(),
                comment.url(),
                tracked.id()
            )
        } else if tracked.effect().in_change() {
            format!(
                "The maintainer ticked \"File {}\" on TJ's review of {} ({}), so this finding is \
                 fixed here rather than in the pull request.",
                tracked.id(),
                self.pull.reference(),
                comment.url()
            )
        } else {
            format!(
                "TJ's review of {} ({}) found {} outside the pull request's change, so it is \
                 fixed here.",
                self.pull.reference(),
                comment.url(),
                tracked.id()
            )
        };
        let details = format!(
            "{why}\n\n\
             - Where: {}\n\
             - Rated: {}\n\
             - Finding: {}\n\
             - Consequence: {}\n\
             {recommendation}\n\
             Close it once the code no longer has what it describes.\n\n\
             {earlier}\
             TJ links this finding here again instead of filing another: {marker}\n",
            self.pull
                .hidden
                .path(&wording.location().to_string())
                .unmarked()
                .inline(),
            shown(wording.label()),
            shown(wording.summary()),
            shown(wording.consequence()),
        );
        let file = self
            .pull
            .hidden
            .apply(wording.location().file())
            .visible()
            .unmarked()
            .inline();
        let problem: Vec<String> = [wording.summary(), wording.consequence()]
            .into_iter()
            .filter(|text| !text.trim().is_empty())
            .map(shown)
            .collect();
        self.rated_item(title, [rating], &problem, &file, &details)
    }

    /// A work item called `title` for findings rated as `ratings` say: a Bug if any is a
    /// defect, a Task otherwise; P1 for a blocking severity, which only a ticked finding files,
    /// P2 for `MEDIUM` and P3 for `LOW`, the highest of them; affecting every part they name;
    /// needing none. `problem` is the reviewer's text, shown as code, `file` where a review
    /// no longer reports it once done, and `details` the rest.
    fn rated_item<'r>(
        &self,
        title: Title,
        ratings: impl IntoIterator<Item = &'r Rating> + Clone,
        problem: &[String],
        file: &str,
        details: &str,
    ) -> Result<Item, FileError> {
        let refused = FileError::Unfileable;
        let kind = if ratings
            .clone()
            .into_iter()
            .any(|rating| rating.kind() == Kind::Defect)
        {
            ItemKind::Bug
        } else {
            ItemKind::Task
        };
        let priority = ratings
            .clone()
            .into_iter()
            .map(|rating| rating.severity().priority().unwrap_or(Priority::P1))
            .max()
            .expect("every work item TJ files is for at least one finding");
        let parts = ratings
            .into_iter()
            .map(|rating| rating.part().map(|part| part.as_str().to_owned()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| refused(Box::new(Unparted)))?;
        let affects = self
            .parts
            .affects(&parts, false)
            .map_err(|error| refused(error.into()))?;
        let problem = problem.join("\n\n");
        let problem = Problem::new(&problem).map_err(|error| refused(error.into()))?;
        let done_when = DoneWhen::new(&[format!("A review no longer reports this at {file}")])
            .map_err(|error| refused(error.into()))?;
        Ok(Item::new(
            title,
            kind,
            priority,
            affects,
            Needs::none(),
            Description::new(problem, done_when, None, Details::new(details)),
        ))
    }
}

impl<R: Requests> Backlog for Filing<'_, R> {
    fn subject(&self, finding: &Finding) -> String {
        self.marker(finding)
    }

    fn file(&self, candidate: &Candidate, findings: &[&Finding]) -> Result<Filed, FileError> {
        let first = findings.first().expect(GROUPED);
        let marker = self.marker(first);
        self.filed(&marker, |earlier| {
            self.work_item(candidate, findings, &marker, earlier)
        })
    }

    fn files(&self) -> bool {
        self.check();
        self.requests.is_some() && matches!(&*self.target.borrow(), Target::Tracker(_))
    }

    fn follow_up(
        &self,
        tracked: &Tracked,
        comment: &Comment,
        origin: u64,
    ) -> Result<Filed, FileError> {
        // Its own item, which describes it, wherever it is.
        let marker = self.ticked_marker(tracked, origin);
        self.filed(&marker, |earlier| {
            self.ticked_item(tracked, comment, &marker, earlier)
        })
    }
}

/// TJ's record of item requests, as a review files: waiting while another caller works on a
/// request, such as `tj item create`, ends at a stop.
struct Stoppable<'r, R> {
    requests: &'r mut R,
    interrupted: &'r AtomicBool,
}

/// A stop came while another caller worked on an item request.
#[derive(Debug, Error)]
#[error("stopped while another caller worked on an item request")]
struct Stopped;

impl<R: Requests> Requests for Stoppable<'_, R> {
    type Guard = R::Guard;

    fn exclusive(&self) -> Result<Self::Guard, StoreError> {
        loop {
            if self.interrupted.load(Ordering::SeqCst) {
                return Err(StoreError::new(Stopped));
            }
            if let Some(guard) = self.requests.try_exclusive()? {
                return Ok(guard);
            }
            thread::sleep(LOCK_POLL);
        }
    }

    fn try_exclusive(&self) -> Result<Option<Self::Guard>, StoreError> {
        self.requests.try_exclusive()
    }

    fn request(&mut self, id: TypedUuid<Request>) -> Result<Option<Request>, StoreError> {
        self.requests.request(id)
    }

    fn owner(&mut self, item: &Reference) -> Result<Option<TypedUuid<Request>>, StoreError> {
        self.requests.owner(item)
    }

    fn record(&mut self, request: &Request) -> Result<(), StoreError> {
        self.requests.record(request)
    }
}

/// Reviewer text in a filed item.
#[ext(StrExt)]
impl str {
    /// The text with each `tjreview`, in any case, spelled `tj-review`, so it can't carry a
    /// marker that would make another finding's search find its item.
    fn unmarked(&self) -> String {
        // ASCII lower case keeps every byte where it was.
        let lower = self.to_ascii_lowercase();
        let mut spelled = String::with_capacity(self.len());
        let mut from = 0;
        for (at, _) in lower.match_indices(MARK) {
            spelled.push_str(&self[from..at + 2]);
            spelled.push('-');
            from = at + 2;
        }
        spelled.push_str(&self[from..]);
        spelled
    }
}

impl Pull {
    /// How the title of an item for findings outside the change starts.
    fn outside(&self) -> String {
        format!("Review finding outside {}: ", self.reference())
    }

    /// The title of this pull request's item for a finding summarised as `summary`, after
    /// `lead`: on one line, without the local folders TJ hides, control characters or mentions, and cut short
    /// to fit [`TITLE_LIMIT`] after the pull request's address.
    fn title(&self, lead: &str, summary: &str) -> String {
        let summary = self
            .hidden
            .apply(summary)
            .one_line()
            .replace(char::is_control, "")
            .replace('@', INERT_AT.encode_utf8(&mut [0; 4]));
        // One character is kept for the ellipsis.
        let room = TITLE_ROOM.min(TITLE_LIMIT.saturating_sub(lead.chars().count() + 1));
        format!("{lead}{}", summary.cut(room))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::open;
    use std::{cell::Cell, fs, rc::Rc, time::Instant};

    use super::*;
    use crate::domain::{
        forge::Oid,
        item::{
            Created, Destination, Revision, Saved,
            ports::{
                CheckError, EditError, FindError, LinkError, ListError, Listed, MarkedError,
                ReadError, SendError,
            },
            tests::{holding, parts},
        },
        part,
        review::{
            Location, Scope, Severity,
            record::{Effect, FindingId, Standing, Wording},
        },
        tracker::Selection,
    };
    use crate::sqlite::Store;

    /// A tracker that records the description of each item it creates, and finds an item by
    /// its marker alone.
    struct Recording {
        destination: Destination,
        created: Rc<RefCell<Vec<Item>>>,
        /// A kind its check refuses, as a project without that type does.
        refused: Option<ItemKind>,
        /// How many reads fail before one succeeds.
        unreadable: Rc<Cell<usize>>,
        /// Whether its items read back without their labels, as after someone removed them.
        stripped: Rc<Cell<bool>>,
    }

    impl Recording {
        fn new(created: &Rc<RefCell<Vec<Item>>>) -> Self {
            Self {
                destination: Destination::new(
                    Selection::new("github", "github.com/o/r").unwrap(),
                    "o/r",
                ),
                created: Rc::clone(created),
                refused: None,
                unreadable: Rc::default(),
                stripped: Rc::default(),
            }
        }
    }

    impl Tracker for Recording {
        fn destination(&self) -> &Destination {
            &self.destination
        }

        fn check(&self, item: &Item, _: &Placement) -> Result<(), CheckError> {
            match self.refused {
                Some(kind) if kind == item.kind() => Err(CheckError::Kind {
                    tracker: "Recording",
                    kind,
                    offered: vec!["Bug".to_owned()],
                }),
                _ => Ok(()),
            }
        }

        fn create(&self, item: &Item, _: &Placement) -> Result<Created, SendError> {
            let mut created = self.created.borrow_mut();
            created.push(item.clone());
            Ok(Created::new(
                Reference::new("github", "github.com/o/r", &created.len().to_string()).unwrap(),
                None,
            ))
        }

        fn find(&self, _: &Item, _: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
            Ok(Vec::new())
        }

        fn read(&self, item: &Reference) -> Result<Saved, ReadError> {
            if self.unreadable.get() > 0 {
                self.unreadable.set(self.unreadable.get() - 1);
                return Err(ReadError::Unreachable {
                    tracker: "Recording",
                    item: item.clone(),
                    source: "offline".into(),
                });
            }
            let created = self.created.borrow();
            let at: usize = item.native_id().as_str().parse().unwrap();
            let mut saved = holding(&created[at - 1], Created::new(item.clone(), None));
            if self.stripped.get() {
                saved.labels.clear();
            }
            Ok(saved)
        }

        fn edit(
            &self,
            _: &Reference,
            _: &Item,
            _: &Parts,
            _: Option<Revision>,
        ) -> Result<(), EditError> {
            panic!("a work item read back as sent needs no edit")
        }

        /// Each item it created whose description holds `marker`, as GitHub's search finds it.
        fn open_marked(&self, marker: &str) -> Result<Vec<Created>, MarkedError> {
            Ok(self
                .created
                .borrow()
                .iter()
                .enumerate()
                .filter(|(_, item)| item.description().render().contains(marker))
                .map(|(index, _)| {
                    Created::new(
                        Reference::new("github", "github.com/o/r", &(index + 1).to_string())
                            .unwrap(),
                        None,
                    )
                })
                .collect())
        }

        fn open(&self) -> Result<Vec<Listed>, ListError> {
            unreachable!("no case here lists open items")
        }

        fn closed_since(&self, _: DateTime<Utc>) -> Result<Vec<Listed>, ListError> {
            unreachable!("no case here lists closed items")
        }

        fn link_parent(&self, _: &Reference, _: &Reference) -> Result<(), LinkError> {
            Ok(())
        }
    }

    /// What `pull`'s filing of `findings` describes, through the tracker.
    fn filed(pull: &Pull, findings: &[Finding]) -> Item {
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let findings: Vec<&Finding> = findings.iter().collect();
        filing.file(&candidate(), &findings).unwrap();
        created.borrow_mut().pop().unwrap()
    }

    fn candidate() -> Candidate {
        Candidate::new(
            "main".to_owned(),
            Oid::parse(&"a".repeat(40)).unwrap(),
            Oid::parse(&"b".repeat(40)).unwrap(),
        )
    }

    /// A tracker that finds no item and must never be asked to create one.
    struct Untouched(Destination);

    impl Tracker for Untouched {
        fn destination(&self) -> &Destination {
            &self.0
        }

        fn check(&self, _: &Item, _: &Placement) -> Result<(), CheckError> {
            Ok(())
        }

        fn create(&self, _: &Item, _: &Placement) -> Result<Created, SendError> {
            panic!("a stopped review created an item")
        }

        fn find(&self, _: &Item, _: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
            Ok(Vec::new())
        }

        fn read(&self, _: &Reference) -> Result<Saved, ReadError> {
            panic!("a stopped review read an item")
        }

        fn edit(
            &self,
            _: &Reference,
            _: &Item,
            _: &Parts,
            _: Option<Revision>,
        ) -> Result<(), EditError> {
            panic!("a stopped review edited an item")
        }

        fn open_marked(&self, _: &str) -> Result<Vec<Created>, MarkedError> {
            Ok(Vec::new())
        }

        fn open(&self) -> Result<Vec<Listed>, ListError> {
            unreachable!("no case here lists open items")
        }

        fn closed_since(&self, _: DateTime<Utc>) -> Result<Vec<Listed>, ListError> {
            unreachable!("no case here lists closed items")
        }

        fn link_parent(&self, _: &Reference, _: &Reference) -> Result<(), LinkError> {
            Ok(())
        }
    }

    fn review() -> part::Name {
        part::Name::parse("review").unwrap()
    }

    fn rated() -> Rating {
        Rating::new(Kind::Defect, Severity::Low, Some(review()))
    }

    #[test]
    fn a_ticked_finding_recorded_without_its_rating_is_not_filed() {
        let pull = pull("https://github.com/o/r/pull/7");
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let tracked = Tracked::restore(
            FindingId::parse("R1-1").unwrap(),
            Wording::new(
                Location::new("a.rs".to_owned(), Some(1)).unwrap(),
                "HIGH · defect".to_owned(),
                "Wrong.".to_owned(),
                "It breaks.".to_owned(),
            )
            .unwrap(),
            Effect::new(true, false, true),
            Standing::Open,
            None,
        );
        let comment = Comment::new(9, "https://github.com/o/r/pull/7#issuecomment-9".to_owned());
        assert!(matches!(
            filing.follow_up(&tracked, &comment, 1),
            Err(FileError::Unfileable(_))
        ));
        assert!(created.borrow().is_empty());
        // Rated, a blocking finding the maintainer ticked is filed at P1.
        let rated = tracked.rated(Some(Rating::new(
            Kind::Defect,
            Severity::High,
            Some(review()),
        )));
        filing.follow_up(&rated, &comment, 1).unwrap();
        assert_eq!(created.borrow()[0].priority(), Priority::P1);
        assert_eq!(created.borrow()[0].kind(), ItemKind::Bug);
    }

    fn finding(kind: Kind, severity: Severity) -> Finding {
        Finding::new(
            Location::new("./src/app.rs".to_owned(), Some(3)).unwrap(),
            kind,
            severity,
            None,
            "The cache never expires".to_owned(),
            "Stale pages are served".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Outside, false)
        .affecting(Some(review()))
    }

    #[test]
    fn a_filed_finding_becomes_a_work_item_with_every_field() {
        let pull = pull("https://github.com/o/r/pull/7");
        let defect = filed(&pull, &[finding(Kind::Defect, Severity::Medium)]);
        assert_eq!(defect.kind(), ItemKind::Bug);
        assert_eq!(defect.priority(), Priority::P2);
        assert_eq!(defect.affects().parts().len(), 1);
        assert!(!defect.affects().is_broken());
        assert!(defect.needs().parts().is_empty());
        let description = defect.description();
        assert_eq!(
            description.problem().as_str(),
            "` The cache never expires `\n\n` Stale pages are served `"
        );
        assert_eq!(
            description.done_when().lines(),
            ["A review no longer reports this at ` src/app.rs `"]
        );
        assert!(description.details().unwrap().as_str().contains("tjreview"));
        let preference = filed(&pull, &[finding(Kind::Preference, Severity::Low)]);
        assert_eq!(preference.kind(), ItemKind::Task);
        assert_eq!(preference.priority(), Priority::P3);
    }

    #[test]
    fn a_tracker_that_refuses_tasks_is_offered_nothing_to_file() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording {
                refused: Some(ItemKind::Task),
                ..Recording::new(&created)
            })),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        // Even a defect, filed as a Bug, isn't, since the standards finding after it would fail.
        let defect = finding(Kind::Defect, Severity::Low);
        assert!(matches!(
            filing.file(&candidate(), &[&defect]),
            Err(FileError::Unavailable(_))
        ));
        assert!(created.borrow().is_empty());
    }

    #[test]
    fn an_item_filed_but_not_read_back_is_finished_by_the_next_review_that_finds_it() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let unreadable = Rc::new(Cell::new(1));
        let stripped = Rc::new(Cell::new(false));
        let filing = || {
            pull.filing(
                parts(),
                Target::Tracker(Box::new(Recording {
                    unreadable: Rc::clone(&unreadable),
                    stripped: Rc::clone(&stripped),
                    ..Recording::new(&created)
                })),
                Some(Store::open(state.path()).unwrap()),
                state.path().join("review.lock"),
                Utc::now,
                Arc::new(AtomicBool::new(false)),
            )
        };
        let defect = finding(Kind::Defect, Severity::Low);
        let first = filing().file(&candidate(), &[&defect]).unwrap();
        let item = Reference::parse(first.place(), None).unwrap();
        let progress = || {
            let mut store = Store::open(state.path()).unwrap();
            let id = store.owner(&item).unwrap().unwrap();
            store.request(id).unwrap().unwrap().progress().clone()
        };
        assert!(matches!(progress(), Progress::Created { .. }));
        // Its labels are gone by the next review, which can't tell who removed them.
        stripped.set(true);

        let later = filing();
        let again = later.file(&candidate(), &[&defect]).unwrap();

        assert_eq!(again.place(), first.place());
        assert!(matches!(progress(), Progress::Complete { .. }));
        assert_eq!(created.borrow().len(), 1);
        let notes = later.notes();
        assert!(
            notes
                .iter()
                .any(|note| note.contains("lacks affects") && note.contains("tj item edit")),
            "{notes:?}"
        );
        // Nothing stopped the filing, so the terminal hears no such thing.
        assert_eq!(later.stops(), Vec::<String>::new());
    }

    /// A store that can't be read.
    struct Unreadable;

    impl Requests for Unreadable {
        type Guard = ();

        fn exclusive(&self) -> Result<(), StoreError> {
            Ok(())
        }

        fn try_exclusive(&self) -> Result<Option<()>, StoreError> {
            Ok(Some(()))
        }

        fn request(&mut self, _: TypedUuid<Request>) -> Result<Option<Request>, StoreError> {
            Err(StoreError("the disk is full".into()))
        }

        fn owner(&mut self, _: &Reference) -> Result<Option<TypedUuid<Request>>, StoreError> {
            Err(StoreError("the disk is full".into()))
        }

        fn record(&mut self, _: &Request) -> Result<(), StoreError> {
            Err(StoreError("the disk is full".into()))
        }
    }

    #[test]
    fn an_item_found_open_is_named_even_when_tjs_store_fails() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let defect = finding(Kind::Defect, Severity::Low);
        let first = pull
            .filing(
                parts(),
                Target::Tracker(Box::new(Recording::new(&created))),
                Some(Store::open(state.path()).unwrap()),
                state.path().join("review.lock"),
                Utc::now,
                Arc::new(AtomicBool::new(false)),
            )
            .file(&candidate(), &[&defect])
            .unwrap();
        let later = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Unreadable),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );

        let again = later.file(&candidate(), &[&defect]).unwrap();

        assert_eq!(again.place(), first.place());
        assert!(
            later
                .notes()
                .iter()
                .any(|note| note.contains("disk is full"))
        );
        assert_eq!(later.stops(), Vec::<String>::new());
        assert_eq!(created.borrow().len(), 1);
    }

    #[test]
    fn an_error_that_stops_the_filing_keeps_what_went_wrong_before_it() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let defect = finding(Kind::Defect, Severity::Low);
        pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        )
        .file(&candidate(), &[&defect])
        .unwrap();
        let later = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Unreadable),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let elsewhere = Finding::new(
            Location::new("./src/other.rs".to_owned(), Some(8)).unwrap(),
            Kind::Defect,
            Severity::Low,
            None,
            "The queue never drains".to_owned(),
            "Jobs pile up".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Outside, false)
        .affecting(Some(review()));

        // The first is found open, though its request can't be read; the second can't be
        // recorded, so nothing more is filed.
        later.file(&candidate(), &[&defect]).unwrap();
        let stopped = later.file(&candidate(), &[&elsewhere]);

        assert!(stopped.is_err());
        assert_eq!(created.borrow().len(), 1);
        assert_eq!(later.stops().len(), 1, "{:?}", later.stops());
        assert!(later.stops()[0].contains("disk is full"));
        assert_eq!(later.notes().len(), 1, "{:?}", later.notes());
        assert!(later.notes()[0].contains("disk is full"));
    }

    /// A store whose every call fails, each time for another reason.
    #[derive(Default)]
    struct Failing(Cell<usize>);

    impl Failing {
        fn fail(&self) -> StoreError {
            self.0.set(self.0.get() + 1);
            StoreError(format!("failure {}", self.0.get()).into())
        }
    }

    impl Requests for Failing {
        type Guard = ();

        fn exclusive(&self) -> Result<(), StoreError> {
            Ok(())
        }

        fn try_exclusive(&self) -> Result<Option<()>, StoreError> {
            Ok(Some(()))
        }

        fn request(&mut self, _: TypedUuid<Request>) -> Result<Option<Request>, StoreError> {
            Err(self.fail())
        }

        fn owner(&mut self, _: &Reference) -> Result<Option<TypedUuid<Request>>, StoreError> {
            Err(self.fail())
        }

        fn record(&mut self, _: &Request) -> Result<(), StoreError> {
            Err(self.fail())
        }
    }

    #[test]
    fn each_error_that_stops_a_phase_of_the_filing_is_kept() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Failing::default()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let elsewhere = |path: &str| {
            Finding::new(
                Location::new(path.to_owned(), Some(8)).unwrap(),
                Kind::Defect,
                Severity::Low,
                None,
                "The queue never drains".to_owned(),
                "Jobs pile up".to_owned(),
                None,
            )
            .unwrap()
            .reaching(Scope::Outside, false)
            .affecting(Some(review()))
        };

        // Two phases, such as the boxes ticked before the review and the findings outside the
        // change, each stop for their own reason.
        assert!(
            filing
                .file(&candidate(), &[&elsewhere("./src/a.rs")])
                .is_err()
        );
        assert!(
            filing
                .file(&candidate(), &[&elsewhere("./src/b.rs")])
                .is_err()
        );

        let stops = filing.stops();
        assert_eq!(stops.len(), 2, "{stops:?}");
        assert!(stops[0].contains("failure 1"), "{stops:?}");
        assert!(stops[1].contains("failure 2"), "{stops:?}");
        assert!(created.borrow().is_empty());
    }

    #[test]
    fn a_base_branch_without_parts_files_nothing() {
        let state = tempfile::tempdir().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            Parts::default(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let finding = finding(Kind::Defect, Severity::Low);
        assert!(matches!(
            filing.file(&candidate(), &[&finding]),
            Err(FileError::Unavailable(_))
        ));
        assert!(created.borrow().is_empty());
    }

    fn pull(address: &str) -> Pull {
        Pull::try_from(open(address)).unwrap()
    }

    #[test]
    fn a_title_names_the_pull_request_by_address_and_fits_every_tracker() {
        let short = {
            let pull = pull("https://github.com/o/r/pull/7");
            pull.title(&pull.outside(), "Short")
        };
        assert_eq!(
            short,
            "Review finding outside https://github.com/o/r/pull/7: Short"
        );

        // GitHub's longest owner and repository names, and the largest pull request number.
        let address = format!(
            "https://github.com/{}/{}/pull/{}",
            "o".repeat(39),
            "r".repeat(100),
            u32::MAX
        );
        let long = {
            let pull = pull(&address);
            pull.title(&pull.outside(), &"é".repeat(TITLE_ROOM + 1))
        };
        assert!(long.chars().count() <= TITLE_LIMIT, "{long}");
        assert!(
            long.starts_with(&format!("Review finding outside {address}: é")),
            "{long}"
        );
        assert!(long.ends_with('…'), "{long}");
    }

    #[test]
    fn a_finding_ticked_again_on_a_newer_comment_links_the_item_already_filed() {
        let pull = pull("https://github.com/o/r/pull/7");
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let tracked = Tracked::restore(
            FindingId::parse("R1-2").unwrap(),
            Wording::new(
                Location::new("a.rs".to_owned(), Some(1)).unwrap(),
                "LOW · defect".to_owned(),
                "Slow.".to_owned(),
                "It waits.".to_owned(),
            )
            .unwrap(),
            Effect::new(false, false, true),
            Standing::Open,
            None,
        )
        .rated(Some(rated()));
        let older = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());
        let newer = Comment::new(2, "https://github.com/o/r/pull/7#issuecomment-2".to_owned());

        let first = filing.follow_up(&tracked, &older, 1).unwrap();
        let second = filing.follow_up(&tracked, &newer, 1).unwrap();

        assert_eq!(created.borrow().len(), 1);
        assert_eq!(first.place(), second.place());
    }

    #[test]
    fn an_id_restarted_after_a_lost_record_never_links_the_older_records_item() {
        let pull = pull("https://github.com/o/r/pull/7");
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let tracked = Tracked::restore(
            FindingId::parse("R1-1").unwrap(),
            Wording::new(
                Location::new("a.rs".to_owned(), Some(1)).unwrap(),
                "HIGH · defect".to_owned(),
                "Wrong.".to_owned(),
                "It breaks.".to_owned(),
            )
            .unwrap(),
            Effect::new(true, false, true),
            Standing::Open,
            None,
        )
        .rated(Some(rated()));
        let comment = Comment::new(9, "https://github.com/o/r/pull/7#issuecomment-9".to_owned());

        let lost = filing.follow_up(&tracked, &comment, 1).unwrap();
        let restarted = filing.follow_up(&tracked, &comment, 9).unwrap();

        assert_eq!(created.borrow().len(), 2);
        assert_ne!(lost.place(), restarted.place());
    }

    #[test]
    fn an_id_reused_for_another_finding_after_a_fallback_never_links_the_older_item() {
        let pull = pull("https://github.com/o/r/pull/7");
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let tracked = |file: &str, summary: &str| {
            Tracked::restore(
                FindingId::parse("R2-1").unwrap(),
                Wording::new(
                    Location::new(file.to_owned(), Some(1)).unwrap(),
                    "HIGH · defect".to_owned(),
                    summary.to_owned(),
                    "It breaks.".to_owned(),
                )
                .unwrap(),
                Effect::new(true, false, true),
                Standing::Open,
                None,
            )
            .rated(Some(rated()))
        };
        let comment = Comment::new(9, "https://github.com/o/r/pull/7#issuecomment-9".to_owned());

        // The same chain's origin: the round after the fallback gives R2-1 to another finding.
        let old = filing
            .follow_up(&tracked("a.rs", "Wrong."), &comment, 1)
            .unwrap();
        let reused = filing
            .follow_up(&tracked("b.rs", "Leaks."), &comment, 1)
            .unwrap();
        let again = filing
            .follow_up(&tracked("a.rs", "Wrong."), &comment, 1)
            .unwrap();

        assert_eq!(created.borrow().len(), 2);
        assert_ne!(old.place(), reused.place());
        assert_eq!(old.place(), again.place());
    }

    #[test]
    fn a_finding_ticked_outside_the_change_gets_its_own_item_not_its_file_and_rule_s() {
        let pull = pull("https://github.com/o/r/pull/7");
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Recording::new(&created))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::new(AtomicBool::new(false)),
        );
        let outside = Finding::new(
            Location::new("a.rs".to_owned(), Some(1)).unwrap(),
            Kind::Standards,
            Severity::Low,
            Some("dev:comments".to_owned()),
            "Old.".to_owned(),
            "It misleads.".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Outside, false)
        .affecting(Some(review()));
        let first = filing.file(&candidate(), &[&outside]).unwrap();
        let tracked = Tracked::restore(
            FindingId::parse("R1-2").unwrap(),
            Wording::new(
                Location::new("a.rs".to_owned(), Some(9)).unwrap(),
                "LOW · standards · dev:comments".to_owned(),
                "Older.".to_owned(),
                "It misleads.".to_owned(),
            )
            .unwrap()
            .breaking(Some("dev:comments".to_owned())),
            Effect::new(false, false, false),
            Standing::Open,
            None,
        )
        .rated(Some(rated()));
        let comment = Comment::new(1, "https://github.com/o/r/pull/7#issuecomment-1".to_owned());

        let own = filing.follow_up(&tracked, &comment, 1).unwrap();

        assert_eq!(created.borrow().len(), 2);
        assert_ne!(own.place(), first.place());
        assert!(
            created.borrow()[1]
                .description()
                .render()
                .contains("Older.")
        );
    }

    #[test]
    fn reviewer_text_carries_no_marker() {
        assert_eq!(
            "see TJReview0a and tjreviewtjreview, é".unmarked(),
            "see TJ-Review0a and tj-reviewtj-review, é"
        );
        assert_eq!("plain".unmarked(), "plain");
    }

    #[test]
    fn a_large_group_is_described_within_the_tracker_s_limit() {
        let pull = pull("https://github.com/o/r/pull/7");
        let findings = |count: u32, short: u32| -> Vec<Finding> {
            (0..count)
                .map(|index| {
                    let long = if index < short { 1 } else { 3_000 };
                    Finding::new(
                        Location::new("app.rs".to_owned(), Some(index)).unwrap(),
                        Kind::Defect,
                        Severity::Low,
                        None,
                        format!("`a` {}", "é".repeat(long)),
                        "c`d`".repeat(long),
                        None,
                    )
                    .unwrap()
                    .reaching(Scope::Outside, false)
                    .affecting(Some(review()))
                })
                .collect()
        };

        for (count, short) in [(40, 0), (40, 20), (2_000, 0)] {
            let description = filed(&pull, &findings(count, short)).description().render();

            let size = description.chars().count();
            assert!(size <= DESCRIPTION_LIMIT, "{count}");
            assert!(description.trim_end().contains("tjreview"), "{count}");
            // Every code span the cut leaves is closed by its own fence.
            for line in description.lines() {
                let Some(text) = line
                    .strip_prefix("- Finding: ")
                    .or_else(|| line.strip_prefix("- Consequence: "))
                else {
                    continue;
                };
                let fence: String = text.chars().take_while(|&c| c == '`').collect();
                assert!(!fence.is_empty() && text.ends_with(&fence), "{line}");
            }
            if count == 40 {
                assert!(description.contains("app.rs:39"), "{description}");
                assert!(description.contains('…'));
                assert!(size > DESCRIPTION_LIMIT - 2_000, "{count} {short}: {size}");
            } else {
                assert!(description.contains("TJ left out "));
            }
        }
    }

    #[test]
    fn a_cut_keeps_local_folders_hidden() {
        let state = tempfile::tempdir().unwrap();
        // Longer than the share each of many findings gets, so a cut can land inside it.
        let home = state.path().join("a-long-folder-name-".repeat(6));
        fs::create_dir_all(&home).unwrap();
        let pull = pull("https://github.com/o/r/pull/7").hiding(&home, "~");
        let findings: Vec<Finding> = (0..300)
            .map(|index| {
                Finding::new(
                    Location::new("app.rs".to_owned(), Some(index)).unwrap(),
                    Kind::Defect,
                    Severity::Low,
                    None,
                    format!("{}/file {}", home.display(), "y".repeat(3_000)),
                    "c".to_owned(),
                    None,
                )
                .unwrap()
                .reaching(Scope::Outside, false)
                .affecting(Some(review()))
            })
            .collect();

        let description = filed(&pull, &findings).description().render();

        assert!(
            description.contains("- Finding: ` ~/file y"),
            "{description}"
        );
        assert!(description.contains('…'), "{description}");
        assert!(!description.contains("a-long-folder"), "{description}");
    }

    #[test]
    fn a_stop_ends_the_wait_for_another_item_request() {
        let state = tempfile::tempdir().unwrap();
        let other = Store::open(state.path()).unwrap();
        let held = other.exclusive().unwrap();
        let pull = pull("https://github.com/o/r/pull/7");
        let interrupted = Arc::new(AtomicBool::new(false));
        let filing = pull.filing(
            parts(),
            Target::Tracker(Box::new(Untouched(Destination::new(
                Selection::new("github", "github.com/o/r").unwrap(),
                "o/r",
            )))),
            Some(Store::open(state.path()).unwrap()),
            state.path().join("review.lock"),
            Utc::now,
            Arc::clone(&interrupted),
        );
        let candidate = candidate();
        let finding = Finding::new(
            Location::new("app.rs".to_owned(), None).unwrap(),
            Kind::Defect,
            Severity::Low,
            None,
            "x".to_owned(),
            "y".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Outside, false)
        .affecting(Some(review()));
        let started = Instant::now();

        let (filed, waited) = thread::scope(|scope| {
            scope.spawn(|| {
                // The stop comes while the review waits; the other caller lets go only much
                // later, so a wait that ignored the stop would go on to create the item.
                thread::sleep(Duration::from_millis(300));
                interrupted.store(true, Ordering::SeqCst);
                thread::sleep(Duration::from_secs(5));
                drop(held);
            });
            let filed = filing.file(&candidate, &[&finding]);
            (filed, started.elapsed())
        });

        assert!(
            matches!(filed, Err(FileError::Interrupted(None))),
            "{filed:?}"
        );
        assert!(waited < Duration::from_secs(4), "{waited:?}");
    }
}
