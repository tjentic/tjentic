//! Creating tracker work items: what to create, where, and what is known about each attempt.

/// The tracker and storage boundaries item creation needs.
pub mod ports;
/// Create an item once, recovering an interrupted attempt; resolve an unresolved one.
pub mod service;

use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use thiserror::Error;
use uuid::Uuid;

use super::tracker::{Reference, Selection};

/// A work item's single-line title.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Title(String);

/// A title must be one line of visible text.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TitleError {
    /// The title has no visible text.
    #[error("an item title must have visible text")]
    Empty,
    /// The title spans lines or contains control characters.
    #[error("an item title must be a single line without control characters")]
    Control,
}

impl Title {
    /// Accept one line of visible text, without surrounding whitespace.
    pub fn parse(text: &str) -> Result<Self, TitleError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TitleError::Empty);
        }
        if text.chars().any(char::is_control) {
            return Err(TitleError::Control);
        }
        Ok(Self(text.to_owned()))
    }

    /// Borrow the title.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A field name the destination declares, such as `attribution`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldName(String);

/// A field must be supplied as `name=value` with a non-empty name and value.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not NAME=VALUE with a name of letters, digits, `.`, `-` or `_`")]
pub struct FieldError(pub String);

impl FieldName {
    /// Accept a name of ASCII letters, digits, `.`, `-` and `_`.
    pub fn parse(text: &str) -> Result<Self, FieldError> {
        let valid = !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(FieldError(text.to_owned()))
        }
    }

    /// Borrow the name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a new item is created: the selected tracker scope, plus the adapter's own
/// destination within it, such as an Azure Boards project and work item type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Destination {
    tracker: Selection,
    detail: String,
}

impl Destination {
    /// Name a destination inside a tracker scope.
    pub fn new(tracker: Selection, detail: &str) -> Self {
        Self {
            tracker,
            detail: detail.to_owned(),
        }
    }

    /// The tracker scope that owns every item created here.
    pub fn tracker(&self) -> &Selection {
        &self.tracker
    }

    /// The adapter's destination inside the scope.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.tracker)
        } else {
            write!(f, "{} ({})", self.tracker, self.detail)
        }
    }
}

/// What to create: its title, description, declared fields and optional parent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Draft {
    title: Title,
    description: String,
    fields: BTreeMap<FieldName, String>,
    parent: Option<Reference>,
}

/// The same field was supplied twice.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("field `{}` is supplied more than once", .0.as_str())]
pub struct DuplicateFieldError(pub FieldName);

impl Draft {
    /// Describe an item; the destination's adapter checks fields and limits. Carriage returns
    /// ending a line of the description are dropped, so a request's identity does not depend on
    /// the platform or the path that supplied the text. A stored draft is rebuilt here, so this
    /// must leave already normalised text unchanged.
    pub fn new(
        title: Title,
        description: &str,
        fields: impl IntoIterator<Item = (FieldName, String)>,
        parent: Option<Reference>,
    ) -> Result<Self, DuplicateFieldError> {
        let mut collected = BTreeMap::new();
        for (name, value) in fields {
            if collected.contains_key(&name) {
                return Err(DuplicateFieldError(name));
            }
            collected.insert(name, value);
        }
        Ok(Self {
            title,
            description: description
                .split('\n')
                .map(|line| line.trim_end_matches('\r'))
                .collect::<Vec<_>>()
                .join("\n"),
            fields: collected,
            parent,
        })
    }

    /// The title.
    pub fn title(&self) -> &Title {
        &self.title
    }

    /// The description, with `\n` line endings.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// The supplied fields, ordered by name.
    pub fn fields(&self) -> &BTreeMap<FieldName, String> {
        &self.fields
    }

    /// The item to create this one under.
    pub fn parent(&self) -> Option<&Reference> {
        self.parent.as_ref()
    }
}

/// Identifies one creation request by everything it asks for, so repeating the same request
/// (after a lost reply, a restart or from another caller) finds the earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(Uuid);

/// The text is not a request id.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not an item request id")]
pub struct RequestIdError(pub String);

/// Namespace for request ids, so they never coincide with another kind of UUID.
const REQUESTS: Uuid = Uuid::from_u128(0x6d0c_1a3e_5f1b_4c2e_9a47_2f8e_d1c0_b7a5);

impl RequestId {
    /// The id of a request to create `draft` at `destination`.
    pub fn of(destination: &Destination, draft: &Draft) -> Self {
        let mut canonical = String::new();
        let mut part = |text: &str| {
            canonical.push_str(&text.len().to_string());
            canonical.push(':');
            canonical.push_str(text);
        };
        part(destination.tracker.provider().as_str());
        part(destination.tracker.scope().as_str());
        part(&destination.detail);
        part(draft.title.as_str());
        part(&draft.description);
        part(&draft.fields.len().to_string());
        for (name, value) in &draft.fields {
            part(name.as_str());
            part(value);
        }
        part(
            &draft
                .parent
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
        );
        Self(Uuid::new_v5(&REQUESTS, canonical.as_bytes()))
    }

    /// Parse a request id printed by an earlier command.
    pub fn parse(text: &str) -> Result<Self, RequestIdError> {
        Uuid::parse_str(text.trim())
            .map(Self)
            .map_err(|_| RequestIdError(text.to_owned()))
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An item the tracker created: its scoped reference and, when the tracker supplies one, its URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Created {
    reference: Reference,
    url: Option<String>,
}

impl Created {
    /// Record the tracker's reference and web address.
    pub fn new(reference: Reference, url: Option<String>) -> Self {
        Self { reference, url }
    }

    /// The scoped reference.
    pub fn reference(&self) -> &Reference {
        &self.reference
    }

    /// Where the item can be opened.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }
}

/// What is known about a request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Progress {
    /// Nothing reached the tracker, or it refused the last attempt, so an attempt may be made.
    Requested {
        /// Why the last attempt created nothing.
        refusal: Option<String>,
    },
    /// An attempt started at this time may have reached the tracker. Its outcome stays unknown
    /// until the tracker's own records establish it.
    Attempted {
        /// When the attempt started.
        at: DateTime<Utc>,
        /// What interrupted it, when known.
        detail: Option<String>,
    },
    /// The tracker created the item; a later step, such as linking the parent, remains.
    Created {
        /// The created item.
        item: Created,
        /// Why the remaining step last failed.
        pending: Option<String>,
    },
    /// The item exists and every step finished.
    Complete {
        /// The created item.
        item: Created,
    },
}

impl Progress {
    /// The stored name of this state.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Requested { .. } => "requested",
            Self::Attempted { .. } => "attempted",
            Self::Created { .. } => "created",
            Self::Complete { .. } => "complete",
        }
    }

    /// The created item, once the tracker's reference is recorded.
    pub fn item(&self) -> Option<&Created> {
        match self {
            Self::Created { item, .. } | Self::Complete { item } => Some(item),
            Self::Requested { .. } | Self::Attempted { .. } => None,
        }
    }
}

/// A request cannot make this change from its current state.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransitionError {
    /// The change needs another state.
    #[error("item request {request} is {state}, so it cannot {change}")]
    State {
        /// The request.
        request: RequestId,
        /// Its current state.
        state: &'static str,
        /// The refused change.
        change: &'static str,
    },
    /// The reference is outside the request's tracker scope.
    #[error("{item} is not an item in {tracker}")]
    Scope {
        /// The rejected reference.
        item: Reference,
        /// The request's tracker scope.
        tracker: Selection,
    },
    /// The request already recorded a different item.
    #[error("item request {request} already created {existing}")]
    Recorded {
        /// The request.
        request: RequestId,
        /// Its recorded item.
        existing: Reference,
    },
}

/// One request to create an item, persisted before the tracker is contacted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    id: RequestId,
    destination: Destination,
    draft: Draft,
    requested_at: DateTime<Utc>,
    progress: Progress,
}

impl Request {
    /// A new request that has not contacted the tracker.
    pub fn new(id: RequestId, destination: Destination, draft: Draft, now: DateTime<Utc>) -> Self {
        Self {
            id,
            destination,
            draft,
            requested_at: now,
            progress: Progress::Requested { refusal: None },
        }
    }

    /// Rebuild a request with the identity assigned before its first tracker write.
    pub fn restore(
        id: RequestId,
        destination: Destination,
        draft: Draft,
        requested_at: DateTime<Utc>,
        progress: Progress,
    ) -> Self {
        Self {
            id,
            destination,
            draft,
            requested_at,
            progress,
        }
    }

    /// The request's identity.
    pub fn id(&self) -> RequestId {
        self.id
    }

    /// Where the item is created.
    pub fn destination(&self) -> &Destination {
        &self.destination
    }

    /// What is created.
    pub fn draft(&self) -> &Draft {
        &self.draft
    }

    /// When the request was first recorded.
    pub fn requested_at(&self) -> DateTime<Utc> {
        self.requested_at
    }

    /// What is known about it.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    fn refuse(&self, change: &'static str) -> TransitionError {
        TransitionError::State {
            request: self.id,
            state: self.progress.as_str(),
            change,
        }
    }

    /// Start an attempt. Persist this before sending anything to the tracker.
    pub fn attempt(&mut self, at: DateTime<Utc>) -> Result<(), TransitionError> {
        match self.progress {
            Progress::Requested { .. } => {
                self.progress = Progress::Attempted { at, detail: None };
                Ok(())
            }
            _ => Err(self.refuse("start an attempt")),
        }
    }

    /// The tracker established that the attempt created nothing.
    pub fn refused(&mut self, reason: &str) -> Result<(), TransitionError> {
        match self.progress {
            Progress::Attempted { .. } => {
                self.progress = Progress::Requested {
                    refusal: Some(reason.to_owned()),
                };
                Ok(())
            }
            _ => Err(self.refuse("record a refusal")),
        }
    }

    /// The attempt's outcome is unknown; keep it attempted with what interrupted it.
    pub fn interrupted(&mut self, detail: &str) -> Result<(), TransitionError> {
        match &mut self.progress {
            Progress::Attempted { detail: stored, .. } => {
                *stored = Some(detail.to_owned());
                Ok(())
            }
            _ => Err(self.refuse("record an interruption")),
        }
    }

    /// The tracker's records show the attempt created nothing, so another may be made.
    pub fn absent(&mut self) -> Result<(), TransitionError> {
        match self.progress {
            Progress::Attempted { .. } => {
                self.progress = Progress::Requested { refusal: None };
                Ok(())
            }
            _ => Err(self.refuse("be marked absent")),
        }
    }

    /// Record the item the tracker created, from its reply or its records. A request without
    /// a parent is then complete.
    pub fn created(&mut self, item: Created) -> Result<(), TransitionError> {
        if !self.destination.tracker.contains(&item.reference) {
            return Err(TransitionError::Scope {
                item: item.reference,
                tracker: self.destination.tracker.clone(),
            });
        }
        match &self.progress {
            Progress::Requested { .. } | Progress::Attempted { .. } => {}
            Progress::Created { item: existing, .. } | Progress::Complete { item: existing } => {
                return if existing.reference == item.reference {
                    Ok(())
                } else {
                    Err(TransitionError::Recorded {
                        request: self.id,
                        existing: existing.reference.clone(),
                    })
                };
            }
        }
        self.progress = if self.draft.parent.is_some() {
            Progress::Created {
                item,
                pending: None,
            }
        } else {
            Progress::Complete { item }
        };
        Ok(())
    }

    /// A later step failed after the item was created; it is retried on the next attempt.
    pub fn stalled(&mut self, reason: &str) -> Result<(), TransitionError> {
        match &mut self.progress {
            Progress::Created { pending, .. } => {
                *pending = Some(reason.to_owned());
                Ok(())
            }
            _ => Err(self.refuse("record a failed step")),
        }
    }

    /// Every later step finished.
    pub fn complete(&mut self) -> Result<(), TransitionError> {
        match &self.progress {
            Progress::Created { item, .. } => {
                self.progress = Progress::Complete { item: item.clone() };
                Ok(())
            }
            Progress::Complete { .. } => Ok(()),
            _ => Err(self.refuse("complete")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn destination() -> Destination {
        Destination::new(
            Selection::new("github", "github.com/paper/widget").unwrap(),
            "paper/widget",
        )
    }

    fn draft(parent: Option<&str>) -> Draft {
        Draft::new(
            Title::parse("Fix the login").unwrap(),
            "Steps",
            [],
            parent.map(|text| Reference::parse(text, None).unwrap()),
        )
        .unwrap()
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-28T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn item(id: &str) -> Created {
        Created::new(
            Reference::new("github", "github.com/paper/widget", id).unwrap(),
            Some(format!("https://github.com/paper/widget/issues/{id}")),
        )
    }

    #[test]
    fn titles_are_one_visible_line() {
        assert_eq!(Title::parse("  Fix it ").unwrap().as_str(), "Fix it");
        assert_eq!(Title::parse(" \t"), Err(TitleError::Empty));
        assert_eq!(Title::parse("one\ntwo"), Err(TitleError::Control));
    }

    #[test]
    fn windows_line_endings_do_not_change_a_requests_identity() {
        let text = |description: &str| {
            Draft::new(Title::parse("Fix").unwrap(), description, [], None).unwrap()
        };
        let unix = RequestId::of(&destination(), &text("one\ntwo\n"));
        // Windows text, and Windows text through a pipe that translates `\n` again.
        for windows in ["one\r\ntwo\r\n", "one\r\r\ntwo\r\r\n"] {
            let draft = text(windows);
            assert_eq!(draft.description(), "one\ntwo\n");
            assert_eq!(RequestId::of(&destination(), &draft), unix);
            // Rebuilding a stored draft leaves it unchanged.
            assert_eq!(text(draft.description()), draft);
        }
        // A carriage return inside a line is text.
        assert_eq!(text("a\rb\r").description(), "a\rb");
    }

    #[test]
    fn the_same_request_has_the_same_id_and_any_difference_changes_it() {
        let base = RequestId::of(&destination(), &draft(None));
        assert_eq!(base, RequestId::of(&destination(), &draft(None)));
        let other_place = Destination::new(
            Selection::new("github", "github.com/paper/other").unwrap(),
            "paper/other",
        );
        let with_field = Draft::new(
            Title::parse("Fix the login").unwrap(),
            "Steps",
            [(FieldName::parse("kind").unwrap(), "bug".to_owned())],
            None,
        )
        .unwrap();
        // Length prefixes keep a title/description split from colliding with another.
        let shifted =
            Draft::new(Title::parse("Fix the loginS").unwrap(), "teps", [], None).unwrap();
        for different in [
            RequestId::of(&other_place, &draft(None)),
            RequestId::of(
                &destination(),
                &draft(Some("github:github.com/paper/widget:1")),
            ),
            RequestId::of(&destination(), &with_field),
            RequestId::of(&destination(), &shifted),
        ] {
            assert_ne!(base, different);
        }
        assert_eq!(RequestId::parse(&base.to_string()).unwrap(), base);
    }

    #[test]
    fn duplicate_fields_are_refused() {
        let name = FieldName::parse("kind").unwrap();
        assert!(
            Draft::new(
                Title::parse("t").unwrap(),
                "",
                [(name.clone(), "a".to_owned()), (name, "b".to_owned())],
                None
            )
            .is_err()
        );
        assert!(FieldName::parse("a=b").is_err());
    }

    fn request(parent: Option<&str>) -> Request {
        let draft = draft(parent);
        let destination = destination();
        Request::new(
            RequestId::of(&destination, &draft),
            destination,
            draft,
            now(),
        )
    }

    #[test]
    fn an_attempt_is_recorded_before_its_outcome_and_a_refusal_allows_another() {
        let mut request = request(None);
        request.attempt(now()).unwrap();
        assert!(request.attempt(now()).is_err());
        request.refused("HTTP 403").unwrap();
        assert_eq!(
            request.progress(),
            &Progress::Requested {
                refusal: Some("HTTP 403".to_owned())
            }
        );
        request.attempt(now()).unwrap();
        request.interrupted("connection reset").unwrap();
        assert!(matches!(
            request.progress(),
            Progress::Attempted {
                detail: Some(_),
                ..
            }
        ));
        request.created(item("7")).unwrap();
        assert_eq!(request.progress().item(), Some(&item("7")));
        assert!(matches!(request.progress(), Progress::Complete { .. }));
        // Recording the same item again is harmless; a different one is refused.
        request.created(item("7")).unwrap();
        assert!(matches!(
            request.created(item("8")),
            Err(TransitionError::Recorded { .. })
        ));
    }

    #[test]
    fn a_parent_keeps_the_request_open_until_it_is_linked() {
        let mut request = request(Some("github:github.com/paper/widget:1"));
        request.attempt(now()).unwrap();
        request.created(item("9")).unwrap();
        request.stalled("HTTP 502").unwrap();
        assert!(matches!(
            request.progress(),
            Progress::Created {
                pending: Some(_),
                ..
            }
        ));
        request.complete().unwrap();
        assert!(matches!(request.progress(), Progress::Complete { .. }));
    }

    #[test]
    fn an_item_outside_the_destination_scope_is_never_recorded() {
        let mut request = request(None);
        let elsewhere = Created::new(
            Reference::new("github", "github.com/paper/other", "3").unwrap(),
            None,
        );
        assert!(matches!(
            request.created(elsewhere),
            Err(TransitionError::Scope { .. })
        ));
        assert!(request.absent().is_err());
    }
}
