use std::fmt;

use super::{
    forge::{Oid, PullRef},
    id::Id,
    owner::Owner,
    wait::{ItemKey, ItemName},
};

/// A committed review decision addressed to one native session.
#[derive(Debug)]
pub struct Notice {
    id: Id<Self>,
    item_key: ItemKey,
    item: ItemName,
    pr: PullRef,
    revision: Oid,
    reason: String,
    owner: Owner,
}

impl Notice {
    /// Reconstruct this outbox entry with the owner recorded when the decision was made.
    pub(crate) fn new(
        id: Id<Self>,
        item_key: ItemKey,
        item: ItemName,
        pr: PullRef,
        revision: Oid,
        reason: String,
        owner: Owner,
    ) -> Self {
        Self {
            id,
            item_key,
            item,
            pr,
            revision,
            reason,
            owner,
        }
    }

    /// Identify the local decision for dispatch and acknowledgement.
    pub fn id(&self) -> Id<Self> {
        self.id
    }
    /// Identify the item independently of its display name.
    pub fn item_key(&self) -> &ItemKey {
        &self.item_key
    }
    /// Borrow the name the owner knows this work item by.
    pub fn item(&self) -> &ItemName {
        &self.item
    }
    /// Identify the candidate pull request.
    pub fn pr(&self) -> &PullRef {
        &self.pr
    }
    /// Identify the specific candidate revision for the review.
    pub fn revision(&self) -> &Oid {
        &self.revision
    }
    /// Borrow the decision's original persisted explanation.
    pub fn reason(&self) -> &str {
        &self.reason
    }
    /// Identify the native conversation entitled to this notice.
    pub fn owner(&self) -> &Owner {
        &self.owner
    }
}

/// The text the Codex adapter queues for the session, naming the pull request by its full URL.
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TJ workflow observation {} for item {:?}. {} PR {} at {}. Review this under the item's existing authorization.",
            self.id.get(),
            self.item.as_str(),
            self.reason,
            self.pr,
            self.revision.as_str()
        )
    }
}

/// Evidence supplied by a native adapter after a successful submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Receipt {
    /// Codex has accepted the queue entry.
    Queued,
    /// The Claude background command wrote and flushed the notice.
    Emitted,
    /// Codex started a resumed session with the notice in its first prompt.
    Prompted,
}

impl Receipt {
    /// Borrow the stable storage representation of the delivery outcome.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Emitted => "emitted",
            Self::Prompted => "prompted",
        }
    }
}

/// Where a decision's delivery to its owner stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum State {
    /// Waiting to be submitted.
    Pending,
    /// Claimed for one submission, whose outcome isn't recorded yet.
    Dispatching,
    /// Submitted, with the adapter's evidence.
    Submitted(Receipt),
    /// It may have reached the session.
    Uncertain,
    /// Recorded only, with nothing to deliver.
    Recorded,
}

impl State {
    /// The name the store keeps it under.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Dispatching => "dispatching",
            Self::Submitted(receipt) => receipt.as_str(),
            Self::Uncertain => "uncertain",
            Self::Recorded => "recorded",
        }
    }
}

/// Which submission failures can safely be retried, together with the adapter's cause.
#[derive(Debug, thiserror::Error)]
pub enum Failure<E> {
    /// No input was submitted to the native session.
    #[error("native submission did not start")]
    Unsubmitted(#[source] E),
    /// Input may already have reached the session.
    #[error("native acceptance is uncertain")]
    Uncertain(#[source] E),
}

/// The evidence available from one attempt to wake the addressed session.
pub type Submission<E> = Result<Receipt, Failure<E>>;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use uuid::Uuid;

    use super::*;
    use crate::domain::agent::Agent;

    #[test]
    fn a_notice_names_its_pull_request_by_full_url_never_a_bare_number() {
        let profile = if cfg!(windows) {
            PathBuf::from(r"C:\codex")
        } else {
            PathBuf::from("/codex")
        };
        let notice = Notice::new(
            Id::new(3).unwrap(),
            ItemKey::parse("key").unwrap(),
            ItemName::parse("widget").unwrap(),
            PullRef::parse("https://github.com/paper/widget/pull/14").unwrap(),
            Oid::parse(&"a".repeat(40)).unwrap(),
            "Checks failed on".to_owned(),
            Owner::new(Agent::named("codex"), profile, Uuid::nil()).unwrap(),
        );
        let text = notice.to_string();
        assert_eq!(
            text,
            format!(
                "TJ workflow observation 3 for item \"widget\". Checks failed on PR \
                 https://github.com/paper/widget/pull/14 at {}. Review this under the item's \
                 existing authorization.",
                "a".repeat(40)
            )
        );
        assert!(!text.contains('#'), "{text}");
    }
}
