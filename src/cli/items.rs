use std::{
    collections::{BTreeSet, HashMap},
    ops::ControlFlow,
    str::FromStr,
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use comfy_table::Table;
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use serde::Serialize;
use thiserror::Error;
use tj::{
    agents::relay,
    azure::{
        self, Boards,
        servers::{Approvals, Server},
    },
    domain::{
        client::Client,
        item::{
            Created, Field, FieldError, FieldName, Found, Gap, Incomplete, Item, Kind, Placement,
            Progress, Request, Revision, State, Title,
            assignment::{self, Assignee},
            description::{Description, Design, DesignError, Details, DoneWhen, Problem},
            ports::{CheckError, Listed, Requests, Tracker},
            service::{CreateError, Outcome, Resolution, ResolveError},
        },
        lane::judgement::{Call, Door},
        owner::Owner,
        part::{Needs, Part, Parts},
        priority::Priority,
        session::{Handle, Host},
        tracker::Reference,
    },
    escape::StrExt as _,
    folders::Folders,
    gates::{
        items::duplicates::{self, Difference, Doubt},
        pull_requests::overlap,
    },
    github::issues::Issues,
    ipc::runtime::Runtime,
    project::{self, Purpose, design, items, parts::Settings},
    session::{
        open::Session,
        presence::{Presence, Snapshot},
    },
    sqlite::{Store, sessions::AssignError},
    worktree::Worktree,
};

use super::{
    Invocation, Service, TableExt as _,
    lane::{Reply, SessionExt as _},
    sessions,
};

/// Item commands. The approved Azure DevOps servers are in `azure.toml` in TJ's settings
/// folder.
#[derive(Args)]
pub(crate) struct Items {
    #[command(subcommand)]
    command: Command,
}

impl Items {
    /// The answer to a judgement that a create gives.
    pub(super) fn reply(&self) -> Option<&Reply> {
        match &self.command {
            Command::Create { reply, .. } => Some(reply),
            _ => None,
        }
    }
}

/// A work item's fields, as `item create` and `item edit` take them. Each is checked where it
/// is read; the parts are checked against the repository's, on its main branch.
#[derive(Args)]
pub(crate) struct FieldArgs {
    /// What the work item is called.
    #[arg(long)]
    title: Option<String>,
    /// What kind of work it is: Bug, Task or Feature.
    #[arg(long = "type", value_name = "TYPE", value_parser = Kind::parse)]
    kind: Option<Kind>,
    /// How soon its work comes: P1, P2 or P3.
    #[arg(long, value_parser = Priority::parse)]
    priority: Option<Priority>,
    /// A part of this repository it breaks or changes, one of those `.tjentic/config.toml`
    /// lists in `parts`. Repeat for each.
    #[arg(long = "affects", value_name = "PART")]
    affects: Vec<String>,
    /// Whether the parts it affects are broken now. `--broken=false` removes the mark.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
    broken: Option<bool>,
    /// A part its work depends on. Repeat for each, or give `none`.
    #[arg(long = "needs", value_name = "PART")]
    needs: Vec<String>,
    /// What is wrong.
    #[arg(long)]
    problem: Option<String>,
    /// A result that finishes it, on one line. Repeat for each.
    #[arg(long = "done-when", value_name = "LINE")]
    done_when: Vec<String>,
    /// The path of its accepted design on the main branch, such as designs/NAME/design.md, or
    /// `none` to remove it.
    #[arg(long, value_name = "PATH")]
    design: Option<DesignArg>,
    /// Anything else.
    #[arg(long)]
    details: Option<String>,
    /// Retired: a work item's description is its problem, when it is done and its details.
    #[arg(long, hide = true)]
    description: Option<String>,
    /// Retired, as `--description`.
    #[arg(long, hide = true)]
    description_file: Option<String>,
}

/// A `--design` argument: a design's path, or `none`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesignArg(Option<Design>);

impl DesignArg {
    /// The design, or `None` to remove it.
    pub(crate) fn into_inner(self) -> Option<Design> {
        self.0
    }
}

impl FromStr for DesignArg {
    type Err = DesignError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim() == Design::NONE {
            Ok(Self(None))
        } else {
            Design::parse(text).map(|design| Self(Some(design)))
        }
    }
}

/// Who gave the fields, which says how a missing one is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spelling {
    /// `tj item`'s options, such as `--done-when`.
    Command,
    /// The `create_item` tool's arguments, such as `done_when`.
    Tool,
}

/// Fields a work item needs were not given.
#[derive(Debug, Error)]
#[error("a work item needs every field: give {}", .0.join(", "))]
pub(crate) struct MissingError(Vec<&'static str>);

/// A work item's fields as a command or tool gives them: the kind, priority and design already
/// checked, the parts and text checked once the repository's parts are known.
#[derive(Debug, Clone, Default)]
pub(crate) struct Given {
    pub(crate) title: Option<String>,
    pub(crate) kind: Option<Kind>,
    pub(crate) priority: Option<Priority>,
    pub(crate) affects: Vec<String>,
    pub(crate) broken: Option<bool>,
    pub(crate) needs: Vec<String>,
    pub(crate) problem: Option<String>,
    pub(crate) done_when: Vec<String>,
    /// A design to record, or `none` to remove it.
    pub(crate) design: Option<DesignArg>,
    pub(crate) details: Option<String>,
}

impl TryFrom<FieldArgs> for Given {
    type Error = anyhow::Error;

    fn try_from(args: FieldArgs) -> Result<Self> {
        if args.description.is_some() || args.description_file.is_some() {
            bail!(
                "--description was replaced by the work item's fields: give --problem, \
                 --done-when for each result that finishes it, and --details for anything else"
            );
        }
        Ok(Self {
            title: args.title,
            kind: args.kind,
            priority: args.priority,
            affects: args.affects,
            broken: args.broken,
            needs: args.needs,
            problem: args.problem,
            done_when: args.done_when,
            design: args.design,
            details: args.details,
        })
    }
}

impl Given {
    /// A new work item of these fields, every one of which must be given, with its parts among
    /// `parts`. `keep`, such as an earlier description, ends the details, or is all of them when
    /// none are given.
    fn complete(self, parts: &Parts, spelling: Spelling, keep: Option<&str>) -> Result<Item> {
        let mut missing = Vec::new();
        let mut need = |absent: bool, command, tool| {
            if absent {
                missing.push(match spelling {
                    Spelling::Command => command,
                    Spelling::Tool => tool,
                });
            }
        };
        need(self.title.is_none(), "--title", "title");
        need(self.kind.is_none(), "--type", "type");
        need(self.priority.is_none(), "--priority", "priority");
        need(self.affects.is_empty(), "--affects", "affects");
        need(
            self.needs.is_empty(),
            "--needs (or `--needs none`)",
            "needs (or [\"none\"])",
        );
        need(self.problem.is_none(), "--problem", "problem");
        need(self.done_when.is_empty(), "--done-when", "done_when");
        let (Some(title), Some(kind), Some(priority), Some(problem)) =
            (self.title, self.kind, self.priority, self.problem)
        else {
            return Err(MissingError(missing).into());
        };
        if !missing.is_empty() {
            return Err(MissingError(missing).into());
        }
        let details = match (
            self.details.as_deref().and_then(Details::new),
            keep.and_then(Details::new),
        ) {
            (Some(given), Some(kept)) => {
                Details::new(&format!("{}\n\n{}", given.as_str(), kept.as_str()))
            }
            (given, kept) => given.or(kept),
        };
        Ok(Item::new(
            Title::parse(&title)?,
            kind,
            priority,
            parts.affects(&self.affects, self.broken.unwrap_or(false))?,
            parts.needs(&self.needs)?,
            Description::new(
                Problem::new(&problem)?,
                DoneWhen::new(&self.done_when)?,
                self.design.and_then(DesignArg::into_inner),
                details,
            ),
        ))
    }

    /// These fields, with each one not given taken from what `incomplete` holds: its title,
    /// any of its fields TJ could read, and its sections when it has them.
    fn filling(self, incomplete: &Incomplete) -> Self {
        let names = |parts: &BTreeSet<Part>| parts.iter().map(ToString::to_string).collect();
        let needs = if self.needs.is_empty() {
            let needs: Vec<String> = names(incomplete.needs().parts());
            if needs.is_empty() {
                vec![Needs::NONE.to_owned()]
            } else {
                needs
            }
        } else {
            self.needs
        };
        let sections = incomplete.sections();
        Self {
            title: self.title.or_else(|| Some(incomplete.title().to_owned())),
            kind: self.kind.or(incomplete.kind()),
            priority: self.priority.or(incomplete.priority()),
            affects: if self.affects.is_empty() {
                names(incomplete.affected())
            } else {
                self.affects
            },
            broken: self.broken.or(Some(incomplete.is_broken())),
            needs,
            problem: self.problem.or_else(|| {
                sections
                    .problem()
                    .map(|problem| problem.as_str().to_owned())
            }),
            done_when: if self.done_when.is_empty() {
                sections
                    .done_when()
                    .map_or_default(|done_when| done_when.lines().to_vec())
            } else {
                self.done_when
            },
            design: self.design.or_else(|| {
                sections
                    .design()
                    .map(|design| DesignArg(Some(design.clone())))
            }),
            details: self.details.or_else(|| {
                sections
                    .details()
                    .map(|details| details.as_str().to_owned())
            }),
        }
    }

    /// `item` with these fields in place of its own, its parts among `parts`.
    fn onto(self, item: &Item, parts: &Parts) -> Result<Item> {
        let description = item.description();
        let affects = if self.affects.is_empty() {
            let names: Vec<&str> = item.affects().parts().iter().map(Part::as_str).collect();
            parts.affects(&names, self.broken.unwrap_or(item.affects().is_broken()))?
        } else {
            parts.affects(
                &self.affects,
                self.broken.unwrap_or(item.affects().is_broken()),
            )?
        };
        Ok(Item::new(
            match self.title {
                Some(title) => Title::parse(&title)?,
                None => item.title().clone(),
            },
            self.kind.unwrap_or(item.kind()),
            self.priority.unwrap_or(item.priority()),
            affects,
            if self.needs.is_empty() {
                item.needs().clone()
            } else {
                parts.needs(&self.needs)?
            },
            Description::new(
                match self.problem {
                    Some(problem) => Problem::new(&problem)?,
                    None => description.problem().clone(),
                },
                if self.done_when.is_empty() {
                    description.done_when().clone()
                } else {
                    DoneWhen::new(&self.done_when)?
                },
                match self.design {
                    Some(design) => design.into_inner(),
                    None => description.design().cloned(),
                },
                match self.details {
                    Some(details) => Details::new(&details),
                    None => description.details().cloned(),
                },
            ),
        )
        .at(item.state().clone()))
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create a work item once in the tracker the current folder's project selects, with every
    /// field: --title, --type, --priority, --affects, --needs, --problem and --done-when.
    Create {
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
        /// Reuse this UUID for retries. A different UUID allows an identical second item.
        #[arg(long, value_parser = Request::parse_id)]
        request_id: Option<TypedUuid<Request>>,
        #[command(flatten)]
        fields: Box<FieldArgs>,
        /// A field the destination declares, as NAME=VALUE.
        #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_declared)]
        declared: Vec<(FieldName, String)>,
        /// The item to create this one under: an id, `#id`, a URL or `provider:scope:id`.
        #[arg(long)]
        parent: Option<String>,
        /// The session that does its work: `self` for the session that runs this, one such as
        /// claude:UUID, which TJ then tells, or `none` when no session has it yet. Left out, TJ
        /// creates nothing and lists the sessions running here.
        #[arg(long)]
        owner: Option<String>,
        /// An item this one is like, and how this one differs from it, which TJ adds to its
        /// details. Repeat for each item TJ names when it refuses a likely duplicate.
        #[arg(long, value_name = "ITEM=WHY")]
        differs: Vec<Differs>,
        #[command(flatten)]
        reply: Reply,
    },
    /// List the tracker's open items, however each was filed, with the session on this machine
    /// that owns each.
    List {
        /// Only the items no session on this machine owns.
        #[arg(long)]
        unowned: bool,
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
    },
    /// Change a work item's fields. One without TJ's fields needs every field, and keeps its
    /// old text as its details; one with them changes only the fields given.
    Edit {
        /// The work item: an id, `#id`, a URL or `provider:scope:id`.
        item: String,
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
        #[command(flatten)]
        fields: FieldArgs,
    },
    /// Show a work item's fields, or what it lacks.
    Show {
        /// The work item: an id, `#id`, a URL or `provider:scope:id`.
        item: String,
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
    },
    /// Show an item of the current folder's worktree: its owner, each transfer with its
    /// recipient and lane, its pull request waits and each notice's receipt.
    Status(super::handoff::StatusArgs),
    /// Approve an Azure DevOps Server collection to receive your Azure credential.
    Allow {
        /// The collection URL, as a project's tracker `url` names it.
        url: String,
    },
    /// Record what inspecting the tracker established about an unresolved request.
    Resolve {
        /// The unresolved request's id, as the failed create reported it.
        #[arg(value_parser = Request::parse_id)]
        request: TypedUuid<Request>,
        /// The request created this item.
        #[arg(long, required_unless_present = "absent", conflicts_with = "absent")]
        created: Option<String>,
        /// The request created nothing, so repeating it sends it again.
        #[arg(long)]
        absent: bool,
        /// The project's name for the destination the request was sent to, when it selects
        /// several, which TJ reads the item from before recording it.
        #[arg(long, requires = "created")]
        tracker: Option<String>,
    },
}

/// The argument is not `NAME=VALUE` with a field name and a non-empty value.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum AssignmentError {
    /// It has no `=`, or nothing after it.
    #[error("`{0}` is not NAME=VALUE")]
    Form(String),
    /// The name is not a field name.
    #[error(transparent)]
    Name(FieldError),
}

/// The field and value a `--field NAME=VALUE` argument gives.
fn parse_declared(text: &str) -> Result<(FieldName, String), AssignmentError> {
    let (name, value) = text
        .split_once('=')
        .filter(|(_, value)| !value.is_empty())
        .ok_or_else(|| AssignmentError::Form(text.to_owned()))?;
    let name = FieldName::parse(name).map_err(AssignmentError::Name)?;
    Ok((name, value.to_owned()))
}

/// An item a new one is like and how the new one differs, as a command or tool gives them: the
/// item is read once its tracker is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Differs {
    pub(crate) item: String,
    pub(crate) why: String,
}

/// A `--differs` argument is not `ITEM=WHY`.
#[derive(Debug, Error)]
#[error("`{0}` is not ITEM=WHY, such as '#42=It covers Windows only'")]
pub(crate) struct DiffersError(String);

impl FromStr for Differs {
    type Err = DiffersError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (item, why) = text
            .split_once('=')
            .ok_or_else(|| DiffersError(text.to_owned()))?;
        Ok(Self {
            item: item.to_owned(),
            why: why.to_owned(),
        })
    }
}

/// A request as the item commands print it.
#[derive(Serialize)]
struct Printed<'a> {
    request: String,
    state: &'static str,
    destination: String,
    title: &'a str,
    parent: Option<String>,
    url: Option<&'a str>,
    /// The reference of the request's item, once it has one.
    #[serde(flatten)]
    item: Option<PrintedReference<'a>>,
    /// How `create` established the item.
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<&'static str>,
    /// The project's name for the destination `create` used.
    #[serde(skip_serializing_if = "Option::is_none")]
    tracker: Option<&'a str>,
    /// What the item lacks of the fields TJ sent, when a repeat finished it without them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
    /// The session that owns the item `create` filed, or `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    /// How that session hears of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    told: Option<&'static str>,
    /// What is open on the files the item names, when the session that filed it owns it.
    #[serde(skip_serializing_if = "Option::is_none")]
    overlapping: Option<String>,
    /// The items `create` found like the one it filed, where the repository only warns of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    /// What the caller does next, when the request is not complete or its item lacks a field.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

/// An item's reference, field by field.
#[derive(Serialize)]
struct PrintedReference<'a> {
    #[serde(rename = "ref")]
    reference: String,
    provider: &'a str,
    scope: &'a str,
    native_id: &'a str,
}

impl<'a> Printed<'a> {
    fn new(request: &'a Request) -> Self {
        let item = request.progress().item();
        Self {
            request: request.id().to_string(),
            state: request.progress().as_str(),
            destination: request.destination().to_string(),
            title: request.item().title().as_str(),
            parent: request.placement().parent().map(ToString::to_string),
            url: item.and_then(Created::url),
            item: item.map(|item| {
                let reference = item.reference();
                PrintedReference {
                    reference: reference.to_string(),
                    provider: reference.provider().as_str(),
                    scope: reference.scope().as_str(),
                    native_id: reference.native_id().as_str(),
                }
            }),
            outcome: None,
            tracker: None,
            missing: Vec::new(),
            owner: None,
            told: None,
            overlapping: None,
            warning: None,
            next: None,
        }
    }

    fn line(&self) -> String {
        serde_json::to_string(self).expect("a printed request serializes")
    }
}

/// A work item as `show` and `edit` print it: every field, or what it lacks.
#[derive(Serialize)]
struct Shown {
    #[serde(rename = "ref")]
    reference: String,
    url: Option<String>,
    state: &'static str,
    title: String,
    complete: bool,
    broken: bool,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    affects: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    needs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    done_when: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    design: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<String>,
    /// What an incomplete work item lacks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
}

impl Shown {
    fn state(state: &State) -> (&'static str, Option<&Created>) {
        match state {
            State::Unsent => ("unsent", None),
            State::Open(created) => ("open", Some(created)),
            State::Closed(created) => ("closed", Some(created)),
        }
    }

    fn complete(item: &Item) -> Self {
        let (state, created) = Self::state(item.state());
        let names = |parts: &BTreeSet<Part>| parts.iter().map(ToString::to_string).collect();
        let description = item.description();
        Self {
            reference: created.map_or_default(|created| created.reference().to_string()),
            url: created.and_then(Created::url).map(str::to_owned),
            state,
            title: item.title().as_str().to_owned(),
            complete: true,
            broken: item.affects().is_broken(),
            kind: Some(item.kind().as_str()),
            priority: Some(item.priority().as_str()),
            affects: Some(names(item.affects().parts())),
            needs: Some(names(item.needs().parts())),
            problem: Some(description.problem().as_str().to_owned()),
            done_when: Some(description.done_when().lines().to_vec()),
            design: description.design().map(ToString::to_string),
            details: description
                .details()
                .map(|details| details.as_str().to_owned()),
            missing: Vec::new(),
        }
    }

    /// What an incomplete work item lacks, beside every field it could read, so an edit that
    /// replaces a list can give the parts it still has.
    fn incomplete(item: &Incomplete) -> Self {
        let (state, created) = Self::state(item.state());
        let names = |parts: &BTreeSet<Part>| parts.iter().map(ToString::to_string).collect();
        let sections = item.sections();
        Self {
            reference: created.map_or_default(|created| created.reference().to_string()),
            url: created.and_then(Created::url).map(str::to_owned),
            state,
            title: item.title().to_owned(),
            complete: false,
            broken: item.is_broken(),
            kind: item.kind().map(Kind::as_str),
            priority: item.priority().map(Priority::as_str),
            affects: (!item.affected().is_empty()).then(|| names(item.affected())),
            needs: Some(names(item.needs().parts())),
            problem: sections
                .problem()
                .map(|problem| problem.as_str().to_owned()),
            done_when: sections
                .done_when()
                .map(|done_when| done_when.lines().to_vec()),
            design: sections.design().map(ToString::to_string),
            details: sections
                .details()
                .map(|details| details.as_str().to_owned()),
            missing: item.gaps().iter().map(ToString::to_string).collect(),
        }
    }

    fn line(&self) -> String {
        serde_json::to_string(self).expect("a shown work item serializes")
    }
}

/// An approval as `allow` prints it.
#[derive(Serialize)]
struct Approved<'a> {
    approved: &'a str,
    file: String,
}

/// What the caller can do after a failed create.
#[ext(CreateErrorExt)]
impl CreateError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::NotCreated { .. } => Some(
                "Nothing was created; repeat the same request once the cause is fixed.".to_owned(),
            ),
            // The attempt was sent, so the tracker may hold an item the request has not recorded.
            Self::Unresolved { request, .. } | Self::Scope { request, .. } => Some(format!(
                "Check the tracker. Run `tj item resolve {request} --created <ref>` if the item exists, or `tj item resolve {request} --absent` after confirming the original write created nothing."
            )),
            Self::Search { .. } => {
                Some("Repeat the same request once the tracker can be reached.".to_owned())
            }
            Self::Finish { .. } => Some(
                "Repeat the same request to retry only reading it back and linking its parent."
                    .to_owned(),
            ),
            // Worded for the command's `--field` and the tool's `fields` alike.
            Self::Check(CheckError::Missing { usage, .. }) => Some(format!(
                "Nothing was sent; repeat the request with the fields {}.",
                usage
                    .iter()
                    .map(|usage| format!("`{usage}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            Self::Check(
                CheckError::Unconfirmed { .. }
                | CheckError::Unread { .. }
                | CheckError::Credential { .. },
            ) => Some(
                "Nothing was sent; repeat the same request once the cause is fixed.".to_owned(),
            ),
            _ => None,
        }
    }

    /// The error, its causes, what the caller can do, then `after`.
    fn explained(&self, after: &str) -> anyhow::Error {
        let error = self.to_string_full();
        match self.hint() {
            Some(hint) => anyhow::anyhow!("{error}. {hint}{after}"),
            None if after.is_empty() => anyhow::anyhow!(error),
            None => anyhow::anyhow!("{error}.{after}"),
        }
    }
}

/// The adapter for `tracker`, a project's selected destination: the project's settings choose
/// it at run time.
pub(crate) fn adapter(
    tracker: project::Tracker,
    credential: azure::Credential,
    approvals: &Approvals,
) -> Result<Box<dyn Tracker>> {
    Ok(match tracker {
        project::Tracker::GitHub {
            repository,
            priority,
        } => Box::new(Issues::new(repository, priority)),
        project::Tracker::Azure(settings) => {
            Box::new(Boards::new(*settings, credential, || approvals.servers())?)
        }
    })
}

/// Where work items are, for one command run from a folder: the repository's parts, its
/// tracker and the project's name for it.
struct Place {
    worktree: Worktree,
    parts: Parts,
    name: String,
    tracker: Box<dyn Tracker>,
}

impl Place {
    /// The tracker the project of the invocation's folder selects as `tracker`, for `purpose`,
    /// and the parts its main branch lists.
    fn open(
        invocation: &Invocation,
        tracker: Option<&str>,
        purpose: Purpose,
        credential: azure::Credential,
    ) -> Result<Self> {
        let directory = invocation.directory()?;
        let project::Destination { name, tracker } =
            project::Destination::select_for(directory, tracker, purpose)?;
        let worktree = Worktree::discover(directory)?;
        let parts = Settings::read(&worktree)?.parts().clone();
        let approvals = Approvals::new(invocation.folders.config()?);
        let tracker = adapter(tracker, credential, &approvals)?;
        Ok(Self {
            worktree,
            parts,
            name,
            tracker,
        })
    }

    /// The item `text` names in this tracker.
    fn reference(&self, text: &str) -> Result<Reference> {
        Ok(Reference::parse(
            text,
            Some(self.tracker.destination().tracker()),
        )?)
    }

    /// `item` as people write it in this tracker.
    fn short(&self, item: &Reference) -> String {
        item.short(Some(self.tracker.destination().tracker()))
    }

    /// Ask the repository's `[gates.items.duplicates]` gate whether `item` may be filed, given how it
    /// `differs` from the items it is like. Returns what to warn of. A request `keyed` by a
    /// UUID its caller chose needs another once its details change.
    fn doubt(
        &self,
        item: &Item,
        differs: &[Difference],
        spelling: Spelling,
        keyed: bool,
        now: DateTime<Utc>,
    ) -> Result<Option<String>> {
        let tracker = self.tracker.as_ref();
        match Doubt::check(item, differs, tracker, &self.worktree, now) {
            Ok(doubt) => Ok(doubt.map(|doubt| match doubt {
                Doubt::Alike(_) => format!(
                    "{doubt}. If it is the same work, add what is new there and close this one"
                ),
                Doubt::Unsearched(_) => doubt.to_string_full(),
            })),
            Err(duplicates::CheckError::Refused(Doubt::Alike(alike))) => {
                let named: Vec<String> =
                    alike.iter().map(|alike| self.short(alike.item())).collect();
                let differs = match spelling {
                    Spelling::Command => named
                        .iter()
                        .map(|item| format!("--differs '{item}=WHY'"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    Spelling::Tool => {
                        let named: Vec<String> = named
                            .iter()
                            .map(|item| format!("\"{item}\": \"WHY\""))
                            .collect();
                        format!("`differs`: {{{}}}", named.join(", "))
                    }
                };
                let another = match spelling {
                    _ if !keyed => "",
                    Spelling::Command => ", with another --request-id",
                    Spelling::Tool => ", with another `request_id`",
                };
                bail!(
                    "nothing was created: {}. If it is the same work, add what is new there, and \
                     reopen it if it is closed. If it is other work, send this again{another} and \
                     say how it differs, which TJ writes in the new item: {differs}",
                    Doubt::Alike(alike)
                )
            }
            Err(error) => Err(anyhow::Error::new(error).context("nothing was created")),
        }
    }

    /// The work item `item` names, as its tracker holds it now, and the revision it was read
    /// at, where the tracker keeps one.
    fn found(&self, item: &str) -> Result<(Reference, Found, Option<Revision>)> {
        let reference = self.reference(item)?;
        let saved = self.tracker.read(&reference)?;
        let revision = saved.revision;
        Ok((reference, saved.check(&self.parts), revision))
    }

    /// Refuse `item`'s design unless it is on the main branch.
    fn committed(&self, item: &Item) -> Result<()> {
        if let Some(path) = item.description().design() {
            design::committed(&self.worktree, path)?;
        }
        Ok(())
    }
}

/// An item to create, as `item create`'s arguments or the `create_item` tool name it.
pub(crate) struct Creation {
    /// The project's name for the destination, when it selects several.
    pub(crate) tracker: Option<String>,
    /// The request's UUID, which retries reuse.
    pub(crate) request_id: Option<TypedUuid<Request>>,
    /// The work item's fields.
    pub(crate) given: Given,
    /// How the caller names the fields.
    pub(crate) spelling: Spelling,
    /// Values for the fields the destination declares.
    pub(crate) declared: Vec<(FieldName, String)>,
    /// The item to create this one under, as `Reference::parse` reads it.
    pub(crate) parent: Option<String>,
    /// Who does its work, as `Assignee::parse` reads it.
    pub(crate) owner: Option<String>,
    /// The session that creates it, if one does, as its client names it.
    pub(crate) filer: Option<Handle>,
    /// The items it is like, and how it differs from each.
    pub(crate) differs: Vec<Differs>,
    /// Its agent's answer about who does the work and on which lane, for an item of its own.
    pub(crate) reply: Reply,
}

/// The session that owns an item to create, checked before anything is sent.
struct Recipient {
    handle: Handle,
    /// How it hears of the item; `None` when it files the item itself.
    told: Option<&'static str>,
    /// Whether an app's chat shows it, which can't yet change its model for the item.
    is_chat: bool,
}

impl Recipient {
    /// The session `owner` names, or `None` for no session. Without a name, or with one of a
    /// session TJ hasn't recorded, the refusal lists the sessions running in `worktree`'s
    /// repository.
    fn resolve(
        owner: Option<&str>,
        filer: Option<Handle>,
        spelling: Spelling,
        store: &mut Store,
        worktree: &Worktree,
        invocation: &Invocation,
    ) -> Result<Option<Self>> {
        let folders = &invocation.folders;
        let field = match spelling {
            Spelling::Command => "--owner",
            Spelling::Tool => "`owner`",
        };
        let Some(owner) = owner else {
            bail!(
                "nothing was created: say who does this item's work with {field}: `self` for \
                 this session, `none` when no session has it yet, or the session that has it. \
                 Running in this repository:\n{}",
                sessions::open_here(store, worktree, folders, filer)?
            );
        };
        let handle = match Assignee::parse(owner)? {
            Assignee::Nobody => return Ok(None),
            Assignee::Caller => filer.with_context(|| {
                format!("nothing was created: no session runs this, so {field} can't be `self`")
            })?,
            Assignee::Session(handle) => handle,
        };
        if filer == Some(handle) {
            return Ok(Some(Self {
                handle,
                told: None,
                is_chat: false,
            }));
        }
        let Some(session) = store.session(handle)? else {
            bail!(
                "nothing was created: TJ has no record of session {handle}. It records a new Codex \
                 session only once that closes. Running in this repository:\n{}",
                sessions::open_here(store, worktree, folders, filer)?
            );
        };
        if session.parent().is_some() {
            bail!(
                "nothing was created: session {handle} is a subagent, which does one task and \
                 takes no item. Running in this repository:\n{}",
                sessions::open_here(store, worktree, folders, filer)?
            );
        }
        let told = if watched(handle, folders)? {
            "TJ shows it in the running session"
        } else {
            match (handle.client(), Snapshot::read(folders, filer).of(&session)) {
                (Client::Claude, Presence::Running) => {
                    "the session runs without `tj watch`, so it is told only once that runs or it \
                     is next opened with tj recover: tell the user now"
                }
                (Client::Codex, Presence::Running) => {
                    "TJ can't reach a running Codex session yet: it is told when next opened with \
                     tj recover, so tell the user now"
                }
                (_, Presence::Outside) => {
                    "the session is open outside TJ: it is told when next opened with tj recover, \
                     so tell the user now"
                }
                (_, Presence::Unknown) => {
                    "TJ can't tell whether the session runs: it is told when next opened with tj \
                     recover, so tell the user now"
                }
                (_, Presence::Closed) => {
                    "the session is closed: it is told when next opened with tj recover"
                }
            }
        };
        Ok(Some(Self {
            handle,
            told: Some(told),
            is_chat: relay::shows(&session),
        }))
    }

    /// Give this session the item `request` created, unless it has it already. Returns how it
    /// hears of the item, `None` when it has heard or there is nothing to tell it.
    fn take(
        &self,
        store: &mut Store,
        request: &Request,
        filer: Option<Handle>,
        worktree: &Worktree,
        host: Option<&Host>,
        now: DateTime<Utc>,
    ) -> Result<Option<&'static str>> {
        let Some(created) = request.progress().item() else {
            return Ok(None);
        };
        if filer == Some(self.handle) {
            // A new Codex thread is recorded only once it exits, so it may have no record yet.
            store.register_in_host(self.handle, worktree.root(), host, now)?;
        }
        let title = request.item().title();
        let assignment = assignment::Assignment::filed(
            request.id(),
            created,
            title,
            self.handle,
            filer,
            (!self.is_chat).then_some(now),
        );
        let sent = store.assign(&assignment, now).with_context(|| {
            format!(
                "{} exists, but TJ couldn't give it to {}: once that is fixed, repeat this \
                 request, which creates no second item",
                created.reference(),
                self.handle
            )
        })?;
        // A repeat says it for as long as the message waits: the first answer may be lost.
        let waits = match assignment.message() {
            Some(message) if !sent => store
                .pending_messages(self.handle)?
                .iter()
                .any(|pending| pending.id() == message.id()),
            _ => sent,
        };
        Ok(self.told.filter(|_| waits))
    }
}

/// Whether a `tj watch` runs for the Claude session `handle`, on the caller's own Claude profile.
fn watched(handle: Handle, folders: &Folders) -> Result<bool> {
    if handle.client() != Client::Claude {
        return Ok(false);
    }
    let Ok(profile) = folders.claude() else {
        return Ok(false);
    };
    Ok(Service::at(folders.state()?).subscribed(&Owner::new(
        Client::Claude,
        profile.to_path_buf(),
        handle.native_id(),
    )?)?)
}

impl Creation {
    /// Create this item once, in the tracker the project of the invocation's folder selects,
    /// and describe the request as one line of JSON. For an item of its own, a session's agent is
    /// first asked who does the work and on which lane, which creates nothing.
    pub(crate) fn create(
        self,
        invocation: &Invocation,
        credential: azure::Credential,
        clock: impl Fn() -> DateTime<Utc>,
    ) -> Result<String> {
        let Self {
            tracker,
            request_id,
            given,
            spelling,
            declared,
            parent,
            owner,
            filer,
            differs,
            reply,
        } = self;
        // Resolve the destination and check the work item before recording anything.
        let place = Place::open(invocation, tracker.as_deref(), Purpose::Write, credential)?;
        let differs = differs
            .iter()
            .map(|named| Ok(Difference::new(place.reference(&named.item)?, &named.why)?))
            .collect::<Result<Vec<_>>>()?;
        let differences: Vec<String> = differs
            .iter()
            .map(|named| {
                format!(
                    "Differs from {}: {}",
                    place.short(named.item()),
                    named.why()
                )
            })
            .collect();
        let item = given.complete(&place.parts, spelling, Some(&differences.join("\n\n")))?;
        place.committed(&item)?;
        let parent = parent
            .as_deref()
            .map(|text| place.reference(text))
            .transpose()?;
        let placement = Placement::new(declared, parent)?;
        let folders = &invocation.folders;
        let mut store = Runtime::of(folders.state()?).store()?;
        let session = filer
            .map(|named| Session::calling(named, folders, &mut store))
            .transpose()?;
        let filer = session.as_ref().map(Session::conversation);
        let mut recipient = Recipient::resolve(
            owner.as_deref(),
            filer,
            spelling,
            &mut store,
            &place.worktree,
            invocation,
        )?;
        let (host, now) = (invocation.context.host(), clock());
        let id = request_id
            .unwrap_or_else(|| Request::id_for(place.tracker.destination(), &item, &placement));
        // Every refusal comes before the question of its lane, since the answer couldn't help.
        let warning = if is_sent(&mut store, id)? {
            None
        } else {
            // What the tracker would refuse anyway is said before the search, which takes seconds.
            place
                .tracker
                .check(&item, &placement)
                .map_err(|error| CreateError::Check(error).explained(""))?;
            let doubt = place.doubt(&item, &differs, spelling, request_id.is_some(), now);
            // The same request, sent by another caller during the search, would be refused for the
            // very item it created. That caller holds the requests until it is recorded.
            if matches!(doubt, Ok(None)) || {
                let _guard = store.exclusive()?;
                !is_sent(&mut store, id)?
            } {
                doubt?
            } else {
                None
            }
        };
        let mut taken = None;
        let own = recipient.as_ref().is_some_and(|own| own.told.is_none());
        let judges = session
            .as_ref()
            .filter(|session| own && !session.is_in_app(&invocation.context));
        match judges {
            Some(session) => {
                let request = store.request(id)?;
                let created = request
                    .as_ref()
                    .and_then(|request| request.progress().item());
                let owner = match created {
                    Some(created) => store.item_owner(created.reference())?,
                    None => None,
                };
                // One it has already was judged as it took it, or needs no judging again.
                if reply.judgement().is_some() || owner != filer {
                    if let (None, Some(created), Some(owner)) = (reply.judgement(), created, owner)
                    {
                        let item = created.reference().clone();
                        return Err(AssignError::Owned { item, owner }.into());
                    }
                    let call = Call::new(Door::Item, [id.to_string().as_str()]);
                    let title = item.title().as_str();
                    match session.take_on(invocation, &mut store, title, None, call, &reply)? {
                        ControlFlow::Break(asked) => return Ok(asked),
                        ControlFlow::Continue(answered) => taken = Some((session, answered)),
                    }
                }
            }
            None if reply.judgement().is_some() => bail!(
                "nothing was created: only an item this session would own has a judgement to answer"
            ),
            None => {}
        }
        // A tab's session takes the item as it opens.
        if taken.as_ref().is_some_and(|(_, taken)| taken.opens_a_tab()) {
            recipient = None;
        }
        let submitted = item.submit(
            &mut store,
            place.tracker.as_ref(),
            &place.parts,
            placement,
            Some(id),
            clock,
        );
        // An item that couldn't be finished exists all the same, so its owner gets it first.
        let mut given = None;
        if let (Err(CreateError::Finish { request, .. }), Some(recipient)) =
            (&submitted, &recipient)
            && let Some(request) = store.request(*request)?
        {
            given = recipient
                .take(&mut store, &request, filer, &place.worktree, host, now)?
                .map(|told| format!(" {} has the item: {told}.", recipient.handle));
        }
        let Outcome {
            request,
            source,
            lacks,
        } = submitted.map_err(|error| {
            // A repeat of a request already sent isn't compared again, so this says it now.
            let also = warning
                .as_ref()
                .map_or_default(|warning| format!(" Also, {warning}."));
            error.explained(&format!("{}{also}", given.unwrap_or_default()))
        })?;
        let told = match &recipient {
            Some(recipient) => {
                recipient.take(&mut store, &request, filer, &place.worktree, host, now)?
            }
            None => None,
        };
        // Whoever owns it now: a repeat with no owner leaves the one it has.
        let owner = match request.progress().item() {
            Some(created) => owned(&mut store)?.remove(created.reference()),
            None => None,
        };
        let mut next: Vec<String> = Vec::new();
        if !lacks.is_empty() {
            next.push(Gap::ADVICE.to_owned());
        }
        if let (Some((session, taken)), Some(created)) = (taken, request.progress().item()) {
            let item = created.reference();
            let name = items::name(item, place.worktree.root());
            let action = Some(items::DO.to_owned());
            let said = taken.finish(session, invocation, &mut store, name, action);
            next.push(said.with_context(|| {
                format!(
                    "{item} exists: once this is fixed, repeat the call, which creates no second \
                     item"
                )
            })?);
        }
        let overlapping = match request.progress().item() {
            Some(created) if filer.is_some() && owner == filer => overlap::on_take(
                &place.worktree,
                &format!(
                    "{}\n{}",
                    request.item().title().as_str(),
                    request.item().description().render()
                ),
                std::slice::from_ref(created.reference()),
                None,
            ),
            _ => None,
        };
        Ok(Printed {
            owner: Some(
                owner.map_or_else(|| Assignee::NOBODY.to_owned(), |owner| owner.to_string()),
            ),
            told,
            overlapping,
            warning,
            outcome: Some(source.as_str()),
            tracker: Some(&place.name),
            next: (!next.is_empty()).then(|| next.join(" ")),
            missing: lacks.iter().map(ToString::to_string).collect(),
            ..Printed::new(&request)
        }
        .line())
    }
}

/// Whether the request `id` was sent to its tracker, so a repeat finishes it.
fn is_sent(store: &mut Store, id: TypedUuid<Request>) -> Result<bool> {
    Ok(store.request(id)?.is_some_and(|request| request.is_sent()))
}

/// The session that owns each item one does.
fn owned(store: &mut Store) -> Result<HashMap<Reference, Handle>> {
    Ok(store
        .items()?
        .into_iter()
        .filter_map(|linked| linked.owner().map(|owner| (linked.item, owner)))
        .collect())
}

/// The `open` items, each with the session that owns it, or only those none owns when
/// `unowned`, an item to a row, and how many of all have no owner. `caller` is the session that
/// asks.
fn owners(
    open: &[Listed],
    store: &mut Store,
    folders: &Folders,
    caller: Option<Handle>,
    unowned: bool,
) -> Result<String> {
    let owned = owned(store)?;
    let snapshot = Snapshot::read(folders, caller);
    let mut table = Table::new();
    table.set_header(["item", "title", "owner", "state", "session"]);
    let mut without = 0;
    for listed in open {
        let reference = listed.item.reference();
        let owner = owned.get(reference);
        without += usize::from(owner.is_none());
        if unowned && owner.is_some() {
            continue;
        }
        let [name, state, handle] = match owner {
            None => ["none".to_owned(), String::new(), String::new()],
            Some(handle) => {
                let session = store
                    .session(*handle)?
                    .with_context(|| format!("session {handle} is not registered"))?;
                [
                    sessions::name(&session, folders),
                    snapshot.of(&session).as_str().to_owned(),
                    handle.to_string(),
                ]
            }
        };
        table.add_row([
            format!("#{}", reference.native_id().as_str()),
            listed.title.clone(),
            name,
            state,
            handle,
        ]);
    }
    let count = format!(
        "{} open, {without} with no owner on this machine",
        open.len()
    );
    let text = if table.is_empty() {
        count
    } else {
        format!("{}\n\n{count}", table.aligned())
    };
    Ok(text.for_terminal())
}

impl Items {
    /// Whether this creates an item, which asks the repository's gates.
    pub(super) fn creates(&self) -> bool {
        matches!(self.command, Command::Create { .. })
    }

    /// Run the command against TJ's store, from the folder the invocation runs in.
    pub(crate) fn run(
        self,
        invocation: &Invocation,
        credential: azure::Credential,
        clock: impl Fn() -> DateTime<Utc>,
    ) -> Result<()> {
        let state = invocation.folders.state()?;
        let approvals = Approvals::new(invocation.folders.config()?);
        let line = match self.command {
            Command::Status(args) => return super::handoff::status(&args, invocation),
            Command::Create {
                tracker,
                request_id,
                fields,
                declared,
                parent,
                owner,
                differs,
                reply,
            } => Creation {
                tracker,
                request_id,
                given: Given::try_from(*fields)?,
                spelling: Spelling::Command,
                declared,
                parent,
                owner,
                filer: invocation.caller.conversation(),
                differs,
                reply,
            }
            .create(invocation, credential, clock)?,
            Command::List { unowned, tracker } => {
                let place = Place::open(invocation, tracker.as_deref(), Purpose::Read, credential)?;
                let open = place.tracker.open()?;
                owners(
                    &open,
                    &mut Runtime::of(state).store()?,
                    &invocation.folders,
                    invocation.caller.conversation(),
                    unowned,
                )?
            }
            Command::Edit {
                item,
                tracker,
                fields,
            } => {
                let given = Given::try_from(fields)?;
                // Only a design the edit gives is checked, so an item whose design has since
                // left the main branch can still have its other fields changed.
                let designed = given.design.is_some();
                let place =
                    Place::open(invocation, tracker.as_deref(), Purpose::Write, credential)?;
                let (reference, found, revision) = place.found(&item)?;
                let edited = match found {
                    Found::Complete(item) => given.onto(&item, &place.parts)?,
                    // An item without TJ's fields keeps those it has, the sections that read
                    // among them, and needs the rest. Text without TJ's sections is kept as the
                    // details.
                    Found::Incomplete(incomplete) => {
                        // A design that doesn't read is given again or removed, never dropped.
                        // The section's text is kept under the details below.
                        let unreadable = incomplete.gaps().iter().any(|gap| {
                            matches!(
                                gap,
                                Gap::Invalid {
                                    field: Field::Design,
                                    ..
                                }
                            )
                        });
                        if unreadable && given.design.is_none() {
                            bail!(
                                "{reference}'s design can't be read: give --design PATH, or \
                                 --design none to remove it; the section's text is kept under \
                                 Details"
                            );
                        }
                        // Text without TJ's sections is kept whole, and the text of a section
                        // that doesn't read is kept too, so nothing is dropped unasked.
                        let sections = incomplete.sections();
                        let unread = sections.unread();
                        let keep = if sections.is_headed() {
                            unread.as_deref()
                        } else {
                            Some(incomplete.description())
                        };
                        given
                            .filling(&incomplete)
                            .complete(&place.parts, Spelling::Command, keep)
                            .with_context(|| {
                                format!(
                                    "{reference} lacks {}",
                                    incomplete
                                        .gaps()
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            })?
                            .at(incomplete.state().clone())
                    }
                };
                if designed {
                    place.committed(&edited)?;
                }
                place
                    .tracker
                    .edit(&reference, &edited, &place.parts, revision)?;
                Shown::complete(&edited).line()
            }
            Command::Show { item, tracker } => {
                let place = Place::open(invocation, tracker.as_deref(), Purpose::Read, credential)?;
                match place.found(&item)?.1 {
                    Found::Complete(item) => Shown::complete(&item).line(),
                    Found::Incomplete(item) => Shown::incomplete(&item).line(),
                }
            }
            Command::Allow { url } => {
                let server = Server::parse(&url)?;
                approvals.approve(&server)?;
                serde_json::to_string(&Approved {
                    approved: server.url(),
                    file: approvals.file().display().to_string(),
                })
                .expect("an approval serializes")
            }
            Command::Resolve {
                request: id,
                created,
                absent,
                tracker,
            } => {
                let mut store = Runtime::of(state).store()?;
                let resolution = match (created, absent) {
                    (Some(text), false) => {
                        let saved = store.request(id)?.ok_or(ResolveError::Unknown(id))?;
                        let reference =
                            Reference::parse(&text, Some(saved.destination().tracker()))?;
                        // A mistyped item, once recorded, can't be corrected, so it is read
                        // first, in the tracker the request was sent to.
                        let unconfirmed = || {
                            format!(
                                "TJ reads {reference} before recording it, in {}, where item \
                                 request {id} was sent: run this in its project, naming that \
                                 tracker with --tracker if the project selects several",
                                saved.destination()
                            )
                        };
                        let place =
                            Place::open(invocation, tracker.as_deref(), Purpose::Read, credential)
                                .with_context(unconfirmed)?;
                        if place.tracker.destination() != saved.destination() {
                            bail!(unconfirmed());
                        }
                        place.tracker.read(&reference).with_context(|| {
                            format!("{reference} can't be recorded for item request {id}")
                        })?;
                        let url = text.starts_with("https://") || text.starts_with("http://");
                        Resolution::Created(Created::new(reference, url.then_some(text)))
                    }
                    _ => Resolution::Absent,
                };
                let request = tj::domain::item::service::resolve(&mut store, id, resolution)?;
                Printed {
                    next: matches!(request.progress(), Progress::Created { .. }).then(|| {
                        "Repeat the original create request to read it back, and to link its parent \
                         if it has one."
                            .to_owned()
                    }),
                    ..Printed::new(&request)
                }
                .line()
            }
        };
        println!("{line}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_argument_says_which_part_is_wrong() {
        let (name, value) = parse_declared("team=Web=App").unwrap();
        assert_eq!(name.as_str(), "team");
        assert_eq!(value, "Web=App");
        for text in ["team", "team="] {
            assert_eq!(
                parse_declared(text),
                Err(AssignmentError::Form(text.to_owned()))
            );
        }
        let error = parse_declared("a b=c").unwrap_err();
        assert!(matches!(error, AssignmentError::Name(_)));
        assert!(error.to_string().contains("is not a field name"), "{error}");
    }

    #[test]
    fn a_missing_field_is_named_with_the_value_it_takes() {
        let error = CreateError::Check(CheckError::Missing {
            tracker: "Azure Boards",
            usage: vec!["area=<a|b>".to_owned(), "team=<value>".to_owned()],
        });
        assert_eq!(
            error.hint().as_deref(),
            Some(
                "Nothing was sent; repeat the request with the fields `area=<a|b>`, \
                 `team=<value>`."
            )
        );
    }
}
