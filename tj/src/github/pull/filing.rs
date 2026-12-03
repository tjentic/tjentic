//! Filing a review's findings outside the pull request's change as tracker items.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use uuid::Uuid;

use super::{CHECKOUT, Pull, StrExt as _};
use crate::domain::{
    item::{
        Draft, Title,
        ports::{Requests, Tracker},
        service::{self, Outcome},
    },
    review::{
        Candidate, Filed, Finding,
        ports::{Backlog, FileError},
    },
};
use crate::excerpt::StrExt as _;

/// The most of a finding's summary an item's title holds, in characters.
const TITLE_ROOM: usize = 80;
/// How each marker starts.
const MARK: &str = "tjreview";

/// Where a review files its findings outside the change.
pub enum Target {
    /// This tracker.
    Tracker(Box<dyn Tracker>),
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
    target: Target,
    /// TJ's record of each item request, without which it files nothing.
    requests: Option<RefCell<R>>,
    interrupted: Arc<AtomicBool>,
    /// What this review filed, by marker.
    filed: RefCell<HashMap<String, Filed>>,
    /// The error that stopped the filing, in full, for you alone.
    detail: RefCell<Option<String>>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(
        pull: &'a Pull,
        target: Target,
        requests: Option<R>,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pull,
            target,
            requests: requests.map(RefCell::new),
            interrupted,
            filed: RefCell::new(HashMap::new()),
            detail: RefCell::new(None),
        }
    }

    /// The error that stopped the filing, in full. It may name things on your machine, so it
    /// is for your terminal, never the comment.
    pub fn detail(&self) -> Option<String> {
        self.detail.borrow().clone().or_else(|| match &self.target {
            Target::Unavailable { detail, .. } => detail.clone(),
            Target::Tracker(_) => None,
        })
    }

    /// Check, before the review starts, that the tracker takes the items TJ files, which carry
    /// no fields. One that refuses them, such as an Azure Boards project that declares fields or
    /// one TJ has no credential for, becomes [`Target::Unavailable`], so the review goes on and
    /// files nothing.
    pub fn check(&mut self) {
        let Target::Tracker(tracker) = &self.target else {
            return;
        };
        let refusal: Option<Box<dyn std::error::Error + Send + Sync>> =
            match Title::parse(&self.title(&"x".repeat(TITLE_ROOM + 1))) {
                Ok(title) => match Draft::new(title, "", [], None) {
                    Ok(draft) => tracker.check(&draft).err().map(Into::into),
                    Err(error) => Some(error.into()),
                },
                Err(error) => Some(error.into()),
            };
        if let Some(refusal) = refusal {
            self.target = Target::unavailable(
                "the tracker can't take the items TJ files from this machine",
                Some(refusal.as_ref()),
            );
        }
    }

    /// The pull request, as `owner/repo#N`.
    fn name(&self) -> String {
        format!("{}#{}", self.pull.repository, self.pull.number)
    }

    /// The word TJ writes into the item for `finding`, the same for each finding of this pull
    /// request with the same subject, so a later review finds the item and files no other.
    fn marker(&self, finding: &Finding) -> String {
        let (file, rule) = finding.subject();
        // A reviewer may name the file by its path in the checkout, which differs each review.
        let file = self.pull.hidden.apply(file).replace('\\', "/");
        let file = file
            .strip_prefix(CHECKOUT)
            .and_then(|path| path.strip_prefix('/'))
            .unwrap_or(&file);
        let file = file.trim_start_matches("./");
        let subject = format!("{}\n{file}\n{rule}", self.name());
        format!(
            "{MARK}{}",
            Uuid::new_v5(&Uuid::NAMESPACE_URL, subject.as_bytes()).simple()
        )
    }

    /// The title of the item for a finding summarised as `summary`: on one line, without the
    /// local folders TJ hides, control characters or mentions, and cut short.
    fn title(&self, summary: &str) -> String {
        let summary: String = self
            .pull
            .hidden
            .apply(summary)
            .one_line()
            .chars()
            .filter(|character| !character.is_control())
            .map(|character| {
                if character == '@' {
                    '\u{ff20}'
                } else {
                    character
                }
            })
            .collect();
        let mut short: String = summary.chars().take(TITLE_ROOM).collect();
        if short.len() < summary.len() {
            short.push('…');
        }
        format!("Review finding outside {}: {short}", self.name())
    }

    /// The item for `finding`. Reviewer text is shown as code, as in the comment, since the
    /// pull request can steer it and the item is filed as you.
    fn draft(
        &self,
        candidate: &Candidate,
        finding: &Finding,
        marker: &str,
    ) -> Result<Draft, FileError> {
        let title = Title::parse(&self.title(finding.summary()))
            .map_err(|error| FileError::Refused(error.into()))?;
        let shown = |text: &str| self.pull.hidden.apply(text).unmarked().inline();
        let convention = finding
            .convention()
            .map(|convention| format!(", convention {}", shown(convention)))
            .unwrap_or_default();
        let description = format!(
            "TJ's review of {} at {} found this outside the pull request's change: it was \
             there before, and the change doesn't worsen it.\n\n\
             - Where: {}\n\
             - Rated: {}, {}{convention}\n\
             - Finding: {}\n\
             - Consequence: {}\n\n\
             TJ links a later review's finding of this pull request on the same file and rule \
             here instead of filing another: {marker}\n",
            self.name(),
            candidate.head().as_str(),
            shown(&finding.location().to_string()),
            finding.kind(),
            finding.severity(),
            shown(finding.summary()),
            shown(finding.consequence()),
        );
        Draft::new(title, &description, [], None).map_err(|error| FileError::Refused(error.into()))
    }

    /// The item for `finding`: the open one marked `marker`, or a new one.
    fn item(
        &self,
        tracker: &dyn Tracker,
        candidate: &Candidate,
        finding: &Finding,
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
        // The search can take a while, and a stop must come before anything is created.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(None));
        }
        let draft = self.draft(candidate, finding, marker)?;
        let requests = self.requests.as_ref().ok_or_else(|| {
            FileError::Unavailable("TJ's state can't record what it files".to_owned())
        })?;
        let Outcome { request, .. } =
            service::create(&mut *requests.borrow_mut(), tracker, draft, None, Utc::now)
                .map_err(|error| FileError::Refused(error.into()))?;
        let item = request
            .progress()
            .item()
            .ok_or_else(|| FileError::Refused("the tracker returned no item".into()))?;
        Ok(Filed::new(
            item.reference().to_string(),
            item.url().map(str::to_owned),
        ))
    }
}

impl<R: Requests> Backlog for Filing<'_, R> {
    fn file(&self, candidate: &Candidate, finding: &Finding) -> Result<Filed, FileError> {
        let tracker = match &self.target {
            Target::Tracker(tracker) => tracker.as_ref(),
            Target::Unavailable { reason, .. } => {
                return Err(FileError::Unavailable(reason.clone()));
            }
        };
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(None));
        }
        let marker = self.marker(finding);
        if let Some(filed) = self.filed.borrow().get(&marker) {
            return Ok(filed.clone());
        }
        let filed = self.item(tracker, candidate, finding, &marker);
        // A stop during the request stops the filing, keeping what the request filed.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(filed.ok()));
        }
        let filed = filed.inspect_err(|error| {
            *self.detail.borrow_mut() = Some(error.to_string_full());
        })?;
        self.filed.borrow_mut().insert(marker, filed.clone());
        Ok(filed)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewer_text_carries_no_marker() {
        assert_eq!(
            "see TJReview0a and tjreviewtjreview, é".unmarked(),
            "see TJ-Review0a and tj-reviewtj-review, é"
        );
        assert_eq!("plain".unmarked(), "plain");
    }
}
