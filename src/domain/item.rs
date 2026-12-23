//! Work items: the same fields on every one, created once and read back, in whichever tracker a
//! project selects.

/// A work item's description, as Markdown sections.
pub mod description;
/// Handing an item's work to another session.
pub mod handoff;
/// The tracker and storage boundaries item creation needs.
pub mod ports;
/// Create an item once, recovering an interrupted attempt; resolve an unresolved one.
pub mod service;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use chrono::{DateTime, Utc};
use newtype_uuid::{GenericUuid, TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;
use uuid::Uuid;

use self::description::{Description, Sections};
use super::{
    part::{self, Affects, Needs, Part, Parts},
    priority::Priority,
    tracker::{Reference, Selection},
};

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

/// What kind of work an item is, as GitHub's default issue types and Azure Boards' work item
/// types name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Something is wrong.
    Bug,
    /// A piece of work.
    Task,
    /// Something new.
    Feature,
}

/// The text is not a kind of work item.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a work item type: give Bug, Task or Feature")]
pub struct KindError(pub String);

impl Kind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Bug, Self::Task, Self::Feature];

    /// Accept `Bug`, `Task` or `Feature`, in any case.
    pub fn parse(text: &str) -> Result<Self, KindError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(text.trim()))
            .ok_or_else(|| KindError(text.to_owned()))
    }

    /// The kind's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bug => "Bug",
            Self::Task => "Task",
            Self::Feature => "Feature",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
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
/// destination within it, such as an Azure Boards project.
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

/// Where a work item is: not yet sent, or in its tracker, open or closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    /// Not sent to a tracker.
    Unsent,
    /// In its tracker, open.
    Open(Created),
    /// In its tracker, closed.
    Closed(Created),
}

impl State {
    /// The tracker's item, once it has one.
    pub fn created(&self) -> Option<&Created> {
        match self {
            Self::Unsent => None,
            Self::Open(created) | Self::Closed(created) => Some(created),
        }
    }
}

/// A work item, with every field TJ requires. Each field is a checked value, so a work item
/// without its fields can't be built.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Item {
    title: Title,
    kind: Kind,
    priority: Priority,
    affects: Affects,
    needs: Needs,
    description: Description,
    state: State,
}

impl Item {
    /// A work item not yet sent.
    pub fn new(
        title: Title,
        kind: Kind,
        priority: Priority,
        affects: Affects,
        needs: Needs,
        description: Description,
    ) -> Self {
        Self {
            title,
            kind,
            priority,
            affects,
            needs,
            description,
            state: State::Unsent,
        }
    }

    /// What it is called.
    pub fn title(&self) -> &Title {
        &self.title
    }

    /// What kind of work it is.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// How soon its work comes.
    pub fn priority(&self) -> Priority {
        self.priority
    }

    /// The parts it breaks or changes.
    pub fn affects(&self) -> &Affects {
        &self.affects
    }

    /// The parts its work depends on.
    pub fn needs(&self) -> &Needs {
        &self.needs
    }

    /// Its problem, when it is done, its design and details.
    pub fn description(&self) -> &Description {
        &self.description
    }

    /// Where it is.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The same work item, at `state`.
    #[must_use]
    pub fn at(self, state: State) -> Self {
        Self { state, ..self }
    }

    /// The marks a tracker keeps as labels or tags: each part it affects and needs, and
    /// whether it is broken. A tracker that keeps priority as a label adds
    /// [`Mark::Priority`] itself.
    pub fn marks(&self) -> Vec<Mark> {
        let mut marks: Vec<Mark> = self
            .affects
            .parts()
            .iter()
            .cloned()
            .map(Mark::Affects)
            .collect();
        marks.extend(self.needs.parts().iter().cloned().map(Mark::Needs));
        if self.affects.is_broken() {
            marks.push(Mark::Broken);
        }
        marks
    }
}

/// Where a tracker keeps a work item's priority, as a project's tracker selection says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PriorityPlace {
    /// The tracker's own Priority field: GitHub's owner's issue field, or Azure Boards'
    /// Priority.
    #[default]
    Field,
    /// A label or tag named `P1`, `P2` or `P3`, for an owner without a Priority field.
    Labels,
}

impl PriorityPlace {
    /// Whether the priority is a label or tag.
    pub fn is_label(self) -> bool {
        self == Self::Labels
    }
}

/// A label or tag through which a tracker keeps one of a work item's fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    /// `affects:PART`.
    Affects(Part),
    /// `needs:PART`.
    Needs(Part),
    /// `broken`.
    Broken,
    /// `P1`, `P2` or `P3`, for a tracker that keeps priority as a label.
    Priority(Priority),
}

impl Mark {
    const AFFECTS: &str = "affects:";
    const NEEDS: &str = "needs:";
    const BROKEN: &str = "broken";

    /// Whether `label` is one TJ writes for a work item's fields, so an edit replaces it: the
    /// mark of a part the repository lists in `parts`, `broken` in any case, or, where
    /// `priority` says the tracker keeps priority as a label, `P1`, `P2` or `P3`. Any other
    /// label, such as `needs:triage` where no part is called `triage`, isn't TJ's, so an edit
    /// keeps it. Marks match in any case, as the trackers' own label names do.
    pub fn claims(label: &str, priority: bool, parts: &Parts) -> bool {
        Self::part(label).is_some_and(|(_, name)| parts.part(&name).is_ok())
            || label.eq_ignore_ascii_case(Self::BROKEN)
            || (priority && Priority::parse(label).is_ok())
    }

    /// The part a part's mark names, in lowercase as part names are, and whether it is
    /// `affects:` rather than `needs:`. The mark matches in any case, as GitHub's labels and
    /// Azure Boards' tags do, so `Affects:Review` is the mark TJ wrote as `affects:review`.
    fn part(label: &str) -> Option<(bool, String)> {
        let after = |prefix: &str| {
            label
                .get(..prefix.len())
                .filter(|start| start.eq_ignore_ascii_case(prefix))
                .map(|_| &label[prefix.len()..])
        };
        let (affects, name) = match after(Self::AFFECTS) {
            Some(name) => (true, name),
            None => (false, after(Self::NEEDS)?),
        };
        let name = name.to_ascii_lowercase();
        part::Name::parse(&name).ok().map(|_| (affects, name))
    }

    /// The field it is part of.
    fn field(&self) -> Field {
        match self {
            Self::Affects(_) | Self::Broken => Field::Affects,
            Self::Needs(_) => Field::Needs,
            Self::Priority(_) => Field::Priority,
        }
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Affects(part) => write!(f, "{}{part}", Self::AFFECTS),
            Self::Needs(part) => write!(f, "{}{part}", Self::NEEDS),
            Self::Broken => f.write_str(Self::BROKEN),
            Self::Priority(priority) => f.write_str(priority.as_str()),
        }
    }
}

/// One of the fields TJ requires on a work item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    /// Its title.
    Title,
    /// Its type.
    Type,
    /// Its priority.
    Priority,
    /// The parts it affects.
    Affects,
    /// The parts it needs.
    Needs,
    /// Its problem.
    Problem,
    /// When it is done.
    DoneWhen,
    /// Its design.
    Design,
}

impl Field {
    /// The field's name, as TJ shows it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Type => "type",
            Self::Priority => "priority",
            Self::Affects => "affects",
            Self::Needs => "needs",
            Self::Problem => "problem",
            Self::DoneWhen => "done when",
            Self::Design => "design",
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a work item read back lacks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Gap {
    /// The field isn't there.
    Missing(Field),
    /// The field holds a value TJ doesn't accept, such as an unlisted part or a priority
    /// option still named `Urgent`.
    Invalid {
        /// The field.
        field: Field,
        /// What it holds.
        value: String,
    },
    /// A mark TJ sent that the work item no longer carries, such as `needs:ci`, which only the
    /// request that created it can tell, since without it no `needs:` mark means needing none.
    Lost(Mark),
}

impl Gap {
    /// The field it is in.
    fn field(&self) -> Field {
        match self {
            Self::Missing(field) | Self::Invalid { field, .. } => *field,
            Self::Lost(mark) => mark.field(),
        }
    }
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(field) => write!(f, "{field}"),
            Self::Invalid { field, value } => write!(f, "{field} (`{value}`)"),
            Self::Lost(mark) => write!(f, "{mark}"),
        }
    }
}

/// The options of `tj item edit` that add lost marks back to a work item and remove no other,
/// since `--affects` and `--needs` replace the whole list: for each field that lost a mark,
/// every listed part the work item still carries there, and those it lost.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restore(Vec<Mark>);

impl Restore {
    /// Whether no mark was lost.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How to add back what a repeat found `item` lacks: the `tj item edit` command that adds
    /// each lost mark and keeps the item's other parts, or the command alone when no mark was
    /// lost or the item is unknown.
    pub fn advice(&self, item: Option<&Reference>) -> String {
        match item {
            Some(item) if !self.is_empty() => format!(
                "add them with `tj item edit '{item}' {self}`, which keeps its other parts, \
                 since `--affects` and `--needs` replace the whole list"
            ),
            _ => "add them with `tj item edit`".to_owned(),
        }
    }
}

impl fmt::Display for Restore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, mark) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            match mark {
                Mark::Affects(part) => write!(f, "--affects {part}")?,
                Mark::Needs(part) => write!(f, "--needs {part}")?,
                Mark::Broken => f.write_str("--broken")?,
                Mark::Priority(priority) => write!(f, "--priority {}", priority.as_str())?,
            }
        }
        Ok(())
    }
}

/// The revision a tracker keeps of a work item, which changes with each save, so a write can
/// be refused when the item changed since TJ read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(u64);

impl Revision {
    /// The revision numbered `number`.
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// A work item as its tracker holds it, before TJ checks its fields: what the adapter read from
/// the tracker's own type, priority, labels or tags and description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The tracker's item.
    pub created: Created,
    /// Whether it is open.
    pub open: bool,
    /// Its title.
    pub title: String,
    /// Its type, if it has one: the kind it is, or the tracker's name for a type that is none
    /// of TJ's kinds.
    pub kind: Option<Result<Kind, String>>,
    /// Its priority's name, such as `P1`, or what the tracker holds instead, if anything.
    pub priority: Option<String>,
    /// Its labels or tags.
    pub labels: Vec<String>,
    /// Its description.
    pub description: String,
    /// Its revision, where the tracker keeps one.
    pub revision: Option<Revision>,
}

impl Saved {
    /// Whether the tracker holds every field of `item` as TJ sent it, so nothing was dropped.
    pub fn holds(&self, item: &Item) -> bool {
        self.title == item.title.as_str()
            && self.kind == Some(Ok(item.kind))
            && self.priority.as_deref() == Some(item.priority.as_str())
            && self.unmarked(item).is_empty()
            && self.is_of(item)
    }

    /// Whether a field reads back with a value other than `item`'s, as a person's change leaves
    /// it, rather than absent, as a dropped write leaves it: another type or priority, a mark of
    /// a part `parts` lists or `broken` that `item` doesn't carry.
    pub fn differs(&self, item: &Item, parts: &Parts) -> bool {
        let marks: Vec<String> = item.marks().iter().map(ToString::to_string).collect();
        let foreign_mark = self.labels.iter().any(|label| {
            let ours = label.eq_ignore_ascii_case(Mark::BROKEN)
                || Mark::part(label).is_some_and(|(_, name)| parts.part(&name).is_ok());
            ours && !marks.iter().any(|mark| mark.eq_ignore_ascii_case(label))
        });
        self.kind
            .as_ref()
            .is_some_and(|kind| *kind != Ok(item.kind))
            || self
                .priority
                .as_deref()
                .is_some_and(|priority| priority != item.priority.as_str())
            || foreign_mark
    }

    /// The marks `item` carries, as TJ sent it, that this doesn't, in any case.
    pub fn unmarked(&self, item: &Item) -> Vec<Mark> {
        item.marks()
            .into_iter()
            .filter(|mark| {
                let mark = mark.to_string();
                !self
                    .labels
                    .iter()
                    .any(|label| label.eq_ignore_ascii_case(&mark))
            })
            .collect()
    }

    /// The marks `item` carries, as TJ sent it, that this lost. A part's mark is left out where
    /// its field now carries a listed part TJ didn't send, which someone put in its place, or
    /// where `parts` no longer lists the part, which `tj item edit` couldn't add back.
    pub fn lost(&self, item: &Item, parts: &Parts) -> Vec<Mark> {
        let sent = item.marks();
        let carried = self.part_marks(parts);
        let replaced = |affects: bool| {
            carried.iter().any(|mark| {
                let same_field = match mark {
                    Mark::Affects(_) => affects,
                    Mark::Needs(_) => !affects,
                    Mark::Broken | Mark::Priority(_) => false,
                };
                same_field && !sent.contains(mark)
            })
        };
        self.unmarked(item)
            .into_iter()
            .filter(|mark| match mark {
                Mark::Affects(part) => !replaced(true) && parts.part(part.as_str()).is_ok(),
                Mark::Needs(part) => !replaced(false) && parts.part(part.as_str()).is_ok(),
                Mark::Broken | Mark::Priority(_) => true,
            })
            .collect()
    }

    /// The `tj item edit` options that add `lost` back and remove no other mark.
    pub fn restore(&self, lost: &[Mark], parts: &Parts) -> Restore {
        let field = |mark: &Mark| std::mem::discriminant(mark);
        let mut marks: BTreeSet<Mark> = lost.iter().cloned().collect();
        marks.extend(
            self.part_marks(parts)
                .into_iter()
                .filter(|mark| lost.iter().any(|lost| field(lost) == field(mark))),
        );
        Restore(marks.into_iter().collect())
    }

    /// The marks of listed parts it carries, as TJ writes them.
    fn part_marks(&self, parts: &Parts) -> Vec<Mark> {
        self.labels
            .iter()
            .filter_map(|label| {
                let (affects, name) = Mark::part(label)?;
                let part = parts.part(&name).ok()?;
                Some(if affects {
                    Mark::Affects(part)
                } else {
                    Mark::Needs(part)
                })
            })
            .collect()
    }

    /// Whether this is plainly another work item than `item`: neither its title nor its
    /// description is the one TJ sent, as when `tj item resolve --created` named another. A
    /// person who changed only one of them changed the same work item.
    pub fn is_other_than(&self, item: &Item) -> bool {
        self.title != item.title.as_str()
            && !same_text(&self.description, &item.description.render())
    }

    /// Whether this is the work item TJ sent as `item`: the same title and description, which
    /// no tracker drops. Anything else is another work item, or one a person has changed since,
    /// which TJ doesn't overwrite.
    pub fn is_of(&self, item: &Item) -> bool {
        self.title == item.title.as_str()
            && same_text(&self.description, &item.description.render())
    }

    /// Check its fields against the repository's `parts`.
    pub fn check(self, parts: &Parts) -> Found {
        let mut gaps = Vec::new();
        let mut invalid = |field, value: &str| {
            gaps.push(Gap::Invalid {
                field,
                value: value.to_owned(),
            });
        };
        let title = Title::parse(&self.title)
            .map_err(|_| invalid(Field::Title, &self.title))
            .ok();
        let kind = match &self.kind {
            None => None,
            Some(Ok(kind)) => Some(*kind),
            Some(Err(name)) => {
                invalid(Field::Type, name);
                None
            }
        };
        let priority = match &self.priority {
            None => None,
            Some(text) => Priority::parse(text)
                .map_err(|_| invalid(Field::Priority, text))
                .ok(),
        };
        let mut affected = Vec::new();
        let mut needed = Vec::new();
        // A part's mark for a part the repository doesn't list is someone else's label.
        for label in &self.labels {
            let Some((affects, Ok(part))) =
                Mark::part(label).map(|(affects, name)| (affects, parts.part(&name)))
            else {
                continue;
            };
            if affects {
                affected.push(part);
            } else {
                needed.push(part);
            }
        }
        let broken = self
            .labels
            .iter()
            .any(|label| label.eq_ignore_ascii_case(Mark::BROKEN));
        if kind.is_none() && self.kind.is_none() {
            gaps.push(Gap::Missing(Field::Type));
        }
        if priority.is_none() && self.priority.is_none() {
            gaps.push(Gap::Missing(Field::Priority));
        }
        let affects = Affects::new(affected.into_iter().collect(), broken).ok();
        if affects.is_none() {
            gaps.push(Gap::Missing(Field::Affects));
        }
        let needs = Needs::new(needed.into_iter().collect());
        let sections = Sections::read(&self.description);
        gaps.extend(sections.gaps().iter().cloned());
        let description = sections.clone().description().ok();
        let state = if self.open {
            State::Open(self.created.clone())
        } else {
            State::Closed(self.created.clone())
        };
        match (title, kind, priority, affects, description) {
            (Some(title), Some(kind), Some(priority), Some(affects), Some(description))
                if gaps.is_empty() =>
            {
                Found::Complete(
                    Item::new(title, kind, priority, affects, needs, description).at(state),
                )
            }
            (_, kind, priority, affects, _) => {
                gaps.sort_by_key(Gap::field);
                Found::Incomplete(Incomplete {
                    state,
                    title: self.title,
                    kind,
                    priority,
                    affected: affects.map_or_default(|affects| affects.parts().clone()),
                    broken,
                    needs,
                    gaps,
                    sections,
                    description: self.description,
                })
            }
        }
    }
}

/// Whether two descriptions are the same text, as a tracker may store line endings or trailing
/// blank space differently from what was sent.
fn same_text(stored: &str, sent: &str) -> bool {
    let normalised = |text: &str| text.replace("\r\n", "\n").trim_end().to_owned();
    normalised(stored) == normalised(sent)
}

/// A work item read back from its tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// It has every field TJ requires.
    Complete(Item),
    /// It lacks a field, or holds one TJ doesn't accept.
    Incomplete(Incomplete),
}

/// A work item that lacks a field, or holds one TJ doesn't accept. It is readable, but has no
/// priority to compare, so it never blocks work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomplete {
    state: State,
    title: String,
    /// The fields TJ could read, which an edit keeps unless it gives others.
    kind: Option<Kind>,
    priority: Option<Priority>,
    affected: BTreeSet<Part>,
    broken: bool,
    needs: Needs,
    gaps: Vec<Gap>,
    /// What its description's sections hold.
    sections: Sections,
    description: String,
}

impl Incomplete {
    /// Where it is: open or closed in its tracker.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Its title, as the tracker holds it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Its kind, if it has one of TJ's.
    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    /// Its priority, if it has a valid one.
    pub fn priority(&self) -> Option<Priority> {
        self.priority
    }

    /// The listed parts it affects.
    pub fn affected(&self) -> &BTreeSet<Part> {
        &self.affected
    }

    /// Whether it is marked broken.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// The listed parts it needs, none when it marks none.
    pub fn needs(&self) -> &Needs {
        &self.needs
    }

    /// What its description's sections hold, each that TJ could read.
    pub fn sections(&self) -> &Sections {
        &self.sections
    }

    /// What it lacks, in the order of the fields.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Its description, as the tracker holds it, which completing it keeps as its details when
    /// it has no sections.
    pub fn description(&self) -> &str {
        &self.description
    }
}

/// What creating a work item needs besides the work item: values for the fields the
/// destination's settings declare, and the item to create it under. A work item read back has
/// neither, so they stay off [`Item`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Placement {
    fields: BTreeMap<FieldName, String>,
    parent: Option<Reference>,
}

/// The same field was supplied twice.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("field `{}` is supplied more than once", .0.as_str())]
pub struct DuplicateFieldError(pub FieldName);

impl Placement {
    /// Values for the declared `fields`, each given once, and the `parent`.
    pub fn new(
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
            fields: collected,
            parent,
        })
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
    /// The tracker created the item; finishing it, by reading it back and linking its parent,
    /// remains.
    Created {
        /// The item the tracker reported, with its address.
        item: Created,
        /// Why finishing it last failed.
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

/// One request to create a work item, persisted before the tracker is contacted. It owns its
/// unsent work item and placement. Its id is derived from everything it asks for, so repeating
/// the same request (after a lost reply, a restart or from another caller) finds the earlier
/// one; a caller may also choose a fresh id to ask again.
#[derive(Debug, Clone)]
pub struct Request {
    id: TypedUuid<Self>,
    destination: Destination,
    item: Item,
    placement: Placement,
    requested_at: DateTime<Utc>,
    progress: Progress,
}

impl TypedUuidKind for Request {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("item_request");
        TAG
    }
}

/// What a stored request holds, unchecked until [`Request::restore`].
#[derive(Debug, Clone)]
pub struct Recorded {
    /// The request's id.
    pub id: TypedUuid<Request>,
    /// Where the item is created.
    pub destination: Destination,
    /// The work item, unsent.
    pub item: Item,
    /// Its declared fields and parent.
    pub placement: Placement,
    /// When the request was first recorded.
    pub requested_at: DateTime<Utc>,
    /// What is known about it.
    pub progress: Progress,
}

impl Request {
    /// Parse a request id an earlier command printed; surrounding whitespace is ignored.
    pub fn parse_id(text: &str) -> Result<TypedUuid<Self>, IdError> {
        text.trim().parse().map_err(|source| IdError {
            text: text.to_owned(),
            source,
        })
    }

    /// The id of a request to create `item` at `destination` with `placement`. Every field
    /// counts, so any difference asks for another work item.
    pub fn id_for(
        destination: &Destination,
        item: &Item,
        placement: &Placement,
    ) -> TypedUuid<Self> {
        let mut canonical = String::new();
        let mut part = |text: &str| {
            canonical.push_str(&text.len().to_string());
            canonical.push(':');
            canonical.push_str(text);
        };
        part(destination.tracker.provider().as_str());
        part(destination.tracker.scope().as_str());
        part(&destination.detail);
        part(item.title.as_str());
        part(item.kind.as_str());
        part(item.priority.as_str());
        let marks = item.marks();
        part(&marks.len().to_string());
        for mark in &marks {
            part(&mark.to_string());
        }
        // The rendered description holds the problem, done when, design and details, each
        // under its own heading.
        part(&item.description.render());
        part(&placement.fields.len().to_string());
        for (name, value) in &placement.fields {
            part(name.as_str());
            part(value);
        }
        part(
            &placement
                .parent
                .as_ref()
                .map_or_default(ToString::to_string),
        );
        TypedUuid::from_untyped_uuid(Uuid::new_v5(&REQUESTS, canonical.as_bytes()))
    }

    /// A new request that has not contacted the tracker.
    pub fn new(
        id: TypedUuid<Self>,
        destination: Destination,
        item: Item,
        placement: Placement,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            destination,
            item: item.at(State::Unsent),
            placement,
            requested_at: now,
            progress: Progress::Requested { refusal: None },
        }
    }

    /// Rebuild a stored request. Its progress is replayed through the transitions live requests
    /// make, so a stored item outside the request's tracker is refused as it would be live.
    pub fn restore(recorded: Recorded) -> Result<Self, RestoreError> {
        let Recorded {
            id,
            destination,
            item,
            placement,
            requested_at,
            progress,
        } = recorded;
        let mut request = Self::new(id, destination, item, placement, requested_at);
        let refused = RestoreError::Transition;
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
                request.created_first(item).map_err(RestoreError::Scope)?;
                if let Some(reason) = pending {
                    request.stalled(&reason).map_err(refused)?;
                }
            }
            Progress::Complete { item } => {
                request.created_first(item).map_err(RestoreError::Scope)?;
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

    /// The work item it creates, unsent.
    pub fn item(&self) -> &Item {
        &self.item
    }

    /// Its declared fields and parent.
    pub fn placement(&self) -> &Placement {
        &self.placement
    }

    /// When the request was first recorded.
    pub fn requested_at(&self) -> DateTime<Utc> {
        self.requested_at
    }

    /// What is known about it.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// The work item, open in its tracker, once the request created it.
    pub fn created(&self) -> Option<Item> {
        self.progress
            .item()
            .map(|created| self.item.clone().at(State::Open(created.clone())))
    }

    fn refuse(&self, change: &'static str) -> TransitionError {
        TransitionError {
            state: self.progress.as_str(),
            change,
        }
    }

    /// Start an attempt. Persist this before sending anything to the tracker.
    fn attempt(&mut self, at: DateTime<Utc>) -> Result<(), TransitionError> {
        match self.progress {
            Progress::Requested { .. } => {
                self.progress = Progress::Attempted { at, detail: None };
                Ok(())
            }
            _ => Err(self.refuse("start an attempt")),
        }
    }

    /// The tracker established that the attempt created nothing.
    fn refused(&mut self, reason: &str) -> Result<(), TransitionError> {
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
    fn interrupted(&mut self, detail: &str) -> Result<(), TransitionError> {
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

    /// Record the item the tracker created, from its reply or its records. Finishing it
    /// remains.
    pub fn created_item(&mut self, item: Created) -> Result<(), Mismatch> {
        if !self.destination.tracker.contains(&item.reference) {
            return Err(Mismatch::Scope(ScopeError {
                item: item.reference,
                tracker: self.destination.tracker.clone(),
            }));
        }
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
        self.progress = Progress::Created {
            item,
            pending: None,
        };
        Ok(())
    }

    /// [`Self::created_item`] for a request known to have no item yet, so only the item's
    /// scope can be wrong.
    fn created_first(&mut self, item: Created) -> Result<(), ScopeError> {
        self.created_item(item).map_err(|error| match error {
            Mismatch::Scope(error) => error,
            Mismatch::Recorded { .. } => unreachable!("the request has no item yet"),
        })
    }

    /// Finishing failed after the item was created; it is retried on the next attempt.
    fn stalled(&mut self, reason: &str) -> Result<(), TransitionError> {
        match &mut self.progress {
            Progress::Created { pending, .. } => {
                *pending = Some(reason.to_owned());
                Ok(())
            }
            _ => Err(self.refuse("record a failed step")),
        }
    }

    /// Every later step finished.
    fn complete(&mut self) -> Result<(), TransitionError> {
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
/// changes the request holds it until its outcome is recorded, so only the changes its state
/// allows can be made.
#[derive(Debug)]
pub enum Step<'a> {
    /// An attempt has started: record it, then send the work item.
    Send(Sending<'a>),
    /// An attempt started at `at` may have reached the tracker, so its records must be searched.
    Search {
        /// When the attempt started.
        at: DateTime<Utc>,
        /// What interrupted it, when known.
        detail: Option<String>,
    },
    /// The item exists; read it back, add any field the tracker dropped, and link its parent.
    Finish(Finishing<'a>),
    /// Every step finished.
    Done,
}

const ATTEMPTED: &str = "a request being sent is attempted";
const CREATED: &str = "a request being finished is created";

/// A request whose attempt has started, for what the tracker replied to recording.
#[derive(Debug)]
pub struct Sending<'a>(&'a mut Request);

impl Sending<'_> {
    /// The request.
    pub fn request(&self) -> &Request {
        self.0
    }

    /// The tracker created `item`, which the request records; finishing it remains.
    pub fn created(self, item: Created) -> Result<(), ScopeError> {
        self.0.created_first(item)
    }

    /// The reply was lost, so what the attempt did is unknown; it stays attempted with `detail`.
    pub fn interrupted(self, detail: &str) {
        self.0.interrupted(detail).expect(ATTEMPTED);
    }

    /// The tracker created nothing, for `reason`, so another attempt may be made.
    pub fn refused(self, reason: &str) {
        self.0.refused(reason).expect(ATTEMPTED);
    }
}

/// A created request whose item is to be read back and linked to its parent.
#[derive(Debug)]
pub struct Finishing<'a> {
    request: &'a mut Request,
    item: Created,
}

impl Finishing<'_> {
    /// The created item.
    pub fn item(&self) -> &Created {
        &self.item
    }

    /// The work item as it was sent.
    pub fn sent(&self) -> &Item {
        &self.request.item
    }

    /// The item's parent, if it has one.
    pub fn parent(&self) -> Option<&Reference> {
        self.request.placement.parent.as_ref()
    }

    /// Finishing failed, for `reason`; it is retried on the next attempt.
    pub fn stalled(self, reason: &str) {
        self.request.stalled(reason).expect(CREATED);
    }

    /// Finishing succeeded, so the request is complete.
    pub fn finished(self) {
        self.request.complete().expect(CREATED);
    }
}

impl Request {
    /// The next step, starting an attempt at `now` when one may be made.
    pub fn step(&mut self, now: DateTime<Utc>) -> Step<'_> {
        match &self.progress {
            Progress::Requested { .. } => {
                self.attempt(now)
                    .expect("a request not yet sent can start an attempt");
                Step::Send(Sending(self))
            }
            Progress::Attempted { at, detail } => Step::Search {
                at: *at,
                detail: detail.clone(),
            },
            Progress::Created { item, .. } => {
                let item = item.clone();
                Step::Finish(Finishing {
                    request: self,
                    item,
                })
            }
            Progress::Complete { .. } => Step::Done,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        description::{DoneWhen, Problem},
        *,
    };

    /// A repository's parts for tests: `review`, `ci` and `items`.
    pub(crate) fn parts() -> Parts {
        Parts::new(["review", "ci", "items"].map(|name| part::Name::parse(name).unwrap()))
    }

    /// A complete work item called `title`.
    pub(crate) fn work(title: &str) -> Item {
        Item::new(
            Title::parse(title).unwrap(),
            Kind::Bug,
            Priority::P2,
            parts().affects(&["review"], false).unwrap(),
            parts().needs(&["ci"]).unwrap(),
            Description::new(
                Problem::new("Steps:\n1. Sign in").unwrap(),
                DoneWhen::new(&["It signs in"]).unwrap(),
                None,
                None,
            ),
        )
    }

    /// What a tracker holding exactly `item`, as `created`, reads back.
    pub(crate) fn holding(item: &Item, created: Created) -> Saved {
        Saved {
            created,
            open: true,
            title: item.title().as_str().to_owned(),
            kind: Some(Ok(item.kind())),
            priority: Some(item.priority().as_str().to_owned()),
            labels: item.marks().iter().map(ToString::to_string).collect(),
            description: item.description().render(),
            revision: None,
        }
    }

    fn destination() -> Destination {
        Destination::new(
            Selection::new("github", "github.com/paper/widget").unwrap(),
            "paper/widget",
        )
    }

    fn placement(parent: Option<&str>) -> Placement {
        Placement::new([], parent.map(|text| Reference::parse(text, None).unwrap())).unwrap()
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

    fn saved(labels: &[&str], priority: Option<&str>) -> Saved {
        Saved {
            created: item("7"),
            open: true,
            title: "Fix the login".to_owned(),
            kind: Some(Ok(Kind::Bug)),
            priority: priority.map(str::to_owned),
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
            description: work("Fix the login").description().render(),
            revision: None,
        }
    }

    /// `work("Fix the login")` needing `ci` and `items`.
    fn needing_two() -> Item {
        let item = work("Fix the login");
        Item {
            needs: parts().needs(&["ci", "items"]).unwrap(),
            ..item
        }
    }

    #[test]
    fn restoring_a_lost_need_keeps_the_needs_still_there() {
        let sent = needing_two();
        let saved = saved(&["affects:review", "needs:items"], Some("P2"));
        let lost = saved.lost(&sent, &parts());
        assert_eq!(lost, [Mark::Needs(parts().part("ci").unwrap())]);
        let restore = saved.restore(&lost, &parts());
        assert_eq!(restore.to_string(), "--needs ci --needs items");
        let reference = item("7").reference().clone();
        assert!(
            restore.advice(Some(&reference)).contains(
                "`tj item edit 'github:github.com/paper/widget:7' --needs ci --needs items`"
            ),
            "{}",
            restore.advice(Some(&reference))
        );
        let broken = saved.restore(&[Mark::Broken], &parts());
        assert_eq!(broken.to_string(), "--broken");
    }

    #[test]
    fn a_part_someone_put_in_place_of_a_sent_one_is_not_lost() {
        let sent = work("Fix the login");
        // Moved from `affects:review` to `affects:ci`: a person's change, not a lost mark.
        let saved = saved(&["affects:ci", "needs:ci"], Some("P2"));
        assert_eq!(saved.lost(&sent, &parts()), []);
        // A part the repository no longer lists can't be added back.
        let unlisted = Parts::new(["ci"].map(|name| part::Name::parse(name).unwrap()));
        let saved = Saved {
            labels: vec!["needs:ci".to_owned()],
            ..saved
        };
        assert_eq!(saved.lost(&sent, &unlisted), []);
        // Only `affects:` was replaced: a lost need still shows.
        let saved = Saved {
            labels: vec!["affects:ci".to_owned()],
            ..saved
        };
        assert_eq!(
            saved.lost(&sent, &parts()),
            [Mark::Needs(parts().part("ci").unwrap())]
        );
    }

    #[test]
    fn only_a_changed_title_and_description_together_make_another_work_item() {
        let sent = work("Fix the login");
        let saved = saved(&[], Some("P2"));
        assert!(!saved.is_other_than(&sent));
        let retitled = Saved {
            title: "Fix the sign-in".to_owned(),
            ..saved.clone()
        };
        assert!(!retitled.is_other_than(&sent));
        assert!(!retitled.is_of(&sent));
        let other = Saved {
            description: "Another work item".to_owned(),
            ..retitled
        };
        assert!(other.is_other_than(&sent));
    }

    #[test]
    fn titles_are_one_visible_line() {
        assert_eq!(Title::parse("  Fix it ").unwrap().as_str(), "Fix it");
        assert_eq!(Title::parse(" \t"), Err(TitleError::Empty));
        assert_eq!(Title::parse("one\ntwo"), Err(TitleError::Control));
    }

    #[test]
    fn kinds_are_bug_task_or_feature() {
        assert_eq!(Kind::parse("bug"), Ok(Kind::Bug));
        assert_eq!(Kind::parse("Feature"), Ok(Kind::Feature));
        let error = Kind::parse("Epic").unwrap_err();
        assert!(
            error.to_string().contains("Bug, Task or Feature"),
            "{error}"
        );
    }

    #[test]
    fn a_work_items_marks_name_its_parts_and_whether_it_is_broken() {
        let broken = Item::new(
            Title::parse("t").unwrap(),
            Kind::Bug,
            Priority::P1,
            parts().affects(&["review", "ci"], true).unwrap(),
            parts().needs(&["items"]).unwrap(),
            work("t").description().clone(),
        );
        let marks: Vec<String> = broken.marks().iter().map(ToString::to_string).collect();
        assert_eq!(
            marks,
            ["affects:ci", "affects:review", "needs:items", "broken"]
        );
        assert!(Mark::claims("needs:items", false, &parts()));
        assert!(Mark::claims("Broken", false, &parts()));
        assert!(!Mark::claims("needs:triage", false, &parts()));
        assert!(Mark::claims("Affects:Review", false, &parts()));
        assert!(!Mark::claims("Needs:Triage", false, &parts()));
        assert!(Mark::claims("P1", true, &parts()));
        assert!(!Mark::claims("P1", false, &parts()));
        assert!(!Mark::claims("good first issue", true, &parts()));
    }

    #[test]
    fn every_field_changes_a_requests_identity() {
        let id =
            |item: &Item, placement: &Placement| Request::id_for(&destination(), item, placement);
        let base = work("Fix the login");
        let first = id(&base, &placement(None));
        assert_eq!(first, id(&base, &placement(None)));
        let other = |change: fn(Item) -> Item| id(&change(base.clone()), &placement(None));
        let changed = [
            other(|item| Item {
                title: Title::parse("Other").unwrap(),
                ..item
            }),
            other(|item| Item {
                kind: Kind::Task,
                ..item
            }),
            other(|item| Item {
                priority: Priority::P1,
                ..item
            }),
            other(|item| Item {
                affects: parts().affects(&["ci"], false).unwrap(),
                ..item
            }),
            other(|item| Item {
                affects: parts().affects(&["review"], true).unwrap(),
                ..item
            }),
            other(|item| Item {
                needs: Needs::none(),
                ..item
            }),
            other(|item| {
                let description = Description::new(
                    item.description.problem().clone(),
                    item.description.done_when().clone(),
                    Some(description::Design::parse("designs/a.md").unwrap()),
                    item.description.details().cloned(),
                );
                Item {
                    description,
                    ..item
                }
            }),
            id(&base, &placement(Some("github:github.com/paper/widget:1"))),
            id(
                &base,
                &Placement::new(
                    [(FieldName::parse("kind").unwrap(), "bug".to_owned())],
                    None,
                )
                .unwrap(),
            ),
            Request::id_for(
                &Destination::new(
                    Selection::new("github", "github.com/paper/other").unwrap(),
                    "paper/other",
                ),
                &base,
                &placement(None),
            ),
        ];
        for different in changed {
            assert_ne!(first, different);
        }
        assert_eq!(
            first.to_string().parse::<TypedUuid<Request>>().unwrap(),
            first
        );
    }

    #[test]
    fn duplicate_fields_are_refused() {
        let name = FieldName::parse("kind").unwrap();
        assert!(
            Placement::new(
                [(name.clone(), "a".to_owned()), (name, "b".to_owned())],
                None
            )
            .is_err()
        );
        assert!(FieldName::parse("a=b").is_err());
    }

    fn request(parent: Option<&str>) -> Request {
        let item = work("Fix the login");
        let placement = placement(parent);
        Request::new(
            Request::id_for(&destination(), &item, &placement),
            destination(),
            item,
            placement,
            now(),
        )
    }

    fn sending(request: &mut Request) -> Sending<'_> {
        match request.step(now()) {
            Step::Send(sending) => sending,
            step => panic!("expected to send, got {step:?}"),
        }
    }

    fn finishing(request: &mut Request) -> Finishing<'_> {
        match request.step(now()) {
            Step::Finish(finishing) => finishing,
            step => panic!("expected to finish, got {step:?}"),
        }
    }

    #[test]
    fn an_attempt_is_recorded_before_its_outcome_and_a_refusal_allows_another() {
        let mut request = request(None);
        sending(&mut request).refused("HTTP 403");
        assert_eq!(
            request.progress(),
            &Progress::Requested {
                refusal: Some("HTTP 403".to_owned())
            }
        );
        let started = sending(&mut request);
        assert!(matches!(
            started.request().progress(),
            Progress::Attempted { detail: None, .. }
        ));
        started.interrupted("connection reset");
        // It may have reached the tracker, so it is searched for, not sent again.
        assert!(matches!(
            request.step(now()),
            Step::Search { at, detail: Some(detail) } if at == now() && detail == "connection reset"
        ));
        request.created_item(item("7")).unwrap();
        assert_eq!(request.progress().item(), Some(&item("7")));
        // Every created request is read back before it completes.
        finishing(&mut request).finished();
        assert!(matches!(request.progress(), Progress::Complete { .. }));
        assert_eq!(request.created().unwrap().state(), &State::Open(item("7")));
        // Recording the same item again is harmless; a different one is refused.
        request.created_item(item("7")).unwrap();
        assert!(matches!(
            request.created_item(item("8")),
            Err(Mismatch::Recorded { .. })
        ));
    }

    #[test]
    fn a_failed_finish_keeps_the_request_open_until_it_succeeds() {
        let mut request = request(Some("github:github.com/paper/widget:1"));
        sending(&mut request).created(item("9")).unwrap();
        let finish = finishing(&mut request);
        assert_eq!(
            finish.parent().map(ToString::to_string).as_deref(),
            Some("github:github.com/paper/widget:1")
        );
        finish.stalled("HTTP 502");
        assert_eq!(
            request.progress(),
            &Progress::Created {
                item: item("9"),
                pending: Some("HTTP 502".to_owned()),
            }
        );
        finishing(&mut request).finished();
        assert_eq!(request.progress(), &Progress::Complete { item: item("9") });
        assert!(matches!(request.step(now()), Step::Done));
    }

    #[test]
    fn an_item_outside_the_destination_scope_is_never_recorded() {
        let mut request = request(None);
        let elsewhere = Created::new(
            Reference::new("github", "github.com/paper/other", "3").unwrap(),
            None,
        );
        assert!(matches!(
            request.created_item(elsewhere),
            Err(Mismatch::Scope(_))
        ));
        assert!(request.absent().is_err());
    }

    #[test]
    fn a_printed_request_id_is_parsed_without_its_surrounding_whitespace() {
        let id = request(None).id();
        assert_eq!(Request::parse_id(&format!(" {id}\n")).unwrap(), id);
        let error = Request::parse_id("item-7").unwrap_err();
        assert_eq!(error.to_string(), "`item-7` is not an item request id");
    }

    #[test]
    fn a_stored_request_is_replayed_through_the_live_transitions() {
        let restore = |progress: Progress| {
            let base = request(None);
            Request::restore(Recorded {
                id: base.id(),
                destination: destination(),
                item: base.item().clone(),
                placement: placement(None),
                requested_at: now(),
                progress,
            })
        };
        for progress in [
            Progress::Requested { refusal: None },
            Progress::Requested {
                refusal: Some("HTTP 403".to_owned()),
            },
            Progress::Attempted {
                at: now(),
                detail: Some("reset".to_owned()),
            },
            Progress::Created {
                item: item("4"),
                pending: Some("HTTP 502".to_owned()),
            },
            Progress::Created {
                item: item("4"),
                pending: None,
            },
            Progress::Complete { item: item("4") },
        ] {
            let restored = restore(progress.clone()).expect("a reachable state");
            assert_eq!(restored.progress(), &progress);
            assert_eq!(restored.item(), &work("Fix the login"));
        }
        // An item outside the request's tracker is refused as it would be live.
        let elsewhere = Created::new(
            Reference::new("github", "github.com/paper/other", "4").unwrap(),
            None,
        );
        assert!(matches!(
            restore(Progress::Complete { item: elsewhere }),
            Err(RestoreError::Scope(_))
        ));
    }

    #[test]
    fn a_work_item_read_back_with_every_field_is_complete() {
        let found = saved(&["affects:review", "needs:ci", "bug-bash"], Some("P2")).check(&parts());
        assert_eq!(
            found,
            Found::Complete(work("Fix the login").at(State::Open(item("7"))))
        );
    }

    #[test]
    fn a_mark_in_another_case_is_the_part_it_names() {
        let found = saved(&["Affects:Review", "NEEDS:CI"], Some("P2")).check(&parts());
        assert_eq!(
            found,
            Found::Complete(work("Fix the login").at(State::Open(item("7"))))
        );
    }

    #[test]
    fn several_priority_labels_are_no_priority() {
        let labels = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(Priority::labelled(&labels(&["bug-bash"])), None);
        assert_eq!(
            Priority::labelled(&labels(&["p2", "team"])).as_deref(),
            Some("p2")
        );
        let both = Priority::labelled(&labels(&["P1", "team", "P3"]));
        let Found::Incomplete(incomplete) =
            saved(&["affects:review", "needs:ci"], both.as_deref()).check(&parts())
        else {
            panic!("expected an incomplete work item");
        };
        let gaps: Vec<String> = incomplete.gaps().iter().map(ToString::to_string).collect();
        assert_eq!(gaps, ["priority (`P1, P3`)"]);
    }

    #[test]
    fn an_incomplete_work_item_lists_each_gap() {
        let found = Saved {
            kind: Some(Err("Epic".to_owned())),
            open: false,
            description: "Old text".to_owned(),
            ..saved(&["affects:pins", "needs:triage", "broken"], Some("Urgent"))
        }
        .check(&parts());
        let Found::Incomplete(incomplete) = found else {
            panic!("expected an incomplete work item");
        };
        assert!(incomplete.is_broken());
        assert!(matches!(incomplete.state(), State::Closed(_)));
        assert_eq!(incomplete.description(), "Old text");
        let gaps: Vec<String> = incomplete.gaps().iter().map(ToString::to_string).collect();
        assert_eq!(
            gaps,
            [
                "type (`Epic`)",
                "priority (`Urgent`)",
                "affects",
                "problem",
                "done when"
            ]
        );
    }

    #[test]
    fn a_value_that_reads_back_changed_differs_and_a_dropped_one_does_not() {
        let sent = work("Fix the login");
        assert!(!saved(&["affects:review"], None).differs(&sent, &parts()));
        assert!(
            !saved(&["affects:review", "needs:ci", "team"], Some("P2")).differs(&sent, &parts())
        );
        assert!(saved(&["affects:review", "needs:ci"], Some("P1")).differs(&sent, &parts()));
        assert!(saved(&["affects:review", "affects:items"], Some("P2")).differs(&sent, &parts()));
        assert!(saved(&["affects:review", "broken"], Some("P2")).differs(&sent, &parts()));
        assert!(
            Saved {
                kind: Some(Ok(Kind::Feature)),
                ..saved(&["affects:review", "needs:ci"], Some("P2"))
            }
            .differs(&sent, &parts())
        );
        assert!(
            Saved {
                kind: Some(Err("Epic".to_owned())),
                ..saved(&[], None)
            }
            .differs(&sent, &parts())
        );
    }

    #[test]
    fn reading_back_finds_a_dropped_label_or_field() {
        let sent = work("Fix the login");
        assert!(saved(&["affects:review", "needs:ci"], Some("P2")).holds(&sent));
        assert!(!saved(&["affects:review"], Some("P2")).holds(&sent));
        assert!(!saved(&["affects:review", "needs:ci"], None).holds(&sent));
        assert!(
            !Saved {
                kind: None,
                ..saved(&["affects:review", "needs:ci"], Some("P2"))
            }
            .holds(&sent)
        );
    }
}
