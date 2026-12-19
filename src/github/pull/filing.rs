//! Filing a review's findings outside the pull request's change as tracker items.

use std::{
    cell::{Cell, RefCell},
    fs::{self, File, TryLockError},
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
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
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

use super::{CHECKOUT, Pull, StrExt as _};
use crate::domain::{
    item::{
        Draft, Request, Title,
        ports::{Requests, StoreError, Tracker},
        service::{self, CreateError, Outcome, Source},
    },
    review::{
        Candidate, Filed, Finding,
        ports::{Backlog, FileError},
    },
    tracker::Reference,
};
use crate::escape::INERT_AT;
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
    /// Checked when the review first files, so a review with nothing to file asks nothing of
    /// the tracker.
    target: RefCell<Target>,
    checked: Cell<bool>,
    /// TJ's record of each item request, without which it files nothing.
    requests: Option<RefCell<R>>,
    /// The file each review on this machine locks while it searches for an item and files it,
    /// so two reviews of one pull request don't both file one.
    lock: PathBuf,
    /// When an item request is recorded.
    clock: fn() -> DateTime<Utc>,
    interrupted: Arc<AtomicBool>,
    /// The error that stopped the filing, in full, for you alone.
    detail: RefCell<Option<String>>,
    /// Where each item this review filed or linked is.
    places: RefCell<Vec<String>>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(
        pull: &'a Pull,
        target: Target,
        requests: Option<R>,
        lock: PathBuf,
        clock: fn() -> DateTime<Utc>,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pull,
            target: RefCell::new(target),
            checked: Cell::new(false),
            requests: requests.map(RefCell::new),
            lock,
            clock,
            interrupted,
            detail: RefCell::new(None),
            places: RefCell::new(Vec::new()),
        }
    }

    /// Where each item this review filed or linked is, for your terminal when the comment that
    /// names them can't be posted.
    pub fn places(&self) -> Vec<String> {
        self.places.borrow().clone()
    }

    /// The error that stopped the filing, in full, when the review filed anything. It may name
    /// things on your machine, so it is for your terminal, never the comment.
    pub fn detail(&self) -> Option<String> {
        if !self.checked.get() {
            return None;
        }
        self.detail
            .borrow()
            .clone()
            .or_else(|| match &*self.target.borrow() {
                Target::Unavailable { detail, .. } => detail.clone(),
                Target::Tracker(_) | Target::Issues { .. } => None,
            })
    }

    /// Check, once, that the tracker takes the items TJ files, which carry no fields. One that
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
            match Title::parse(&self.pull.title(&"x".repeat(TITLE_ROOM + 1))) {
                Ok(title) => match Draft::new(title, "", [], None) {
                    Ok(draft) => tracker.check(&draft).err().map(Into::into),
                    Err(error) => Some(error.into()),
                },
                Err(error) => Some(error.into()),
            };
        if let Some(refusal) = refusal {
            *target = Target::unavailable(
                "the tracker can't take the items TJ files from this machine",
                Some(refusal.as_ref()),
            );
        }
    }

    /// The word TJ writes into the item for `finding`, the same for each finding of this pull
    /// request with the same subject, so a later review finds the item and files no other. Anyone
    /// could check a guess at what it hashes, so `key`, a secret of this machine's, goes in too
    /// where the finding's convention is withheld.
    fn marker(&self, finding: &Finding, key: &Uuid) -> String {
        let (file, rule) = finding.subject();
        // A reviewer may name the file by its path in the checkout, which differs each review.
        // The brief shows each `@` as `INERT_AT`, so a reviewer may spell the file either way.
        let file = self
            .pull
            .hidden
            .apply(file)
            .replace('\\', "/")
            .replace(INERT_AT, "@");
        let file = file
            .strip_prefix(CHECKOUT)
            .and_then(|path| path.strip_prefix('/'))
            .unwrap_or(&file);
        let file = file.trim_start_matches("./");
        // The pull request as `owner/repo#N`: no reader sees the key.
        let subject = format!(
            "{}#{}\n{file}\n{rule}",
            self.pull.repository(),
            self.pull.reference().number()
        );
        format!("{MARK}{}", Uuid::new_v5(key, subject.as_bytes()).simple())
    }

    /// What `finding`'s marker is hashed with.
    fn key(&self, finding: &Finding) -> Result<Uuid, FileError> {
        if !finding.is_withheld() {
            return Ok(Uuid::NAMESPACE_URL);
        }
        self.lock
            .with_extension("key")
            .secret()
            .map_err(|error| FileError::Refused(error.into()))
    }

    /// The item for `findings`, which share a file and rule, naming the `earlier` item TJ filed
    /// for them, which its search no longer finds open. Reviewer text is shown as code, as in the comment, since the pull
    /// request can steer it and the item is filed as you.
    fn draft(
        &self,
        candidate: &Candidate,
        findings: &[&Finding],
        marker: &str,
        earlier: Option<&str>,
    ) -> Result<Draft, FileError> {
        let first = findings.first().expect(GROUPED);
        let title = Title::parse(&self.pull.title(first.summary()))
            .map_err(|error| FileError::Refused(error.into()))?;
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
        let room = DESCRIPTION_LIMIT.saturating_sub(lead.chars().count() + close.chars().count());
        let body = self.described(findings, room);
        let description = format!("{lead}{body}\n{close}");
        Draft::new(title, &description, [], None).map_err(|error| FileError::Refused(error.into()))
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

    /// The item for `findings`: the open one marked `marker`, or a new one.
    fn item(
        &self,
        tracker: &dyn Tracker,
        candidate: &Candidate,
        findings: &[&Finding],
        marker: &str,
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
        let filed = self.search_or_file(tracker, candidate, findings, marker);
        drop(lock);
        filed
    }

    /// The open item marked `marker`, or a new one for `findings`, while this review holds the
    /// lock.
    fn search_or_file(
        &self,
        tracker: &dyn Tracker,
        candidate: &Candidate,
        findings: &[&Finding],
        marker: &str,
    ) -> Result<Filed, FileError> {
        let found = tracker
            .open_marked(marker)
            .map_err(|error| FileError::Refused(error.into()))?;
        if let Some(item) = found.first() {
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
            let draft = self.draft(candidate, findings, marker, earlier.as_deref())?;
            let mut recorded = requests.borrow_mut();
            let mut stoppable = Stoppable {
                requests: &mut *recorded,
                interrupted: &self.interrupted,
            };
            let Outcome { request, source } =
                service::create(&mut stoppable, tracker, draft, None, self.clock).map_err(
                    |error| match error {
                        // Only the wait for another request stops for Ctrl-C; any other
                        // failure keeps its cause for the terminal.
                        CreateError::Lock(_) if self.interrupted.load(Ordering::SeqCst) => {
                            FileError::Interrupted(None)
                        }
                        error => FileError::Refused(error.into()),
                    },
                )?;
            let item = request
                .progress()
                .item()
                .expect("a request that finished holds its item");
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

#[ext(PathExt)]
impl Path {
    /// The secret this file keeps, made the first time it is asked for, readable only by you.
    fn secret(&self) -> io::Result<Uuid> {
        let text = match fs::read_to_string(self) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let folder = self.parent().unwrap_or(Path::new("."));
                let mut file = NamedTempFile::new_in(folder)?;
                write!(file, "{}", Uuid::new_v4())?;
                // Another review may have made it since, and then its secret is the one.
                match file.persist_noclobber(self) {
                    Err(error) if error.error.kind() != ErrorKind::AlreadyExists => {
                        return Err(error.error);
                    }
                    _ => fs::read_to_string(self)?,
                }
            }
            read => read?,
        };
        Uuid::parse_str(text.trim()).map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
    }
}

impl<R: Requests> Backlog for Filing<'_, R> {
    fn subject(&self, finding: &Finding) -> String {
        // Only compared within this review, so it needs no secret.
        self.marker(finding, &Uuid::NAMESPACE_URL)
    }

    fn file(&self, candidate: &Candidate, findings: &[&Finding]) -> Result<Filed, FileError> {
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
        let first = findings.first().expect(GROUPED);
        let filed = self
            .key(first)
            .and_then(|key| self.item(tracker, candidate, findings, &self.marker(first, &key)))
            .inspect_err(|error| {
                *self.detail.borrow_mut() = Some(error.to_string_full());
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
    /// The title of this pull request's item for a finding summarised as `summary`: on one
    /// line, without the local folders TJ hides, control characters or mentions, and cut short
    /// to fit [`TITLE_LIMIT`] after the pull request's address.
    fn title(&self, summary: &str) -> String {
        let summary = self
            .hidden
            .apply(summary)
            .one_line()
            .replace(char::is_control, "")
            .replace('@', INERT_AT.encode_utf8(&mut [0; 4]));
        let lead = format!("Review finding outside {}: ", self.reference());
        // One character is kept for the ellipsis.
        let room = TITLE_ROOM.min(TITLE_LIMIT.saturating_sub(lead.chars().count() + 1));
        format!("{lead}{}", summary.cut(room))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::open;
    use std::{fs, rc::Rc, time::Instant};

    use super::*;
    use crate::domain::{
        forge::Oid,
        item::{
            Created, Destination,
            ports::{CheckError, FindError, LinkError, MarkedError, SendError},
        },
        review::{Kind, Location, Scope, Severity},
        tracker::Selection,
    };
    use crate::sqlite::Store;

    /// A tracker that finds no item and records the description of each it creates.
    struct Recording {
        destination: Destination,
        created: Rc<RefCell<Vec<String>>>,
    }

    impl Recording {
        fn new(created: &Rc<RefCell<Vec<String>>>) -> Self {
            Self {
                destination: Destination::new(
                    Selection::new("github", "github.com/o/r").unwrap(),
                    "o/r",
                ),
                created: Rc::clone(created),
            }
        }
    }

    impl Tracker for Recording {
        fn destination(&self) -> &Destination {
            &self.destination
        }

        fn check(&self, _: &Draft) -> Result<(), CheckError> {
            Ok(())
        }

        fn create(&self, draft: &Draft) -> Result<Created, SendError> {
            let mut created = self.created.borrow_mut();
            created.push(draft.description().to_owned());
            Ok(Created::new(
                Reference::new("github", "github.com/o/r", &created.len().to_string()).unwrap(),
                None,
            ))
        }

        fn find(&self, _: &Draft, _: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
            Ok(Vec::new())
        }

        fn open_marked(&self, _: &str) -> Result<Vec<Created>, MarkedError> {
            Ok(Vec::new())
        }

        fn link_parent(&self, _: &Reference, _: &Reference) -> Result<(), LinkError> {
            Ok(())
        }
    }

    /// What `pull`'s filing of `findings` describes, through the tracker.
    fn filed(pull: &Pull, findings: &[Finding]) -> String {
        let state = tempfile::tempdir().unwrap();
        let created = Rc::new(RefCell::new(Vec::new()));
        let filing = pull.filing(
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

    #[test]
    fn a_secret_is_made_once_and_differs_between_machines() {
        let [here, there] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let first = here.path().join("review.key").secret().unwrap();

        assert_eq!(here.path().join("review.key").secret().unwrap(), first);
        assert_ne!(there.path().join("review.key").secret().unwrap(), first);
    }

    fn candidate() -> Candidate {
        Candidate::new(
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

        fn check(&self, _: &Draft) -> Result<(), CheckError> {
            Ok(())
        }

        fn create(&self, _: &Draft) -> Result<Created, SendError> {
            panic!("a stopped review created an item")
        }

        fn find(&self, _: &Draft, _: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
            Ok(Vec::new())
        }

        fn open_marked(&self, _: &str) -> Result<Vec<Created>, MarkedError> {
            Ok(Vec::new())
        }

        fn link_parent(&self, _: &Reference, _: &Reference) -> Result<(), LinkError> {
            Ok(())
        }
    }

    fn pull(address: &str) -> Pull {
        Pull::try_from(open(address)).unwrap()
    }

    #[test]
    fn a_title_names_the_pull_request_by_address_and_fits_every_tracker() {
        let short = pull("https://github.com/o/r/pull/7").title("Short");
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
        let long = pull(&address).title(&"é".repeat(TITLE_ROOM + 1));
        assert!(long.chars().count() <= TITLE_LIMIT, "{long}");
        assert!(
            long.starts_with(&format!("Review finding outside {address}: é")),
            "{long}"
        );
        assert!(long.ends_with('…'), "{long}");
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
                })
                .collect()
        };

        for (count, short) in [(40, 0), (40, 20), (2_000, 0)] {
            let description = filed(&pull, &findings(count, short));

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
            })
            .collect();

        let description = filed(&pull, &findings);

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
        .reaching(Scope::Outside, false);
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
