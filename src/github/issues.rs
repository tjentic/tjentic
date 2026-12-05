//! GitHub Issues as an item tracker, through the authenticated GitHub CLI.

use std::sync::{Arc, atomic::AtomicBool};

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
        Created, Destination, Draft,
        ports::{
            Cause, CheckError, FindError, LinkError, MarkedError, NotCreated, SendError, Tracker,
        },
    },
    tracker::{self, Provider, Reference, Selection},
};

const TRACKER: &str = "GitHub";
const TITLE_LIMIT: usize = 256;
/// The most entries GitHub returns on one page.
const PAGE: usize = 100;

/// Creates GitHub issues in one repository, as the GitHub CLI's authenticated identity.
#[derive(Debug, Clone)]
pub struct Issues {
    repository: Repository,
    destination: Destination,
    /// Set to stop a request under way, by a command that handles Ctrl-C itself. Without it,
    /// the terminal's Ctrl-C stops a request with TJ.
    stop: Option<Arc<AtomicBool>>,
}

impl Issues {
    /// Create issues in `repository` on github.com.
    pub fn new(repository: Repository) -> Self {
        let tracker = Selection::new(Provider::GITHUB, &format!("github.com/{repository}"))
            .expect("a GitHub repository's characters form a tracker scope");
        Self {
            repository,
            destination: Destination::new(tracker, ""),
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
}

impl Tracker for Issues {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, draft: &Draft) -> Result<(), CheckError> {
        if !draft.fields().is_empty() {
            return Err(CheckError::Undeclared {
                tracker: TRACKER,
                names: draft
                    .fields()
                    .keys()
                    .map(|name| name.as_str().to_owned())
                    .collect(),
            });
        }
        if draft.title().as_str().chars().count() > TITLE_LIMIT {
            return Err(CheckError::TitleLength {
                tracker: TRACKER,
                limit: TITLE_LIMIT,
            });
        }
        let Some(parent) = draft.parent() else {
            return Ok(());
        };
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
        let unconfirmed = |source| CheckError::Unconfirmed {
            tracker: TRACKER,
            source,
        };
        // A mistyped parent would otherwise surface only after the issue exists.
        match issue.fetch() {
            Ok(found) if found.pull_request.is_some() => Err(refused()),
            Ok(found) if !found.is(parent) => Err(unconfirmed(
                Moved {
                    parent: parent.clone(),
                    url: found.html_url,
                }
                .into(),
            )),
            Ok(_) => Ok(()),
            Err(RequestError::Rejected(rejection)) if rejection.gone() => Err(refused()),
            Err(error) => Err(unconfirmed(error.into())),
        }
    }

    fn create(&self, draft: &Draft) -> Result<Created, SendError> {
        let body = NewIssue {
            title: draft.title().as_str(),
            body: draft.description(),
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

    fn find(&self, draft: &Draft, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        let failed = |source| FindError {
            tracker: TRACKER,
            source,
        };
        let path = self.path();
        let since_text = since.to_rfc3339_opts(SecondsFormat::Secs, true);
        let mut found = Vec::new();
        // Issues updated since the attempt, newest first; created ones are among them.
        for page in 1.. {
            let issues: Vec<Returned> = self
                .read(&[
                    "--method",
                    "GET",
                    &path,
                    "-f",
                    "state=all",
                    "-f",
                    &format!("since={since_text}"),
                    "-f",
                    "sort=created",
                    "-f",
                    "direction=desc",
                    "-f",
                    &format!("per_page={PAGE}"),
                    "-f",
                    &format!("page={page}"),
                ])
                .map_err(|error| failed(error.into()))?;
            let full = issues.len() == PAGE;
            let older = issues.last().is_some_and(|issue| issue.created_at < since);
            for issue in issues.iter().filter(|issue| issue.matches(draft, since)) {
                found.push(
                    issue
                        .item(self.destination.tracker())
                        .map_err(|error| failed(error.into()))?,
                );
            }
            if !full || older {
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
        let path = self.path();
        // Only your own, so nobody else can plant the marker.
        let you: User = self.read(&["user"]).map_err(|error| failed(error.into()))?;
        let mut found = Vec::new();
        // Every open issue is read, since search is indexed late and may miss a new one.
        for page in 1.. {
            let issues: Vec<Returned> = self
                .read(&[
                    "--method",
                    "GET",
                    &path,
                    "-f",
                    "state=open",
                    "-f",
                    &format!("creator={}", you.login),
                    "-f",
                    &format!("per_page={PAGE}"),
                    "-f",
                    &format!("page={page}"),
                ])
                .map_err(|error| failed(error.into()))?;
            let full = issues.len() == PAGE;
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
            if !full {
                break;
            }
        }
        Ok(found)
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
        for page in 1.. {
            let subs: Vec<Sub> = self.read(&[
                "--method",
                "GET",
                &path,
                "-f",
                &format!("per_page={PAGE}"),
                "-f",
                &format!("page={page}"),
            ])?;
            let full = subs.len() == PAGE;
            ids.extend(subs.into_iter().map(|sub| sub.id));
            if !full {
                break;
            }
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

/// The body that opens an issue.
#[derive(Serialize)]
struct NewIssue<'a> {
    title: &'a str,
    body: &'a str,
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
}

impl Returned {
    /// The created item, when this is an issue in `tracker`.
    fn item(&self, tracker: &Selection) -> Result<Created, ItemError> {
        let expected = Reference::new(
            Provider::GITHUB,
            tracker.scope().as_str(),
            &self.number.to_string(),
        )
        .map_err(ItemError::Number)?;
        let returned = Reference::parse(&self.html_url, None).map_err(ItemError::Address)?;
        if self.pull_request.is_some() || returned != expected {
            return Err(ItemError::Elsewhere(expected));
        }
        Ok(Created::new(expected, Some(self.html_url.clone())))
    }

    /// Whether this issue was created at or after `since` with `draft`'s title and description.
    fn matches(&self, draft: &Draft, since: DateTime<Utc>) -> bool {
        // GitHub may store line endings or trailing whitespace differently from what was sent.
        let normalised = |text: &str| text.replace("\r\n", "\n").trim_end().to_owned();
        self.pull_request.is_none()
            && self.created_at >= since
            && self.title == draft.title().as_str()
            && normalised(self.body.as_deref().unwrap_or_default())
                == normalised(draft.description())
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
    use crate::domain::item::{FieldName, Title};

    fn issues(repository: &str) -> Issues {
        Issues::new(Repository::parse(repository).unwrap())
    }

    fn draft(fields: &[(&str, &str)], parent: Option<&str>) -> Draft {
        Draft::new(
            Title::parse("Fix it").unwrap(),
            "Steps:\n1. Sign in",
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
            body: Some("Steps:\r\n1. Sign in\n".to_owned()),
            created_at: DateTime::from_timestamp(100, 0).unwrap(),
            pull_request: None,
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
    fn an_earlier_attempt_matches_by_content_and_time() {
        let draft = draft(&[], None);
        let since = DateTime::from_timestamp(100, 0).unwrap();
        let issue = || returned(7, "https://github.com/paper/widget/issues/7");
        assert!(issue().matches(&draft, since));
        assert!(!issue().matches(&draft, DateTime::from_timestamp(101, 0).unwrap()));
        assert!(
            !Returned {
                title: "Other".to_owned(),
                ..issue()
            }
            .matches(&draft, since)
        );
        assert!(
            !Returned {
                body: None,
                ..issue()
            }
            .matches(&draft, since)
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
        assert!(matches!(
            issues.check(&draft(&[("area", "x")], None)),
            Err(CheckError::Undeclared { .. })
        ));
        for parent in [
            "azure-devops:dev.azure.com/c:1",
            "github:github.com/paper/bad?name:1",
            "github:github.com/another/other:1",
        ] {
            assert!(
                matches!(
                    issues.check(&draft(&[], Some(parent))),
                    Err(CheckError::Parent { .. })
                ),
                "{parent}"
            );
        }
        // A parent the owner holds is then confirmed through the CLI (tests/it/github.rs).
    }
}
