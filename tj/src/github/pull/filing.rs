//! Filing a review's findings outside the pull request's change as tracker items.

use std::cell::RefCell;

use chrono::Utc;
use display_full_error::DisplayFullErrorExt;

use super::{Pull, comment::StrExt as _};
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

/// A review's findings outside the pull request's change, filed as items in a tracker
/// through TJ's item service, as `tj item create` files them.
pub struct Filing<'a, R> {
    pull: &'a Pull,
    tracker: Box<dyn Tracker>,
    requests: RefCell<R>,
}

impl<'a, R: Requests> Filing<'a, R> {
    pub(super) fn new(pull: &'a Pull, tracker: Box<dyn Tracker>, requests: R) -> Self {
        Self {
            pull,
            tracker,
            requests: RefCell::new(requests),
        }
    }

    /// The item for `finding`. Reviewer text is shown as code, as in the comment, since the
    /// pull request can steer it and the item is filed as you.
    fn draft(&self, candidate: &Candidate, finding: &Finding) -> Result<Draft, FileError> {
        let pull = format!("{}#{}", self.pull.repository, self.pull.number);
        let summary = finding.summary().one_line().replace('@', "\u{ff20}");
        let mut short: String = summary.chars().take(80).collect();
        if short.len() < summary.len() {
            short.push('…');
        }
        let title = Title::parse(&format!("Review finding outside {pull}: {short}"))
            .map_err(|error| FileError(error.into()))?;
        let shown = |text: &str| self.pull.hidden.apply(text).inline();
        let convention = finding
            .convention()
            .map(|convention| format!(", convention {}", shown(convention)))
            .unwrap_or_default();
        let description = format!(
            "TJ's review of {pull} at {} found this outside the pull request's change: it was \
             there before, and the change doesn't worsen it.\n\n\
             - Where: {}\n\
             - Rated: {}, {}{convention}\n\
             - Finding: {}\n\
             - Consequence: {}\n",
            candidate.head().as_str(),
            shown(&finding.location().to_string()),
            finding.kind(),
            finding.severity(),
            shown(finding.summary()),
            shown(finding.consequence()),
        );
        Draft::new(title, &description, [], None).map_err(|error| FileError(error.into()))
    }
}

impl<R: Requests> Backlog for Filing<'_, R> {
    fn file(&self, candidate: &Candidate, finding: &Finding) -> Result<Filed, FileError> {
        let draft = self.draft(candidate, finding)?;
        let Outcome { request, .. } = service::create(
            &mut *self.requests.borrow_mut(),
            self.tracker.as_ref(),
            draft,
            None,
            Utc::now,
        )
        .map_err(|error| FileError(error.to_string_full().into()))?;
        let item = request
            .progress()
            .item()
            .ok_or_else(|| FileError("the tracker returned no item".into()))?;
        Ok(Filed::new(
            item.reference().to_string(),
            item.url().map(str::to_owned),
        ))
    }
}
