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
use uuid::Uuid;

use super::{CHECKOUT, Pull, StrExt as _};
use crate::domain::{
    item::{
        Draft, Title,
        ports::{CheckError, Requests, Tracker},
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
    /// Nowhere, for this reason, such as a tracker selection TJ can't use. The review goes on
    /// and files nothing.
    Unavailable(String),
}

/// A review's findings outside the pull request's change, filed as items in a tracker
/// through TJ's item service, as `tj item create` files them. A finding this pull request's
/// reviews already filed, on the same file and rule, is linked to its open item instead.
pub struct Filing<'a, R> {
    pull: &'a Pull,
    target: Target,
    requests: RefCell<R>,
    interrupted: Arc<AtomicBool>,
    /// What this review filed, by marker.
    filed: RefCell<HashMap<String, Filed>>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(
        pull: &'a Pull,
        target: Target,
        requests: R,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pull,
            target,
            requests: RefCell::new(requests),
            interrupted,
            filed: RefCell::new(HashMap::new()),
        }
    }

    /// Check the tracker takes the items TJ files, which carry no fields, before the review
    /// starts. One whose rules refuse them, such as an Azure Boards project that declares
    /// fields, becomes [`Target::Unavailable`], so the review goes on and files nothing.
    ///
    /// # Errors
    ///
    /// The tracker couldn't check, such as for want of a credential, which you can fix before
    /// running the review again.
    pub fn check(&mut self) -> Result<(), CheckError> {
        let Target::Tracker(tracker) = &self.target else {
            return Ok(());
        };
        let rules = match Title::parse(&self.title(&"x".repeat(TITLE_ROOM + 1))) {
            Ok(title) => match Draft::new(title, "", [], None) {
                Ok(draft) => tracker.check(&draft),
                Err(error) => {
                    self.unavailable(&error);
                    return Ok(());
                }
            },
            Err(error) => {
                self.unavailable(&error);
                return Ok(());
            }
        };
        match rules {
            Err(
                error @ (CheckError::Missing { .. }
                | CheckError::Undeclared { .. }
                | CheckError::TitleLength { .. }
                | CheckError::Parent { .. }),
            ) => {
                self.unavailable(&error);
                Ok(())
            }
            other => other,
        }
    }

    /// Make the target unavailable because of `error`.
    fn unavailable(&mut self, error: &dyn std::error::Error) {
        self.target = Target::Unavailable(format!(
            "the tracker can't take the items TJ files: {}",
            error.to_string_full()
        ));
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
        let shown = |text: &str| unmarked(&self.pull.hidden.apply(text)).inline();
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
        let draft = self.draft(candidate, finding, marker)?;
        let Outcome { request, .. } = service::create(
            &mut *self.requests.borrow_mut(),
            tracker,
            draft,
            None,
            Utc::now,
        )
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
            Target::Unavailable(reason) => return Err(FileError::Unavailable(reason.clone())),
        };
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(None));
        }
        let marker = self.marker(finding);
        if let Some(filed) = self.filed.borrow().get(&marker) {
            return Ok(filed.clone());
        }
        let filed = self.item(tracker, candidate, finding, &marker);
        // A stop during the request ends the review as stopped, keeping what the request filed.
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted(filed.ok()));
        }
        let filed = filed?;
        self.filed.borrow_mut().insert(marker, filed.clone());
        Ok(filed)
    }
}

/// `text` with each `tjreview`, in any case, spelled `tj-review`, so reviewer text can't carry a
/// marker that would make another finding's search find its item.
fn unmarked(text: &str) -> String {
    // ASCII lower case keeps every byte where it was.
    let lower = text.to_ascii_lowercase();
    let mut spelled = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in lower.match_indices(MARK) {
        spelled.push_str(&text[from..at + 2]);
        spelled.push('-');
        from = at + 2;
    }
    spelled.push_str(&text[from..]);
    spelled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewer_text_carries_no_marker() {
        assert_eq!(
            unmarked("see TJReview0a and tjreviewtjreview, é"),
            "see TJ-Review0a and tj-reviewtj-review, é"
        );
        assert_eq!(unmarked("plain"), "plain");
    }
}
