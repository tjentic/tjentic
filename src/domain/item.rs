//! Creating tracker work items: what to create, where, and what is known about each attempt.

/// Handing an item's work to another session.
pub mod handoff;
/// The tracker and storage boundaries item creation needs.
pub mod ports;
/// Create an item once, recovering an interrupted attempt; resolve an unresolved one.
pub mod service;

use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use newtype_uuid::{GenericUuid, TypedUuid, TypedUuidKind, TypedUuidTag};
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

/// The text is not a field name: letters, digits, `.`, `-` or `_`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a field name of letters, digits, `.`, `-` or `_`")]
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

    /// What the new item is called.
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

/// Namespace for request ids, so they never coincide with another kind of UUID.
const REQUESTS: Uuid = Uuid::from_u128(0x6d0c_1a3e_5f1b_4c2e_9a47_2f8e_d1c0_b7a5);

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
        /// The item the tracker reported, with its address.
        item: Created,
        /// Why the remaining step last failed.
        pending: Option<String>,
    },
    /// The item exists and every step finished.
    Complete {
        /// The item the tracker reported, with its address.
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

/// The text is not an item request id.
#[derive(Debug, Error)]
#[error("`{text}` is not an item request id")]
pub struct IdError {
    /// The rejected text.
    text: String,
    /// Why it is not a UUID.
    #[source]
    source: newtype_uuid::ParseError,
}

/// A request cannot make this change from its current state.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("it is {state}, so it cannot {change}")]
pub struct TransitionError {
    /// Its current state.
    pub state: &'static str,
    /// The refused change.
    pub change: &'static str,
}

/// The item is outside the request's tracker scope.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{item} is not an item in {tracker}")]
pub struct ScopeError {
    /// The rejected reference.
    pub item: Reference,
    /// The request's tracker scope.
    pub tracker: Selection,
}

/// An item cannot be recorded as the one a request created.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Mismatch {
    /// The item is outside the request's tracker scope.
    #[error(transparent)]
    Scope(ScopeError),
    /// The request already recorded a different item.
    #[error("it already created {existing}")]
    Recorded {
        /// Its recorded item.
        existing: Reference,
    },
}

/// A stored request is not a state the live transitions reach.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RestoreError {
    /// A step of its progress is refused.
    #[error(transparent)]
    Transition(TransitionError),
    /// Its item is outside its tracker scope.
    #[error(transparent)]
    Scope(ScopeError),
}

/// One request to create an item, persisted before the tracker is contacted. Its id is derived
/// from everything it asks for, so repeating the same request (after a lost reply, a restart or
/// from another caller) finds the earlier one; a caller may also choose a fresh id to ask again.
#[derive(Debug, Clone)]
pub struct Request {
    id: TypedUuid<Self>,
    destination: Destination,
    draft: Draft,
    requested_at: DateTime<Utc>,
    progress: Progress,
}

impl TypedUuidKind for Request {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("item_request");
        TAG
    }
}

impl Request {
    /// Parse a request id an earlier command printed; surrounding whitespace is ignored.
    pub fn parse_id(text: &str) -> Result<TypedUuid<Self>, IdError> {
        text.trim().parse().map_err(|source| IdError {
            text: text.to_owned(),
            source,
        })
    }

    /// The id of a request to create `draft` at `destination`.
    pub fn id_for(destination: &Destination, draft: &Draft) -> TypedUuid<Self> {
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
        part(&draft.parent.as_ref().map_or_default(ToString::to_string));
        TypedUuid::from_untyped_uuid(Uuid::new_v5(&REQUESTS, canonical.as_bytes()))
    }

    /// A new request that has not contacted the tracker.
    pub fn new(
        id: TypedUuid<Self>,
        destination: Destination,
        draft: Draft,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            destination,
            draft,
            requested_at: now,
            progress: Progress::Requested { refusal: None },
        }
    }

    /// Rebuild a stored request. Its progress is replayed through the transitions live requests
    /// make, so a stored item outside the request's tracker, or a state its draft cannot reach,
    /// is refused as it would be live.
    pub fn restore(
        id: TypedUuid<Self>,
        destination: Destination,
        draft: Draft,
        requested_at: DateTime<Utc>,
        progress: Progress,
    ) -> Result<Self, RestoreError> {
        let mut request = Self::new(id, destination, draft, requested_at);
        let refused = RestoreError::Transition;
        // A request being rebuilt has no item before this one, so only the scope can be wrong.
        let recorded = |error| match error {
            Mismatch::Scope(error) => RestoreError::Scope(error),
            Mismatch::Recorded { .. } => unreachable!("a request being restored has no item yet"),
        };
        match progress {
            Progress::Requested { refusal: None } => {}
            Progress::Requested {
                refusal: Some(reason),
            } => {
                request.attempt(requested_at).map_err(refused)?;
                request.refused(&reason).map_err(refused)?;
            }
            Progress::Attempted { at, detail } => {
                request.attempt(at).map_err(refused)?;
                if let Some(detail) = detail {
                    request.interrupted(&detail).map_err(refused)?;
                }
            }
            Progress::Created { item, pending } => {
                request.created(item).map_err(recorded)?;
                if !matches!(request.progress, Progress::Created { .. }) {
                    return Err(refused(
                        request.refuse("wait for a later step without a parent"),
                    ));
                }
                if let Some(reason) = pending {
                    request.stalled(&reason).map_err(refused)?;
                }
            }
            Progress::Complete { item } => {
                request.created(item).map_err(recorded)?;
                request.complete().map_err(refused)?;
            }
        }
        Ok(request)
    }

    /// The id that repeats or resolves this request.
    pub fn id(&self) -> TypedUuid<Self> {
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
        TransitionError {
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
    pub fn created(&mut self, item: Created) -> Result<(), Mismatch> {
        self.check_scope(&item).map_err(Mismatch::Scope)?;
        match &self.progress {
            Progress::Requested { .. } | Progress::Attempted { .. } => {}
            Progress::Created { item: existing, .. } | Progress::Complete { item: existing } => {
                return if existing.reference == item.reference {
                    Ok(())
                } else {
                    Err(Mismatch::Recorded {
                        existing: existing.reference.clone(),
                    })
                };
            }
        }
        self.record_item(item);
        Ok(())
    }

    /// Refuse `item` when it is outside the request's tracker scope.
    fn check_scope(&self, item: &Created) -> Result<(), ScopeError> {
        if self.destination.tracker.contains(&item.reference) {
            Ok(())
        } else {
            Err(ScopeError {
                item: item.reference.clone(),
                tracker: self.destination.tracker.clone(),
            })
        }
    }

    /// Record `item` as created: complete, unless its parent is still to be linked.
    fn record_item(&mut self, item: Created) {
        self.progress = if self.draft.parent.is_some() {
            Progress::Created {
                item,
                pending: None,
            }
        } else {
            Progress::Complete { item }
        };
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

/// What a request needs next from its tracker, as [`Request::step`] gives it. Each step that
/// changes the request holds it, so only the changes its state allows can be made.
#[derive(Debug)]
pub enum Step<'a> {
    /// An attempt has started: record it, then send the draft.
    Send(Sending<'a>),
    /// An attempt started at `at` may have reached the tracker, so its records must be searched.
    Search {
        /// When the attempt started.
        at: DateTime<Utc>,
        /// What interrupted it, when known.
        detail: Option<String>,
    },
    /// The item exists; link it to its parent.
    Link(Linking<'a>),
    /// Every step finished.
    Done,
}

/// A request whose attempt has started, for what the tracker replied to recording.
#[derive(Debug)]
pub struct Sending<'a>(&'a mut Request);

impl Sending<'_> {
    /// The request.
    pub fn request(&self) -> &Request {
        self.0
    }

    /// The tracker created `item`, which the request records. A request without a parent is
    /// then complete.
    pub fn created(&mut self, item: Created) -> Result<(), ScopeError> {
        self.0.check_scope(&item)?;
        self.0.record_item(item);
        Ok(())
    }

    /// The reply was lost, so what the attempt did is unknown; it stays attempted with `detail`.
    pub fn interrupted(&mut self, detail: &str) {
        if let Progress::Attempted { detail: stored, .. } = &mut self.0.progress {
            *stored = Some(detail.to_owned());
        }
    }

    /// The tracker created nothing, for `reason`, so another attempt may be made.
    pub fn refused(&mut self, reason: &str) {
        self.0.progress = Progress::Requested {
            refusal: Some(reason.to_owned()),
        };
    }
}

/// A created request whose item is to be linked to its parent.
#[derive(Debug)]
pub struct Linking<'a> {
    request: &'a mut Request,
    item: Created,
    parent: Reference,
}

impl Linking<'_> {
    /// The request.
    pub fn request(&self) -> &Request {
        self.request
    }

    /// The created item.
    pub fn item(&self) -> &Created {
        &self.item
    }

    /// The item's parent.
    pub fn parent(&self) -> &Reference {
        &self.parent
    }

    /// The link failed, for `reason`; it is retried on the next attempt.
    pub fn stalled(&mut self, reason: &str) {
        if let Progress::Created { pending, .. } = &mut self.request.progress {
            *pending = Some(reason.to_owned());
        }
    }

    /// The link finished, so the request is complete.
    pub fn linked(&mut self) {
        self.request.progress = Progress::Complete {
            item: self.item.clone(),
        };
    }
}

impl Request {
    /// The next step, starting an attempt at `now` when one may be made.
    pub fn step(&mut self, now: DateTime<Utc>) -> Step<'_> {
        match &self.progress {
            Progress::Requested { .. } => {
                self.progress = Progress::Attempted {
                    at: now,
                    detail: None,
                };
                Step::Send(Sending(self))
            }
            Progress::Attempted { at, detail } => Step::Search {
                at: *at,
                detail: detail.clone(),
            },
            Progress::Created { item, .. } => {
                let item = item.clone();
                if let Some(parent) = self.draft.parent.clone() {
                    Step::Link(Linking {
                        request: self,
                        item,
                        parent,
                    })
                } else {
                    // Only a request with a parent stops at created; without one it is complete.
                    self.progress = Progress::Complete { item };
                    Step::Done
                }
            }
            Progress::Complete { .. } => Step::Done,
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
        let unix = Request::id_for(&destination(), &text("one\ntwo\n"));
        // Windows text, and Windows text through a pipe that translates `\n` again.
        for windows in ["one\r\ntwo\r\n", "one\r\r\ntwo\r\r\n"] {
            let draft = text(windows);
            assert_eq!(draft.description(), "one\ntwo\n");
            assert_eq!(Request::id_for(&destination(), &draft), unix);
            // Rebuilding a stored draft leaves it unchanged.
            assert_eq!(text(draft.description()), draft);
        }
        // A carriage return inside a line is text.
        assert_eq!(text("a\rb\r").description(), "a\rb");
    }

    #[test]
    fn the_same_request_has_the_same_id_and_any_difference_changes_it() {
        let base = Request::id_for(&destination(), &draft(None));
        assert_eq!(base, Request::id_for(&destination(), &draft(None)));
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
            Request::id_for(&other_place, &draft(None)),
            Request::id_for(
                &destination(),
                &draft(Some("github:github.com/paper/widget:1")),
            ),
            Request::id_for(&destination(), &with_field),
            Request::id_for(&destination(), &shifted),
        ] {
            assert_ne!(base, different);
        }
        assert_eq!(
            base.to_string().parse::<TypedUuid<Request>>().unwrap(),
            base
        );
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
            Request::id_for(&destination, &draft),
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
            Err(Mismatch::Recorded { .. })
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
            Err(Mismatch::Scope(_))
        ));
        assert!(request.absent().is_err());
    }

    #[test]
    fn a_printed_request_id_is_parsed_without_its_surrounding_whitespace() {
        let id = Request::id_for(&destination(), &draft(None));
        assert_eq!(Request::parse_id(&format!(" {id}\n")).unwrap(), id);
        let error = Request::parse_id("item-7").unwrap_err();
        assert_eq!(error.to_string(), "`item-7` is not an item request id");
    }

    #[test]
    fn a_stored_request_is_replayed_through_the_live_transitions() {
        let restore = |parent: Option<&str>, progress: Progress| {
            let draft = draft(parent);
            let destination = destination();
            Request::restore(
                Request::id_for(&destination, &draft),
                destination,
                draft,
                now(),
                progress,
            )
        };
        let parent = Some("github:github.com/paper/widget:1");
        for (parent, progress) in [
            (None, Progress::Requested { refusal: None }),
            (
                None,
                Progress::Requested {
                    refusal: Some("HTTP 403".to_owned()),
                },
            ),
            (
                None,
                Progress::Attempted {
                    at: now(),
                    detail: Some("reset".to_owned()),
                },
            ),
            (
                parent,
                Progress::Created {
                    item: item("4"),
                    pending: Some("HTTP 502".to_owned()),
                },
            ),
            (parent, Progress::Complete { item: item("4") }),
        ] {
            let restored = restore(parent, progress.clone()).expect("a reachable state");
            assert_eq!(restored.progress(), &progress);
        }
        // A request without a parent completes when its item is created.
        assert!(matches!(
            restore(
                None,
                Progress::Created {
                    item: item("4"),
                    pending: None
                }
            ),
            Err(RestoreError::Transition(_))
        ));
        // An item outside the request's tracker is refused as it would be live.
        let elsewhere = Created::new(
            Reference::new("github", "github.com/paper/other", "4").unwrap(),
            None,
        );
        assert!(matches!(
            restore(None, Progress::Complete { item: elsewhere }),
            Err(RestoreError::Scope(_))
        ));
    }
}
