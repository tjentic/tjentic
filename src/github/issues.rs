//! GitHub Issues as an item tracker, through the authenticated GitHub CLI.

use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};

use chrono::{DateTime, SecondsFormat, Utc};
use http::StatusCode;
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use thiserror::Error;

use super::api::{self, Failure, Rejection, RequestError, Response};
use crate::domain::{
    forge::Repository,
    item::{
        Created, Destination, Item, Kind, Mark, Placement, PriorityPlace, Revision, Saved,
        ports::{
            Cause, CheckError, EditError, FindError, LinkError, ListError, Listed, MarkedError,
            NotCreated, PriorityFieldError, ReadError, SendError, Tracker,
        },
    },
    part::Parts,
    priority::Priority,
    tracker::{self, Provider, Reference, Selection},
};

const TRACKER: &str = "GitHub";
const TITLE_LIMIT: usize = 256;
/// The most characters GitHub takes in an issue's body.
const BODY_LIMIT: usize = 65_536;
/// The name of the owner's issue field that holds a work item's priority.
const PRIORITY: &str = "Priority";
/// The colour of a label TJ creates.
const LABEL_COLOUR: &str = "ededed";

/// Creates GitHub issues in one repository, as the GitHub CLI's authenticated identity.
#[derive(Debug, Clone)]
pub struct Issues {
    repository: Repository,
    destination: Destination,
    /// Where issues keep their priority.
    priority: PriorityPlace,
    /// The owner's Priority field, once read.
    field: OnceLock<u64>,
    /// Set to stop a request under way, by a command that handles Ctrl-C itself. Without it,
    /// the terminal's Ctrl-C stops a request with TJ.
    stop: Option<Arc<AtomicBool>>,
}

impl Issues {
    /// Create issues in `repository` on github.com, keeping each one's priority in `priority`.
    pub fn new(repository: Repository, priority: PriorityPlace) -> Self {
        let destination = Destination::new(Selection::github(&repository), "");
        Self {
            repository,
            destination,
            priority,
            field: OnceLock::new(),
            stop: None,
        }
    }

    /// The repository the issues are in.
    pub fn repository(&self) -> &Repository {
        &self.repository
    }

    /// The same issues, with each request apart from the terminal and stopping once `stop`
    /// is set.
    #[must_use]
    pub fn stopped_by(self, stop: Arc<AtomicBool>) -> Self {
        Self {
            stop: Some(stop),
            ..self
        }
    }

    /// Run the GitHub API request `args` and parse its successful reply.
    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, RequestError> {
        api::read(args, self.stop.as_deref().into())
    }

    /// Whether the repository has Issues turned on.
    ///
    /// # Errors
    ///
    /// GitHub couldn't say.
    pub fn turned_on(&self) -> Result<bool, SettingsError> {
        let settings: Settings = self
            .read(&[&format!("repos/{}", self.repository)])
            .map_err(|source| SettingsError {
                repository: self.repository.clone(),
                source: source.into(),
            })?;
        Ok(settings.has_issues)
    }

    fn path(&self) -> String {
        format!("repos/{}/issues", self.repository)
    }

    /// Run the GitHub API request `args` with `input` and read its reply.
    fn api(&self, args: &[&str], input: Option<&str>) -> Result<Response, Failure> {
        api::api(args, input, self.stop.as_deref().into())
    }

    /// The id of the owner's Priority field, whose options must be P1, P2 and P3.
    fn priority_field(&self) -> Result<u64, PriorityFieldError> {
        if let Some(id) = self.field.get() {
            return Ok(*id);
        }
        let owner = self.repository.owner().to_owned();
        let unread = |source: RequestError| PriorityFieldError::Unread {
            owner: owner.clone(),
            source: source.into(),
        };
        let settings: Settings = self
            .read(&[&format!("repos/{}", self.repository)])
            .map_err(unread)?;
        let path = if settings.owner.kind == "Organization" {
            format!("orgs/{owner}/issue-fields")
        } else {
            let you: User = self.read(&["user"]).map_err(unread)?;
            if !you.login.eq_ignore_ascii_case(&owner) {
                return Err(PriorityFieldError::Personal { owner });
            }
            "user/issue-fields".to_owned()
        };
        let fields: Vec<IssueField> = match self.read(&[&path]) {
            Ok(fields) => fields,
            Err(RequestError::Rejected(rejection))
                if rejection.status == StatusCode::FORBIDDEN
                    && rejection
                        .said
                        .as_deref()
                        .is_some_and(|said| said.contains("read:user")) =>
            {
                return Err(PriorityFieldError::Scope { owner });
            }
            Err(error) => return Err(unread(error)),
        };
        let Some(field) = fields
            .into_iter()
            .find(|field| field.name.eq_ignore_ascii_case(PRIORITY))
        else {
            return Err(PriorityFieldError::Missing { owner });
        };
        let options: BTreeSet<&str> = field
            .options
            .iter()
            .map(|option| option.name.as_str())
            .collect();
        let wanted: BTreeSet<&str> = Priority::ALL
            .iter()
            .map(|priority| priority.as_str())
            .collect();
        if !wanted.is_subset(&options) {
            return Err(PriorityFieldError::Options {
                owner,
                options: field
                    .options
                    .into_iter()
                    .map(|option| option.name)
                    .collect(),
            });
        }
        Ok(*self.field.get_or_init(|| field.id))
    }

    /// The labels `item` carries here: its marks, and its priority where issues keep it as a
    /// label.
    fn labels(&self, item: &Item) -> Vec<String> {
        let mut marks = item.marks();
        if self.priority.is_label() {
            marks.push(Mark::Priority(item.priority()));
        }
        marks.iter().map(ToString::to_string).collect()
    }

    /// Create each of `labels` the repository lacks, so GitHub doesn't drop it.
    fn ensure_labels(&self, labels: &[String]) -> Result<(), LabelError> {
        let existing: BTreeSet<String> = api::pages::<Named>(
            &format!("repos/{}/labels", self.repository),
            &[],
            self.stop.as_deref().into(),
        )
        .map(|page| page.map(|labels| labels.into_iter().map(|label| label.name.to_lowercase())))
        .collect::<Result<Vec<_>, _>>()
        .map_err(LabelError::List)?
        .into_iter()
        .flatten()
        .collect();
        for label in labels {
            if existing.contains(&label.to_lowercase()) {
                continue;
            }
            let body = NewLabel {
                name: label,
                color: LABEL_COLOUR,
            };
            let response = self
                .api(
                    &[
                        "--method",
                        "POST",
                        &format!("repos/{}/labels", self.repository),
                        "--input",
                        "-",
                    ],
                    Some(&serde_json::to_string(&body).expect("a label serializes")),
                )
                .map_err(LabelError::Exchange)?;
            // Another caller may have just created it.
            if !response.status.is_success() && response.status != StatusCode::UNPROCESSABLE_ENTITY
            {
                return Err(LabelError::Rejected(response.rejection()));
            }
        }
        Ok(())
    }

    /// The priority value to send with an issue, where issues keep it in the owner's field.
    fn field_values(&self, item: &Item) -> Result<Vec<FieldValue<'static>>, PriorityFieldError> {
        Ok(match self.priority {
            PriorityPlace::Labels => Vec::new(),
            PriorityPlace::Field => vec![FieldValue {
                field_id: self.priority_field()?,
                value: item.priority().as_str(),
            }],
        })
    }
}

/// A label could not be created.
#[derive(Debug, Error)]
enum LabelError {
    /// The repository's labels could not be listed.
    #[error("could not list the repository's labels")]
    List(#[source] RequestError),
    /// No reply came back.
    #[error("could not create a label")]
    Exchange(#[source] Failure),
    /// GitHub refused to create it.
    #[error("GitHub refused to create a label")]
    Rejected(#[source] Rejection),
}

/// GitHub couldn't say whether a repository has Issues turned on.
#[derive(Debug, Error)]
#[error("could not read whether {repository} has Issues turned on")]
pub struct SettingsError {
    repository: Repository,
    #[source]
    source: Cause,
}

/// A repository's settings as GitHub returns them.
#[derive(Deserialize)]
struct Settings {
    has_issues: bool,
    /// What the signed-in user may do; absent for an anonymous read.
    permissions: Option<Permissions>,
    owner: Owner,
}

/// What the signed-in user may do in a repository.
#[derive(Deserialize)]
struct Permissions {
    push: bool,
}

/// The account that owns a repository.
#[derive(Deserialize)]
struct Owner {
    #[serde(rename = "type")]
    kind: String,
}

/// An issue type, label or option, by name.
#[derive(Deserialize)]
struct Named {
    name: String,
}

/// An issue type the repository offers.
#[derive(Deserialize)]
struct IssueType {
    name: String,
    #[serde(default = "enabled")]
    is_enabled: bool,
}

fn enabled() -> bool {
    true
}

/// An owner's issue field.
#[derive(Deserialize)]
struct IssueField {
    id: u64,
    name: String,
    #[serde(default)]
    options: Vec<Named>,
}

/// A value of an issue's field, as GitHub returns it.
#[derive(Deserialize)]
struct FieldValueOut {
    issue_field_name: Option<String>,
    single_select_option: Option<Named>,
    value: Option<serde_json::Value>,
}

/// A value to set on an issue's field.
#[derive(Serialize)]
struct FieldValue<'a> {
    field_id: u64,
    value: &'a str,
}

/// The body that creates a label.
#[derive(Serialize)]
struct NewLabel<'a> {
    name: &'a str,
    color: &'a str,
}

impl Issues {
    /// Check that `repository` takes `item` as TJ writes it, before anything is written: its
    /// title and description within GitHub's limits, push access, without which GitHub
    /// silently drops an issue's type, labels and fields, its type among the repository's,
    /// and the owner's Priority field when the priority goes there.
    fn writable(&self, repository: &Repository, item: &Item) -> Result<(), CheckError> {
        if item.title().as_str().chars().count() > TITLE_LIMIT {
            return Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: TITLE_LIMIT,
            });
        }
        if item.description().render().chars().count() > BODY_LIMIT {
            return Err(CheckError::DescriptionLength {
                tracker: TRACKER,
                limit: BODY_LIMIT,
            });
        }
        let settings: Settings = self
            .read(&[&format!("repos/{repository}")])
            .map_err(|error| CheckError::Unread {
                tracker: TRACKER,
                what: "the repository's settings",
                source: error.into(),
            })?;
        if !settings
            .permissions
            .is_some_and(|permissions| permissions.push)
        {
            return Err(CheckError::Push {
                tracker: TRACKER,
                destination: repository.to_string(),
            });
        }
        let types: Vec<IssueType> = self
            .read(&[&format!("repos/{repository}/issue-types")])
            .map_err(|error| CheckError::Unread {
                tracker: TRACKER,
                what: "the repository's issue types",
                source: error.into(),
            })?;
        let offered: Vec<String> = types
            .into_iter()
            .filter(|kind| kind.is_enabled)
            .map(|kind| kind.name)
            .collect();
        if !offered
            .iter()
            .any(|name| name.eq_ignore_ascii_case(item.kind().as_str()))
        {
            return Err(CheckError::Kind {
                tracker: TRACKER,
                kind: item.kind(),
                offered,
            });
        }
        if self.priority == PriorityPlace::Field {
            self.priority_field().map_err(CheckError::PriorityField)?;
        }
        Ok(())
    }

    /// The issues the variables `which` select and `keep` keeps, each variable as
    /// `gh api graphql -f` takes it.
    fn listed(
        &self,
        which: &[&str],
        keep: impl Fn(&ListedIssue) -> bool,
    ) -> Result<Vec<Listed>, ListError> {
        let failed = |source| ListError {
            tracker: TRACKER,
            source,
        };
        let (owner, name) = (self.repository.owner(), self.repository.name());
        let (query, owner) = (format!("query={LISTED}"), format!("owner={owner}"));
        let name = format!("repo={name}");
        let mut listed = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut args = vec!["graphql", "-f", &query, "-f", &owner, "-f", &name];
            for variable in which {
                args.extend(["-f", variable]);
            }
            if let Some(after) = &after {
                args.extend(["-f", after]);
            }
            let page = self
                .read::<ListReply>(&args)
                .map_err(|error| failed(error.into()))?
                .page()
                .map_err(|error| failed(error.into()))?;
            for issue in page.nodes.into_iter().filter(&keep) {
                let at = Address {
                    number: issue.number,
                    url: &issue.url,
                };
                listed.push(Listed {
                    item: at
                        .item(self.destination.tracker())
                        .map_err(|error| failed(error.into()))?,
                    title: issue.title,
                });
            }
            match page.page_info {
                PageInfo {
                    has_next_page: true,
                    end_cursor: Some(cursor),
                } => after = Some(format!("after={cursor}")),
                PageInfo {
                    has_next_page: true,
                    end_cursor: None,
                } => return Err(failed(PageError::Unfinished.into())),
                PageInfo { .. } => break,
            }
        }
        Ok(listed)
    }
}

impl Tracker for Issues {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, item: &Item, placement: &Placement) -> Result<(), CheckError> {
        if !placement.fields().is_empty() {
            return Err(CheckError::Undeclared {
                tracker: TRACKER,
                names: placement
                    .fields()
                    .keys()
                    .map(|name| name.as_str().to_owned())
                    .collect(),
            });
        }
        let unconfirmed = |source| CheckError::Unconfirmed {
            tracker: TRACKER,
            source,
        };
        if let Some(parent) = placement.parent() {
            let refused = || CheckError::Parent {
                tracker: TRACKER,
                parent: parent.clone(),
            };
            let Some(issue) = Issue::from_reference(parent, self.stop.as_ref()).filter(|issue| {
                issue
                    .repository
                    .owner()
                    .eq_ignore_ascii_case(self.repository.owner())
            }) else {
                return Err(refused());
            };
            // A mistyped parent would otherwise surface only after the issue exists.
            match issue.fetch() {
                Ok(found) if found.pull_request.is_some() => return Err(refused()),
                Ok(found) if !found.is(parent) => {
                    return Err(unconfirmed(
                        Moved {
                            parent: parent.clone(),
                            url: found.html_url,
                        }
                        .into(),
                    ));
                }
                Ok(_) => {}
                Err(RequestError::Rejected(rejection)) if rejection.gone() => {
                    return Err(refused());
                }
                Err(error) => return Err(unconfirmed(error.into())),
            }
        }
        self.writable(&self.repository, item)
    }

    fn create(&self, item: &Item, _: &Placement) -> Result<Created, SendError> {
        let unsent = |source: Cause| {
            SendError::NotCreated(NotCreated::Unsent {
                tracker: TRACKER,
                source,
            })
        };
        let labels = self.labels(item);
        self.ensure_labels(&labels)
            .map_err(|error| unsent(error.into()))?;
        let body = NewIssue {
            title: item.title().as_str(),
            body: &item.description().render(),
            kind: item.kind().as_str(),
            labels: &labels,
            issue_field_values: self
                .field_values(item)
                .map_err(|error| unsent(error.into()))?,
        };
        // Never stopped by the flag, so a stop during it keeps the issue it creates.
        let never = AtomicBool::new(false);
        let response = api::api(
            &["--method", "POST", &self.path(), "--input", "-"],
            Some(&serde_json::to_string(&body).expect("an issue body serializes")),
            self.stop.as_ref().map(|_| &never).into(),
        )
        .map_err(Failure::into_send)?;
        if response.status != StatusCode::CREATED {
            return Err(response.rejection().into_send());
        }
        // The issue exists, but this reply may not say which it is.
        let lost = |source| SendError::Unknown {
            tracker: TRACKER,
            source,
        };
        response
            .json::<Returned>()
            .map_err(|error| lost(error.into()))?
            .item(self.destination.tracker())
            .map_err(|error| lost(error.into()))
    }

    fn find(&self, item: &Item, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |source| FindError {
            tracker: TRACKER,
            source,
        };
        let mut found = Vec::new();
        // Issues updated since the attempt, newest first; created ones are among them.
        let updated = format!("since={}", since.to_rfc3339_opts(SecondsFormat::Secs, true));
        let query = ["state=all", &updated, "sort=created", "direction=desc"];
        for issues in api::pages::<Returned>(&self.path(), &query, self.stop.as_deref().into()) {
            let issues = issues.map_err(|error| failed(error.into()))?;
            for issue in issues.iter().filter(|issue| issue.matches(item, since)) {
                found.push(
                    issue
                        .item(self.destination.tracker())
                        .map_err(|error| failed(error.into()))?,
                );
            }
            if issues.last().is_some_and(|issue| issue.created_at < since) {
                break;
            }
        }
        Ok(found)
    }

    fn open_marked(&self, marker: &str) -> Result<Vec<Created>, MarkedError> {
        let failed = |source| MarkedError {
            tracker: TRACKER,
            source,
        };
        // Only your own, so nobody else can plant the marker.
        let you: User = self.read(&["user"]).map_err(|error| failed(error.into()))?;
        let mut found = Vec::new();
        // Every open issue is read, since search is indexed late and may miss a new one.
        let yours = format!("creator={}", you.login);
        let query = ["state=open", &yours];
        for issues in api::pages::<Returned>(&self.path(), &query, self.stop.as_deref().into()) {
            let issues = issues.map_err(|error| failed(error.into()))?;
            for issue in issues.iter().filter(|issue| {
                issue.pull_request.is_none()
                    && issue
                        .body
                        .as_deref()
                        .is_some_and(|body| body.contains(marker))
            }) {
                found.push(
                    issue
                        .item(self.destination.tracker())
                        .map_err(|error| failed(error.into()))?,
                );
            }
        }
        Ok(found)
    }

    fn open(&self) -> Result<Vec<Listed>, ListError> {
        self.listed(&["states[]=OPEN"], |_| true)
    }

    fn closed_since(&self, since: DateTime<Utc>) -> Result<Vec<Listed>, ListError> {
        // GitHub filters by when an issue changed, which is no earlier than when it closed.
        let changed = format!("since={}", since.to_rfc3339_opts(SecondsFormat::Secs, true));
        self.listed(&["states[]=CLOSED", &changed], |issue| {
            issue.closed_at.is_some_and(|closed| closed >= since)
        })
    }

    fn read(&self, item: &Reference) -> Result<Saved, ReadError> {
        let not_found = || ReadError::NotFound {
            tracker: TRACKER,
            item: item.clone(),
        };
        let issue = Issue::from_reference(item, self.stop.as_ref())
            .filter(|_| self.destination.tracker().contains(item))
            .ok_or_else(not_found)?;
        let returned = match issue.fetch() {
            Ok(returned) if returned.pull_request.is_some() => return Err(not_found()),
            Ok(returned) => returned,
            Err(RequestError::Rejected(rejection)) if rejection.gone() => return Err(not_found()),
            Err(RequestError::Rejected(rejection))
                if matches!(rejection.status.as_u16(), 401 | 403) =>
            {
                return Err(ReadError::Denied {
                    tracker: TRACKER,
                    item: item.clone(),
                    source: rejection.into(),
                });
            }
            Err(error) => {
                return Err(ReadError::Unreachable {
                    tracker: TRACKER,
                    item: item.clone(),
                    source: error.into(),
                });
            }
        };
        let created =
            returned
                .item(self.destination.tracker())
                .map_err(|error| ReadError::Unreachable {
                    tracker: TRACKER,
                    item: item.clone(),
                    source: error.into(),
                })?;
        Ok(returned.saved(created, self.priority))
    }

    fn edit(
        &self,
        item: &Reference,
        to: &Item,
        parts: &Parts,
        // GitHub keeps no revision a write can be made conditional on.
        _: Option<Revision>,
    ) -> Result<(), EditError> {
        let failed = |source: Cause| EditError {
            tracker: TRACKER,
            item: item.clone(),
            source,
        };
        let issue = Issue::from_reference(item, self.stop.as_ref())
            .ok_or_else(|| failed(Foreign(item.clone()).into()))?;
        // Everything GitHub would refuse in the request itself, before anything is written, so
        // a refusal leaves the issue as it was and the edit can't succeed only in part.
        self.writable(&issue.repository, to)
            .map_err(|error| failed(Box::new(error)))?;
        // Before anything changes, so a Priority field TJ can't use leaves the issue as it was.
        let values = self
            .field_values(to)
            .map_err(|error| failed(error.into()))?;
        let current = issue.fetch().map_err(|error| failed(error.into()))?;
        // Keep every label TJ doesn't write, and replace those it does.
        let mut labels: Vec<String> = current
            .labels
            .into_iter()
            .map(|label| label.name)
            .filter(|label| !Mark::claims(label, self.priority.is_label(), parts))
            .collect();
        let wanted = self.labels(to);
        self.ensure_labels(&wanted)
            .map_err(|error| failed(error.into()))?;
        labels.extend(wanted);
        let body = EditedIssue {
            title: to.title().as_str(),
            body: &to.description().render(),
            kind: to.kind().as_str(),
            labels: &labels,
        };
        // The priority first, so a refused value leaves the title, text, type and labels as
        // they were, and the same edit run again composes the same issue.
        if !values.is_empty() {
            let response = issue
                .api(
                    &[
                        "--method",
                        "POST",
                        &format!("{}/issue-field-values", issue.path()),
                        "--input",
                        "-",
                    ],
                    Some(
                        &serde_json::to_string(&FieldValues {
                            issue_field_values: values,
                        })
                        .expect("field values serialize"),
                    ),
                )
                .map_err(|error| failed(error.into()))?;
            if !response.status.is_success() {
                return Err(failed(response.rejection().into()));
            }
        }
        let response = issue
            .api(
                &["--method", "PATCH", &issue.path(), "--input", "-"],
                Some(&serde_json::to_string(&body).expect("an issue edit serializes")),
            )
            .map_err(|error| failed(error.into()))?;
        if response.status.is_success() {
            Ok(())
        } else {
            Err(failed(response.rejection().into()))
        }
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        let failed = |source| LinkError {
            tracker: TRACKER,
            source,
        };
        let issue = |reference: &Reference| {
            Issue::from_reference(reference, self.stop.as_ref())
                .ok_or_else(|| failed(Foreign(reference.clone()).into()))
        };
        let (child, parent) = (issue(item)?, issue(parent)?);
        let id = child.fetch().map_err(|error| failed(error.into()))?.id;
        if parent
            .sub_issue_ids()
            .map_err(|error| failed(error.into()))?
            .contains(&id)
        {
            return Ok(());
        }
        parent
            .add_sub_issue(id)
            .map_err(|error| failed(error.into()))
    }
}

/// One issue, addressed through the GitHub API.
#[derive(Debug, Clone)]
struct Issue {
    repository: Repository,
    number: u64,
    /// As [`Issues`]' flag.
    stop: Option<Arc<AtomicBool>>,
}

impl Issue {
    /// The GitHub issue `item` names, if it names one.
    fn from_reference(item: &Reference, stop: Option<&Arc<AtomicBool>>) -> Option<Self> {
        if item.provider().as_str() != Provider::GITHUB {
            return None;
        }
        let repository =
            Repository::parse(item.scope().as_str().strip_prefix("github.com/")?).ok()?;
        let number = item.native_id().as_str().parse().ok()?;
        Some(Self {
            repository,
            number,
            stop: stop.cloned(),
        })
    }

    fn path(&self) -> String {
        format!("repos/{}/issues/{}", self.repository, self.number)
    }

    /// Run the GitHub API request `args` and parse its successful reply.
    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, RequestError> {
        api::read(args, self.stop.as_deref().into())
    }

    /// Run the GitHub API request `args` with `input` and read its reply.
    fn api(&self, args: &[&str], input: Option<&str>) -> Result<Response, Failure> {
        api::api(args, input, self.stop.as_deref().into())
    }

    /// The issue as GitHub returns it.
    fn fetch(&self) -> Result<Returned, RequestError> {
        self.read(&[&self.path()])
    }

    /// The database ids of every sub-issue.
    fn sub_issue_ids(&self) -> Result<Vec<u64>, RequestError> {
        #[derive(Deserialize)]
        struct Sub {
            id: u64,
        }
        let path = format!("{}/sub_issues", self.path());
        let mut ids = Vec::new();
        for subs in api::pages::<Sub>(&path, &[], self.stop.as_deref().into()) {
            ids.extend(subs?.into_iter().map(|sub| sub.id));
        }
        Ok(ids)
    }

    /// Make the issue with database id `id` a sub-issue of this one.
    fn add_sub_issue(&self, id: u64) -> Result<(), AddError> {
        let body = SubIssue { sub_issue_id: id };
        let response = self
            .api(
                &[
                    "--method",
                    "POST",
                    &format!("{}/sub_issues", self.path()),
                    "--input",
                    "-",
                ],
                Some(&serde_json::to_string(&body).expect("a sub-issue body serializes")),
            )
            .map_err(AddError::Exchange)?;
        if response.status.is_success() {
            Ok(())
        } else {
            Err(AddError::Rejected(response.rejection()))
        }
    }
}

impl Failure {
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

/// A sub-issue could not be added.
#[derive(Debug, Error)]
enum AddError {
    /// No reply came back.
    #[error(transparent)]
    Exchange(Failure),
    /// GitHub refused the request.
    #[error(transparent)]
    Rejected(Rejection),
}

impl Rejection {
    /// Classify a create reply that did not return the created issue.
    fn into_send(self) -> SendError {
        let tracker = TRACKER;
        match self.status.as_u16() {
            401 | 403 => SendError::NotCreated(NotCreated::Denied {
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

/// GitHub returned something other than an issue in this repository.
#[derive(Debug, Error)]
enum ItemError {
    /// The reply named an issue number no reference can hold.
    #[error("GitHub returned an unusable issue number")]
    Number(#[source] tracker::ReferenceError),
    /// The reply's issue address names no work item.
    #[error("GitHub returned an unusable issue address")]
    Address(#[source] tracker::ParseError),
    /// The reply named another issue, or a pull request.
    #[error("GitHub returned a different issue than {0}")]
    Elsewhere(Reference),
}

/// The parent was moved, so the issue its reference reaches is another.
#[derive(Debug, Error)]
#[error("{parent} has moved to {url}; use its current reference")]
struct Moved {
    parent: Reference,
    url: String,
}

/// The reference does not name a GitHub issue.
#[derive(Debug, Error)]
#[error("{0} is not a GitHub issue")]
struct Foreign(Reference);

/// The body that opens an issue with every field.
#[derive(Serialize)]
struct NewIssue<'a> {
    title: &'a str,
    body: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    labels: &'a [String],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    issue_field_values: Vec<FieldValue<'a>>,
}

/// The body that rewrites an issue's fields.
#[derive(Serialize)]
struct EditedIssue<'a> {
    title: &'a str,
    body: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    labels: &'a [String],
}

/// The body that sets an issue's field values.
#[derive(Serialize)]
struct FieldValues<'a> {
    issue_field_values: Vec<FieldValue<'a>>,
}

/// The body that adds a sub-issue.
#[derive(Serialize)]
struct SubIssue {
    sub_issue_id: u64,
}

/// The signed-in user, as GitHub returns it.
#[derive(Deserialize)]
struct User {
    login: String,
}

/// A page of a repository's issues in `$states`, changed at or after `$since` where it is given,
/// oldest first. It starts after an issue, not at a page number, so an issue closed while the pages
/// are read moves no other one off them.
const LISTED: &str = "query($owner:String!,$repo:String!,$states:[IssueState!]!,$since:DateTime,$after:String){repository(owner:$owner,name:$repo){issues(states:$states,filterBy:{since:$since},first:100,after:$after,orderBy:{field:CREATED_AT,direction:ASC}){nodes{number title url closedAt}pageInfo{hasNextPage endCursor}}}}";

/// GitHub's reply to [`LISTED`].
#[derive(Deserialize)]
struct ListReply {
    #[serde(default)]
    errors: Vec<Refusal>,
    data: Option<ListData>,
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
}

#[derive(Deserialize)]
struct ListData {
    repository: Option<ListRepository>,
}

#[derive(Deserialize)]
struct ListRepository {
    issues: ListPage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListPage {
    nodes: Vec<ListedIssue>,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedIssue {
    number: u64,
    title: String,
    url: String,
    /// When it closed, or nothing while it is open.
    closed_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

/// GitHub's reply doesn't hold a page of issues.
#[derive(Debug, Error)]
enum PageError {
    /// It refused the query, or part of it.
    #[error("GitHub refused to list the issues: {0}")]
    Refused(String),
    /// The repository isn't there, or this sign-in can't see it.
    #[error("GitHub shows no such repository")]
    Missing,
    /// It has more pages and doesn't say where the next starts.
    #[error("GitHub didn't say where its next page of issues starts")]
    Unfinished,
}

impl ListReply {
    /// The page, when all of it came back.
    fn page(self) -> Result<ListPage, PageError> {
        if !self.errors.is_empty() {
            let said: Vec<String> = self.errors.into_iter().map(|e| e.message).collect();
            return Err(PageError::Refused(said.join("; ")));
        }
        self.data
            .and_then(|data| data.repository)
            .map(|repository| repository.issues)
            .ok_or(PageError::Missing)
    }
}

/// Where GitHub says an issue is.
struct Address<'a> {
    number: u64,
    url: &'a str,
}

impl Address<'_> {
    /// The issue, when it is in `tracker`.
    fn item(&self, tracker: &Selection) -> Result<Created, ItemError> {
        let expected = Reference::new(
            Provider::GITHUB,
            tracker.scope().as_str(),
            &self.number.to_string(),
        )
        .map_err(ItemError::Number)?;
        if Reference::parse(self.url, None).map_err(ItemError::Address)? != expected {
            return Err(ItemError::Elsewhere(expected));
        }
        Ok(Created::new(expected, Some(self.url.to_owned())))
    }
}

/// An issue as GitHub returns it.
#[derive(Deserialize)]
struct Returned {
    number: u64,
    id: u64,
    html_url: String,
    title: String,
    body: Option<String>,
    created_at: DateTime<Utc>,
    pull_request: Option<IgnoredAny>,
    #[serde(default)]
    state: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<Named>,
    #[serde(default)]
    labels: Vec<Named>,
    #[serde(default)]
    issue_field_values: Vec<FieldValueOut>,
}

impl Returned {
    /// The created item, when this is an issue in `tracker`.
    fn item(&self, tracker: &Selection) -> Result<Created, ItemError> {
        let item = Address {
            number: self.number,
            url: &self.html_url,
        }
        .item(tracker)?;
        if self.pull_request.is_some() {
            return Err(ItemError::Elsewhere(item.reference().clone()));
        }
        Ok(item)
    }

    /// Whether this issue was created at or after `since` with `item`'s title and description.
    fn matches(&self, item: &Item, since: DateTime<Utc>) -> bool {
        // GitHub may store line endings or trailing whitespace differently from what was sent.
        let normalised = |text: &str| text.replace("\r\n", "\n").trim_end().to_owned();
        self.pull_request.is_none()
            && self.created_at >= since
            && self.title == item.title().as_str()
            && normalised(self.body.as_deref().unwrap_or_default())
                == normalised(&item.description().render())
    }

    /// This issue's fields, unchecked, with its priority read from `priority`.
    fn saved(self, created: Created, priority: PriorityPlace) -> Saved {
        let labels: Vec<String> = self.labels.into_iter().map(|label| label.name).collect();
        let priority = match priority {
            PriorityPlace::Labels => Priority::labelled(&labels),
            PriorityPlace::Field => self
                .issue_field_values
                .into_iter()
                .find(|value| {
                    value
                        .issue_field_name
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(PRIORITY))
                })
                .and_then(|value| {
                    value
                        .single_select_option
                        .map(|option| option.name)
                        .or_else(|| {
                            value
                                .value
                                .and_then(|value| value.as_str().map(str::to_owned))
                        })
                }),
        };
        Saved {
            created,
            open: self.state.as_deref() != Some("closed"),
            title: self.title,
            kind: self
                .kind
                .map(|kind| Kind::parse(&kind.name).map_err(|_| kind.name)),
            priority,
            labels,
            description: self.body.unwrap_or_default(),
            revision: None,
        }
    }

    /// Whether this is `item` itself. The CLI follows the redirect from a transferred issue or a
    /// renamed repository, so the issue a reference reaches may be another.
    fn is(&self, item: &Reference) -> bool {
        Reference::parse(&self.html_url, None).is_ok_and(|actual| {
            actual.provider() == item.provider()
                && actual
                    .scope()
                    .as_str()
                    .eq_ignore_ascii_case(item.scope().as_str())
                && actual.native_id() == item.native_id()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::item::{FieldName, tests::work};

    fn issues(repository: &str) -> Issues {
        Issues::new(Repository::parse(repository).unwrap(), PriorityPlace::Field)
    }

    fn placement(fields: &[(&str, &str)], parent: Option<&str>) -> Placement {
        Placement::new(
            fields
                .iter()
                .map(|(n, v)| (FieldName::parse(n).unwrap(), (*v).to_owned())),
            parent.map(|p| Reference::parse(p, None).unwrap()),
        )
        .unwrap()
    }

    fn returned(number: u64, url: &str) -> Returned {
        Returned {
            number,
            id: 1000 + number,
            html_url: url.to_owned(),
            title: "Fix it".to_owned(),
            body: Some(work("Fix it").description().render().replace('\n', "\r\n")),
            created_at: DateTime::from_timestamp(100, 0).unwrap(),
            pull_request: None,
            state: Some("open".to_owned()),
            kind: Some(Named {
                name: "Bug".to_owned(),
            }),
            labels: ["affects:review", "needs:ci", "P3", "good first issue"]
                .map(|name| Named {
                    name: name.to_owned(),
                })
                .into(),
            issue_field_values: vec![FieldValueOut {
                issue_field_name: Some("Priority".to_owned()),
                single_select_option: Some(Named {
                    name: "P2".to_owned(),
                }),
                value: None,
            }],
        }
    }

    #[test]
    fn the_destination_is_the_repository_in_lowercase() {
        assert_eq!(
            issues("Paper/Widget.rs")
                .destination()
                .tracker()
                .to_string(),
            "github:github.com/paper/widget.rs"
        );
        assert_eq!(
            issues("Paper/Widget.rs").destination(),
            issues("paper/widget.rs").destination()
        );
    }

    #[test]
    fn statuses_classify_by_whether_an_issue_can_exist() {
        let class = |status| match (Rejection {
            status: StatusCode::from_u16(status).unwrap(),
            said: None,
        })
        .into_send()
        {
            SendError::NotCreated(NotCreated::Denied { .. }) => "denied",
            SendError::NotCreated(NotCreated::Refused { .. }) => "refused",
            SendError::NotCreated(NotCreated::Unsent { .. }) => "unsent",
            SendError::Unknown { .. } => "unknown",
        };
        for status in [401, 403] {
            assert_eq!(class(status), "denied", "{status}");
        }
        for status in [400, 404, 410, 422, 429] {
            assert_eq!(class(status), "refused", "{status}");
        }
        for status in [200, 202, 408, 500, 502] {
            assert_eq!(class(status), "unknown", "{status}");
        }
    }

    #[test]
    fn a_returned_issue_must_be_in_the_repository_and_not_a_pull_request() {
        let tracker = issues("paper/widget").destination().tracker().clone();
        let item = returned(7, "https://github.com/paper/widget/issues/7")
            .item(&tracker)
            .unwrap();
        assert_eq!(
            item.reference().to_string(),
            "github:github.com/paper/widget:7"
        );
        assert!(matches!(
            returned(7, "https://github.com/paper/other/issues/7").item(&tracker),
            Err(ItemError::Elsewhere(_))
        ));
        assert!(matches!(
            returned(7, "https://github.com/paper/widget/issues/8").item(&tracker),
            Err(ItemError::Elsewhere(_))
        ));
        let pull = Returned {
            pull_request: Some(IgnoredAny),
            ..returned(7, "https://github.com/paper/widget/issues/7")
        };
        assert!(matches!(pull.item(&tracker), Err(ItemError::Elsewhere(_))));
    }

    #[test]
    fn an_issue_reads_back_with_its_priority_from_the_field_or_a_label() {
        let issue = || returned(7, "https://github.com/paper/widget/issues/7");
        let created = issue()
            .item(issues("paper/widget").destination().tracker())
            .unwrap();
        let saved = issue().saved(created.clone(), PriorityPlace::Field);
        assert_eq!(saved.priority.as_deref(), Some("P2"));
        assert_eq!(saved.kind, Some(Ok(Kind::Bug)));
        assert!(saved.open);
        assert!(saved.holds(&work("Fix it")));
        let labelled = issue().saved(created, PriorityPlace::Labels);
        assert_eq!(labelled.priority.as_deref(), Some("P3"));
    }

    #[test]
    fn an_earlier_attempt_matches_by_content_and_time() {
        let item = work("Fix it");
        let since = DateTime::from_timestamp(100, 0).unwrap();
        let issue = || returned(7, "https://github.com/paper/widget/issues/7");
        assert!(issue().matches(&item, since));
        assert!(!issue().matches(&item, DateTime::from_timestamp(101, 0).unwrap()));
        assert!(
            !Returned {
                title: "Other".to_owned(),
                ..issue()
            }
            .matches(&item, since)
        );
        assert!(
            !Returned {
                body: None,
                ..issue()
            }
            .matches(&item, since)
        );
    }

    #[test]
    fn only_github_issue_references_are_addressable() {
        let of = |text: &str| Issue::from_reference(&Reference::parse(text, None).unwrap(), None);
        assert_eq!(
            of("github:github.com/paper/widget:7").map(|issue| issue.path()),
            Some("repos/paper/widget/issues/7".to_owned())
        );
        assert!(of("github:github.com/paper/bad?name:1").is_none());
        assert!(of("azure-devops:dev.azure.com/c:1").is_none());
    }

    #[test]
    fn fields_and_foreign_parents_are_refused_before_any_request() {
        let issues = issues("paper/widget");
        let item = work("Fix it");
        assert!(matches!(
            issues.check(&item, &placement(&[("area", "x")], None)),
            Err(CheckError::Undeclared { .. })
        ));
        for parent in [
            "azure-devops:dev.azure.com/c:1",
            "github:github.com/paper/bad?name:1",
            "github:github.com/another/other:1",
        ] {
            assert!(
                matches!(
                    issues.check(&item, &placement(&[], Some(parent))),
                    Err(CheckError::Parent { .. })
                ),
                "{parent}"
            );
        }
        // A parent the owner holds is then confirmed through the CLI (tests/it/github.rs).
    }
}
