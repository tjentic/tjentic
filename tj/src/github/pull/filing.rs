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
use uuid::Uuid;

use super::{Pull, StrExt as _};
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

/// A review's findings outside the pull request's change, filed as items in a tracker
/// through TJ's item service, as `tj item create` files them. A finding this pull request's
/// reviews already filed, on the same file and rule, is linked to its open item instead.
pub struct Filing<'a, R> {
    pull: &'a Pull,
    tracker: Box<dyn Tracker>,
    requests: RefCell<R>,
    interrupted: Arc<AtomicBool>,
    /// What this review filed, by marker.
    filed: RefCell<HashMap<String, Filed>>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(
        pull: &'a Pull,
        tracker: Box<dyn Tracker>,
        requests: R,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pull,
            tracker,
            requests: RefCell::new(requests),
            interrupted,
            filed: RefCell::new(HashMap::new()),
        }
    }

    /// Whether the tracker takes the items TJ files, which carry no fields, so a tracker that
    /// can't is refused before the review starts.
    ///
    /// # Errors
    ///
    /// The tracker's refusal, such as an Azure Boards project that declares fields.
    pub fn check(&self) -> Result<(), FileError> {
        let refused = |error: Box<dyn std::error::Error + Send + Sync>| FileError::Refused(error);
        let title = Title::parse(&self.title("x".repeat(TITLE_ROOM + 1).as_str()))
            .map_err(|error| refused(error.into()))?;
        let draft = Draft::new(title, "", [], None).map_err(|error| refused(error.into()))?;
        self.tracker
            .check(&draft)
            .map_err(|error| refused(error.into()))
    }

    /// The pull request, as `owner/repo#N`.
    fn name(&self) -> String {
        format!("{}#{}", self.pull.repository, self.pull.number)
    }

    /// The word TJ writes into the item for `finding`, the same for each finding of this pull
    /// request with the same subject, so a later review finds the item and files no other.
    fn marker(&self, finding: &Finding) -> String {
        let subject = format!("{}\n{}", self.name(), finding.subject());
        format!(
            "tjreview{}",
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
        let shown = |text: &str| self.pull.hidden.apply(text).inline();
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
        candidate: &Candidate,
        finding: &Finding,
        marker: &str,
    ) -> Result<Filed, FileError> {
        let found = self
            .tracker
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
            self.tracker.as_ref(),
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
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(FileError::Interrupted);
        }
        let marker = self.marker(finding);
        if let Some(filed) = self.filed.borrow().get(&marker) {
            return Ok(filed.clone());
        }
        let filed = self.item(candidate, finding, &marker).map_err(|error| {
            // Ctrl-C also stops the `gh` or Azure request in flight.
            if self.interrupted.load(Ordering::SeqCst) {
                FileError::Interrupted
            } else {
                error
            }
        })?;
        self.filed.borrow_mut().insert(marker, filed.clone());
        Ok(filed)
    }
}
