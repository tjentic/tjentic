use std::{
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use tj_listener::{
    azure::{self, Boards, Servers},
    domain::{
        item::{
            Created, Draft, FieldName, Progress, Request, RequestId, Title,
            ports::{CheckError, Requests, Tracker},
            service::{self, CreateError, Outcome, Resolution, ResolveError, Unresolved},
        },
        tracker::Reference,
    },
    github::issues::Issues,
    project::{self, Destination},
    sqlite::Store,
};

/// Item commands, with the user's TJ configuration folder.
#[derive(Args)]
pub(crate) struct Items {
    /// TJ's configuration folder, holding the approved Azure DevOps servers in `azure.toml`
    /// (`tj` passes it).
    #[arg(long)]
    config: Option<PathBuf>,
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
    /// Create an item once in the tracker the project at --directory selects.
    Create {
        /// A directory in the project's Git worktree (`tj item` passes the current one).
        #[arg(long)]
        directory: PathBuf,
        /// The project's name for the destination, when it selects several.
        #[arg(long)]
        tracker: Option<String>,
        /// The item's title.
        #[arg(long)]
        title: String,
        /// Reuse this UUID for retries. A different UUID allows an identical second item.
        #[arg(long)]
        request_id: Option<String>,
        #[command(flatten)]
        description: Description,
        /// A field the destination declares, as NAME=VALUE.
        #[arg(long = "field", value_name = "NAME=VALUE")]
        fields: Vec<String>,
        /// The item to create this one under: an id, `#id`, a URL or `provider:scope:id`.
        #[arg(long)]
        parent: Option<String>,
    },
    /// Approve an Azure DevOps Server collection to receive your Azure credential.
    Allow {
        /// The collection URL, as a project's tracker `url` names it.
        url: String,
    },
    /// Record what inspecting the tracker established about an unresolved request.
    Resolve {
        /// The unresolved request's id, as the failed create reported it.
        request: String,
        /// The request created this item.
        #[arg(long, required_unless_present = "absent", conflicts_with = "absent")]
        created: Option<String>,
        /// The request created nothing, so repeating it sends it again.
        #[arg(long)]
        absent: bool,
    },
}

/// Credentials the entry point read from the environment.
pub(crate) struct Credentials {
    /// An Azure DevOps personal access token (`AZURE_DEVOPS_EXT_PAT`).
    pub(crate) azure_pat: Option<String>,
}

fn field(text: &str) -> Result<(FieldName, String)> {
    let (name, value) = text
        .split_once('=')
        .filter(|(_, value)| !value.is_empty())
        .with_context(|| format!("`{text}` is not NAME=VALUE"))?;
    Ok((FieldName::parse(name)?, value.to_owned()))
}

fn reference_json(item: &Reference) -> Value {
    json!({
        "ref": item.to_string(), "provider": item.provider().as_str(),
        "scope": item.scope().as_str(), "native_id": item.native_id().as_str(),
    })
}

fn request_json(request: &Request) -> Value {
    let item = request.progress().item();
    let mut value = json!({
        "request": request.id().to_string(),
        "state": request.progress().as_str(),
        "destination": request.destination().to_string(),
        "title": request.draft().title().as_str(),
        "parent": request.draft().parent().map(ToString::to_string),
        "url": item.and_then(Created::url),
    });
    if let Some(item) = item
        && let (Value::Object(fields), Value::Object(reference)) =
            (&mut value, reference_json(item.reference()))
    {
        fields.extend(reference);
    }
    value
}

/// Explain what the caller can do next, after the domain's account of what happened.
fn guidance(error: CreateError) -> anyhow::Error {
    let hint = match &error {
        CreateError::NotCreated { .. } => {
            Some("Nothing was created; repeat the same request once the cause is fixed.".to_owned())
        }
        CreateError::Unresolved { request, reason } => Some(match reason {
            Unresolved::Inspect { .. } => format!(
                "Check the tracker. Run `tj item resolve {request} --created <ref>` if the item exists, or `tj item resolve {request} --absent` after confirming the original write created nothing."
            ),
            Unresolved::Search(_) => {
                "Repeat the same request once the tracker can be reached.".to_owned()
            }
        }),
        CreateError::Link { .. } => {
            Some("Repeat the same request to retry only the parent link.".to_owned())
        }
        CreateError::Check(CheckError::Unconfirmed { .. } | CheckError::Credential { .. }) => {
            Some("Nothing was sent; repeat the same request once the cause is fixed.".to_owned())
        }
        _ => None,
    };
    match hint {
        // The domain's message already names its cause, so the source chain is not repeated.
        Some(hint) => anyhow::anyhow!("{error}. {hint}"),
        None => anyhow::Error::new(error),
    }
}

fn create<T: Tracker>(
    store: &mut Store,
    tracker: &T,
    draft: Draft,
    selected: &str,
    request_id: Option<RequestId>,
    clock: &dyn Fn() -> DateTime<Utc>,
) -> Result<Value> {
    let Outcome { request, source } =
        service::create(store, tracker, draft, request_id, clock).map_err(guidance)?;
    let mut value = request_json(&request);
    if let Value::Object(fields) = &mut value {
        fields.insert("outcome".to_owned(), source.as_str().into());
        fields.insert("tracker".to_owned(), selected.into());
    }
    Ok(value)
}

pub(crate) fn run(
    state: &Path,
    Items { config, command }: Items,
    credentials: Credentials,
    clock: &dyn Fn() -> DateTime<Utc>,
) -> Result<()> {
    let servers_file = config.map(|folder| folder.join("azure.toml"));
    let output = match command {
        Command::Create {
            directory,
            tracker,
            title,
            request_id,
            description,
            fields,
            parent,
        } => {
            // Resolve the destination and check the draft before recording anything.
            let Destination { name, tracker } = project::select(&directory, tracker.as_deref())?;
            let fields = fields
                .iter()
                .map(|text| field(text))
                .collect::<Result<Vec<_>>>()?;
            let title = Title::parse(&title)?;
            let request_id = request_id.as_deref().map(RequestId::parse).transpose()?;
            let description = description.read()?;
            let draft = |selection| -> Result<Draft> {
                let parent = parent
                    .as_deref()
                    .map(|text| Reference::parse(text, Some(selection)))
                    .transpose()?;
                Ok(Draft::new(title, &description, fields, parent)?)
            };
            match tracker {
                project::Tracker::GitHub { repository } => {
                    let issues = Issues::new(&repository)?;
                    let draft = draft(issues.destination().tracker())?;
                    create(
                        &mut Store::open(state)?,
                        &issues,
                        draft,
                        &name,
                        request_id,
                        clock,
                    )?
                }
                project::Tracker::Azure(settings) => {
                    let credential = match credentials.azure_pat {
                        Some(pat) => azure::Credential::Pat(pat),
                        None => azure::Credential::AzureCli,
                    };
                    let servers = match &servers_file {
                        Some(file) => Servers::read(file)?,
                        None => Servers::default(),
                    };
                    let boards = Boards::new(settings, credential, &servers)?;
                    let draft = draft(boards.destination().tracker())?;
                    create(
                        &mut Store::open(state)?,
                        &boards,
                        draft,
                        &name,
                        request_id,
                        clock,
                    )?
                }
            }
        }
        Command::Allow { url } => {
            let file = servers_file.context("--config is required to approve a server")?;
            let mut servers = Servers::read(&file)?;
            let approved = servers.allow(&url)?.to_owned();
            servers
                .write(&file)
                .with_context(|| format!("could not write {}", file.display()))?;
            json!({ "approved": approved, "file": file.display().to_string() })
        }
        Command::Resolve {
            request,
            created,
            absent,
        } => {
            let id = RequestId::parse(&request)?;
            let mut store = Store::open(state)?;
            let resolution = match (created, absent) {
                (Some(text), false) => {
                    let saved = store.request(id)?.ok_or(ResolveError::Unknown(id))?;
                    let reference = Reference::parse(&text, Some(saved.destination().tracker()))?;
                    let url = text.starts_with("https://") || text.starts_with("http://");
                    Resolution::Created(Created::new(reference, url.then_some(text)))
                }
                _ => Resolution::Absent,
            };
            let request = service::resolve(&mut store, id, resolution)?;
            let mut value = request_json(&request);
            if matches!(request.progress(), Progress::Created { .. })
                && let Value::Object(fields) = &mut value
            {
                fields.insert(
                    "next".to_owned(),
                    "Repeat the original create request to link its parent.".into(),
                );
            }
            value
        }
    };
    println!("{output}");
    Ok(())
}
