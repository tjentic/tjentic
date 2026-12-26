//! A finished review GitHub didn't get, which a later run posts without a reviewer.

use super::{
    Base, Status,
    record::{Decisions, Ledger, Posted},
};
use crate::domain::forge::Oid;

/// A review's comment and status, as GitHub gets them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Written {
    status: Status,
    verdict: String,
    parts: Vec<String>,
}

impl Written {
    /// `status`, described by `verdict`, and the comment's `parts`, first to last.
    pub fn new(status: Status, verdict: String, parts: Vec<String>) -> Self {
        Self {
            status,
            verdict,
            parts,
        }
    }

    /// This, described by `verdict` instead.
    #[must_use]
    pub(crate) fn described(self, verdict: String) -> Self {
        Self { verdict, ..self }
    }

    /// The status it sets.
    pub fn status(&self) -> Status {
        self.status
    }

    /// The status's description, before GitHub's length limit cuts it.
    pub fn verdict(&self) -> &str {
        &self.verdict
    }

    /// The comment's parts, first to last, the last ending with the record.
    pub fn parts(&self) -> &[String] {
        &self.parts
    }
}

/// A finished review kept until GitHub has it, with everything it was made from: the head, the
/// base branch and its tip, the comment whose record it built on, and the boxes of that comment
/// it applied.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Unposted {
    head: Oid,
    base: Base,
    read: Option<u64>,
    ticked: Decisions,
    written: Written,
}

impl Unposted {
    /// The review `written` of `head` against `base`, which built on the comment `read`, the
    /// first review on none, with the boxes `ticked` there applied.
    pub fn new(
        head: Oid,
        base: Base,
        read: Option<u64>,
        ticked: Decisions,
        written: Written,
    ) -> Self {
        Self {
            head,
            base,
            read,
            ticked,
            written,
        }
    }

    /// The review `written` of `head` against `base`, whose round is merged in `ledger`.
    pub(crate) fn of(head: &Oid, base: &Base, ledger: &Ledger, written: Written) -> Self {
        Self::new(
            head.clone(),
            base.clone(),
            ledger.read().map(super::record::Comment::id),
            ledger.ticked().clone(),
            written,
        )
    }

    /// Whether it still says what a review of `head` against `base` would build on, now that
    /// the pull request's newest record is `newest`: the same commits, the same record and the
    /// same boxes ticked in its comment.
    pub fn fits(&self, head: &Oid, base: &Base, newest: Option<&Posted>) -> bool {
        let unticked = Decisions::default();
        let ticked = newest.map_or(&unticked, Posted::decisions);
        self.head == *head
            && self.base == *base
            && self.read == newest.map(|newest| newest.comment().id())
            && self.ticked == *ticked
    }

    /// The head it reviewed.
    pub fn head(&self) -> &Oid {
        &self.head
    }

    /// The base branch it was reviewed against, at its tip then.
    pub fn base(&self) -> &Base {
        &self.base
    }

    /// The ID of the comment whose record it built on, unless it was a first review.
    pub fn read(&self) -> Option<u64> {
        self.read
    }

    /// The boxes ticked in that comment which it applied.
    pub fn ticked(&self) -> &Decisions {
        &self.ticked
    }

    /// Its comment and status.
    pub fn written(&self) -> &Written {
        &self.written
    }
}
