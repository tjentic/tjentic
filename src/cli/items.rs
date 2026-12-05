use std::{io::Read, path::PathBuf, str::FromStr};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use serde::Serialize;
use thiserror::Error;
use tj::{
    azure::{
        self, Boards,
        servers::{Approvals, Server},
    },
    domain::{
        item::{
            Created, Draft, FieldError, FieldName, Progress, Request, Title,
            ports::{CheckError, Requests, Tracker},
            service::{self, CreateError, Outcome, Resolution, ResolveError},
        },
        tracker::Reference,
    },
    github::issues::Issues,
    project,
    sqlite::Store,
};

use super::Invocation;

/// Item commands. The approved Azure DevOps servers are in `azure.toml` in TJ's settings
/// folder.
#[derive(Args)]
pub(crate) struct Items {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
pub(crate) struct Description {
    /// The item's description, as plain text.
    #[arg(long, conflicts_with = "description_file")]
    description: Option<String>,
    /// Read the description from a file, or `-` for standard input.
    #[arg(long)]
    description_file: Option<PathBuf>,
}

impl Description {
    /// The description `text`, given in full.
    pub(crate) fn text(text: String) -> Self {
        Self {
            description: Some(text),
            description_file: None,
        }
    }

    fn read(self) -> Result<String> {
        match (self.description, self.description_file) {
            (Some(text), _) => Ok(text),
            (None, Some(path)) if path.as_os_str() == "-" => {
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .context("cannot read the description from standard input")?;
                Ok(text)
            }
            (None, Some(path)) => std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read the description from {}", path.display())),
            (None, None) => Ok(String::new()),
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create an item once in the tracker the current folder's project selects.
    Create {
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
        /// What the new item is called.
        #[arg(long)]
        title: String,
        /// Reuse this UUID for retries. A different UUID allows an identical second item.
        #[arg(long, value_parser = Request::parse_id)]
        request_id: Option<TypedUuid<Request>>,
        #[command(flatten)]
        description: Description,
        /// A field the destination declares, as NAME=VALUE.
        #[arg(long = "field", value_name = "NAME=VALUE")]
        fields: Vec<Assignment>,
        /// The item to create this one under: an id, `#id`, a URL or `provider:scope:id`.
        #[arg(long)]
        parent: Option<String>,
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
    },
}

/// A `--field NAME=VALUE` argument.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Assignment {
    name: FieldName,
    value: String,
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

impl Assignment {
    /// Parse `NAME=VALUE`.
    fn parse(text: &str) -> Result<Self, AssignmentError> {
        let (name, value) = text
            .split_once('=')
            .filter(|(_, value)| !value.is_empty())
            .ok_or_else(|| AssignmentError::Form(text.to_owned()))?;
        Ok(Self {
            name: FieldName::parse(name).map_err(AssignmentError::Name)?,
            value: value.to_owned(),
        })
    }
}

impl FromStr for Assignment {
    type Err = AssignmentError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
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
    /// What the caller does next, when the request is not complete.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<&'static str>,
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
            title: request.draft().title().as_str(),
            parent: request.draft().parent().map(ToString::to_string),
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
            next: None,
        }
    }

    fn line(&self) -> String {
        serde_json::to_string(self).expect("a printed request serializes")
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
            Self::Link { .. } => {
                Some("Repeat the same request to retry only the parent link.".to_owned())
            }
            // Worded for the command's `--field` and the tool's `fields` alike.
            Self::Check(CheckError::Missing { usage, .. }) => Some(format!(
                "Nothing was sent; repeat the request with the fields {}.",
                usage
                    .iter()
                    .map(|usage| format!("`{usage}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            Self::Check(CheckError::Unconfirmed { .. } | CheckError::Credential { .. }) => Some(
                "Nothing was sent; repeat the same request once the cause is fixed.".to_owned(),
            ),
            _ => None,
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
        project::Tracker::GitHub { repository } => Box::new(Issues::new(repository)),
        project::Tracker::Azure(settings) => {
            Box::new(Boards::new(*settings, credential, || approvals.servers())?)
        }
    })
}

/// An item to create, as `item create`'s arguments or the `create_item` tool name it.
pub(crate) struct Creation {
    /// The project's name for the destination, when it selects several.
    pub(crate) tracker: Option<String>,
    /// What the new item is called.
    pub(crate) title: String,
    /// The request's UUID, which retries reuse.
    pub(crate) request_id: Option<TypedUuid<Request>>,
    /// The item's description, read only once the destination and title are known good.
    pub(crate) description: Description,
    /// Values for the fields the destination declares.
    pub(crate) fields: Vec<(FieldName, String)>,
    /// The item to create this one under, as `Reference::parse` reads it.
    pub(crate) parent: Option<String>,
}

impl Creation {
    /// Create this item once, in the tracker the project of the invocation's folder selects,
    /// and describe the request as one line of JSON.
    pub(crate) fn create(
        self,
        invocation: &Invocation,
        credential: azure::Credential,
        clock: impl Fn() -> DateTime<Utc>,
    ) -> Result<String> {
        let Self {
            tracker,
            title,
            request_id,
            description,
            fields,
            parent,
        } = self;
        // Resolve the destination and check the draft before recording anything.
        let project::Destination { name, tracker } =
            project::Destination::select(invocation.directory()?, tracker.as_deref())?;
        let title = Title::parse(&title)?;
        let description = description.read()?;
        let approvals = Approvals::new(invocation.folders.config()?);
        let tracker = adapter(tracker, credential, &approvals)?;
        let parent = parent
            .as_deref()
            .map(|text| Reference::parse(text, Some(tracker.destination().tracker())))
            .transpose()?;
        let draft = Draft::new(title, &description, fields, parent)?;
        let Outcome { request, source } = service::create(
            &mut Store::open(invocation.folders.state()?)?,
            tracker.as_ref(),
            draft,
            request_id,
            clock,
        )
        // The error, its causes, then what the caller can do.
        .map_err(|error| match error.hint() {
            Some(hint) => anyhow::anyhow!("{}. {hint}", error.to_string_full()),
            None => error.into(),
        })?;
        Ok(Printed {
            outcome: Some(source.as_str()),
            tracker: Some(&name),
            ..Printed::new(&request)
        }
        .line())
    }
}

impl Items {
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
                title,
                request_id,
                description,
                fields,
                parent,
            } => Creation {
                tracker,
                title,
                request_id,
                description,
                fields: fields
                    .into_iter()
                    .map(|field| (field.name, field.value))
                    .collect(),
                parent,
            }
            .create(invocation, credential, clock)?,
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
            } => {
                let mut store = Store::open(state)?;
                let resolution = match (created, absent) {
                    (Some(text), false) => {
                        let saved = store.request(id)?.ok_or(ResolveError::Unknown(id))?;
                        let reference =
                            Reference::parse(&text, Some(saved.destination().tracker()))?;
                        let url = text.starts_with("https://") || text.starts_with("http://");
                        Resolution::Created(Created::new(reference, url.then_some(text)))
                    }
                    _ => Resolution::Absent,
                };
                let request = service::resolve(&mut store, id, resolution)?;
                Printed {
                    next: matches!(request.progress(), Progress::Created { .. })
                        .then_some("Repeat the original create request to link its parent."),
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
        let assignment: Assignment = "team=Web=App".parse().unwrap();
        assert_eq!(assignment.name.as_str(), "team");
        assert_eq!(assignment.value, "Web=App");
        for text in ["team", "team="] {
            assert_eq!(
                text.parse::<Assignment>(),
                Err(AssignmentError::Form(text.to_owned()))
            );
        }
        let error = "a b=c".parse::<Assignment>().unwrap_err();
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
