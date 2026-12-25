use std::fmt;

use easy_ext::ext;
use thiserror::Error;
use url::Url;

use super::{
    forge::Repository,
    slug::{self, Slug, Token},
};

/// The tracker that owns a work item, such as `github` or `azure-devops`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Provider(Slug);

impl Provider {
    /// GitHub Issues.
    pub const GITHUB: &str = "github";
    /// Azure Boards.
    pub const AZURE_DEVOPS: &str = "azure-devops";
    /// Any other absolute URL.
    pub const URL: &str = "url";

    /// Accept any lowercase provider name.
    pub fn parse(text: &str) -> Result<Self, slug::ParseError> {
        Slug::parse(text).map(Self)
    }

    /// Borrow the provider name.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    fn is_known(&self) -> bool {
        matches!(self.as_str(), Self::GITHUB | Self::AZURE_DEVOPS)
    }
}

/// An Azure DevOps Server collection or an Azure DevOps Services organization URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Collection(Url);

/// The text is not a collection's base address.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CollectionError {
    /// The text is not an absolute URL.
    #[error("it is not an absolute URL")]
    Url(#[source] url::ParseError),
    /// The URL is not a web address on a host.
    #[error("it must be an http or https URL with a host")]
    Web,
    /// The URL carries a user name or password.
    #[error("it must not carry credentials")]
    Credentials,
    /// The URL selects something within the collection's address.
    #[error("it must not have a query or a fragment")]
    Suffix,
}

impl Collection {
    pub(crate) fn parse(text: &str) -> Result<Self, CollectionError> {
        let mut url = Url::parse(text).map_err(CollectionError::Url)?;
        if !matches!(url.scheme(), "https" | "http") || !url.has_host() {
            return Err(CollectionError::Web);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(CollectionError::Credentials);
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(CollectionError::Suffix);
        }
        while url.path().len() > 1 && url.path().ends_with('/') {
            url.path_segments_mut()
                .expect("an http URL with a host has path segments")
                .pop_if_empty();
        }
        Ok(Self(url))
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }

    fn cloud_organization(&self) -> Option<&str> {
        let url = self.url();
        if url.scheme() != "https" || url.port().is_some() {
            return None;
        }
        let host = url.host_str()?;
        if host == "dev.azure.com" {
            let org = url.path().strip_prefix('/')?;
            return (!org.is_empty() && !org.contains('/')).then_some(org);
        }
        let org = host.strip_suffix(".visualstudio.com")?;
        (url.path() == "/" && !org.is_empty() && !org.contains('.')).then_some(org)
    }

    pub(crate) fn is_cloud(&self, organization: &str) -> bool {
        self.cloud_organization()
            .is_some_and(|org| org.eq_ignore_ascii_case(organization))
    }

    fn work_item_id<'a>(&self, item: &'a Url) -> Option<&'a str> {
        if self.0.origin() != item.origin() {
            return None;
        }
        let suffix = item
            .path()
            .strip_prefix(self.0.path().trim_end_matches('/'))?
            .strip_prefix('/')?;
        let segments: Vec<_> = suffix.split('/').collect();
        match segments.as_slice() {
            ["_workitems", "edit", id] | [_, "_workitems", "edit", id] => Some(id),
            _ => None,
        }
    }
}

/// Where a provider's ids are unique, or the scheme of a generic URL reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Scope(Token);

impl Scope {
    /// Borrow the scope.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A work item's id within its scope, or everything after a generic URL's scheme and colon.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeId(Token);

impl NativeId {
    /// Borrow the id.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A project's explicitly selected tracker scope, used to resolve a bare `461` or `#461`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Selection {
    provider: Provider,
    scope: Scope,
}

/// The provider and scope do not name a tracker.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectionError {
    /// The provider is not a lowercase name.
    #[error("invalid provider")]
    Provider(#[source] slug::ParseError),
    /// The scope is empty or contains whitespace.
    #[error("scope `{0}` must be non-empty text without whitespace")]
    Scope(String),
    /// A known provider's scope has the wrong shape.
    #[error(
        "{provider} scopes are `github.com/<owner>/<repo>` or `dev.azure.com/<org>`, not `{scope}`"
    )]
    Shape {
        /// The known provider.
        provider: String,
        /// The rejected scope.
        scope: String,
    },
}

impl Selection {
    /// The issues of `repository` on github.com.
    pub fn github(repository: &Repository) -> Self {
        Self::new(Provider::GITHUB, &format!("github.com/{repository}"))
            .expect("a GitHub repository's characters form a tracker scope")
    }

    /// Name a tracker scope independently of the repository's code host, canonicalising known
    /// providers.
    pub fn new(provider: &str, scope: &str) -> Result<Self, SelectionError> {
        let provider = Provider::parse(provider).map_err(SelectionError::Provider)?;
        let collection = (provider.as_str() == Provider::AZURE_DEVOPS && scope.is_network_url())
            .then(|| Collection::parse(scope).ok())
            .flatten();
        let scope = if let Some(collection) = &collection {
            collection.cloud_organization().map_or_else(
                || collection.url().as_str().to_owned(),
                |org| format!("dev.azure.com/{}", org.to_ascii_lowercase()),
            )
        } else if provider.is_known() {
            scope.to_ascii_lowercase()
        } else {
            scope.to_owned()
        };
        let scope = Token::parse(&scope)
            .map(Scope)
            .map_err(|e| SelectionError::Scope(e.0))?;
        if provider.is_known() {
            let segments = scope.as_str().split('/').filter(|s| !s.is_empty()).count();
            let shaped = match provider.as_str() {
                Provider::GITHUB => scope.as_str().starts_with("github.com/") && segments == 3,
                _ => {
                    collection.is_some()
                        || (scope.as_str().starts_with("dev.azure.com/") && segments == 2)
                }
            };
            if !shaped {
                return Err(SelectionError::Shape {
                    provider: provider.as_str().to_owned(),
                    scope: scope.0.into_inner(),
                });
            }
        }
        Ok(Self { provider, scope })
    }

    /// The selected tracker.
    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    /// Where the selected tracker's ids are unique.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Whether a reference names an item in this tracker scope.
    pub fn contains(&self, item: &Reference) -> bool {
        item.provider == self.provider && item.scope == self.scope
    }
}

impl fmt::Display for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider.as_str(), self.scope.as_str())
    }
}

/// A provider-scoped tracker work item: `provider:scope:native_id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reference {
    provider: Provider,
    scope: Scope,
    native_id: NativeId,
}

/// The fields do not name a tracker work item.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReferenceError {
    /// The provider and scope do not name a tracker.
    #[error(transparent)]
    Selection(SelectionError),
    /// The id is empty or contains whitespace.
    #[error("id `{0}` must be non-empty text without whitespace")]
    NativeId(String),
    /// A known provider's id is not a positive integer.
    #[error("{provider} ids are positive integers, not `{id}`")]
    NotNumeric {
        /// The known provider.
        provider: String,
        /// The rejected id.
        id: String,
    },
}

/// The text does not name a tracker work item.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// Its parts do not name a work item.
    #[error(transparent)]
    Reference(ReferenceError),
    /// A bare id has no selected tracker.
    #[error(
        "`{0}` is a bare id, which needs an explicit tracker scope; pass provider:scope:id or a full work item URL"
    )]
    NeedsTracker(String),
    /// An absolute URL is malformed.
    #[error("invalid absolute work item URL")]
    Url(#[source] url::ParseError),
    /// The text has none of the accepted forms.
    #[error("`{0}` is not an id, `#id`, an absolute work item URL, or `provider:scope:id`")]
    Unrecognised(String),
}

impl Reference {
    /// Build a reference from its stored fields, canonicalising known providers.
    pub fn new(provider: &str, scope: &str, native_id: &str) -> Result<Self, ReferenceError> {
        let Selection { provider, scope } =
            Selection::new(provider, scope).map_err(ReferenceError::Selection)?;
        let mut native_id = Token::parse(native_id)
            .map(NativeId)
            .map_err(|e| ReferenceError::NativeId(e.0))?;
        if provider.is_known() {
            if !native_id.as_str().is_positive_integer() {
                return Err(ReferenceError::NotNumeric {
                    provider: provider.as_str().to_owned(),
                    id: native_id.0.into_inner(),
                });
            }
            native_id = NativeId(
                Token::parse(native_id.as_str().trim_start_matches('0'))
                    .expect("a positive integer without leading zeros is a token"),
            );
        }
        Ok(Self {
            provider,
            scope,
            native_id,
        })
    }

    /// Parse an absolute URL or `provider:scope:id`. Known tracker URLs keep their tracker
    /// identity; other URLs become `url:<scheme>:<remainder>`. A bare `461` or `#461` requires
    /// an explicitly selected tracker; parsing never inspects a code repository.
    pub fn parse(text: &str, tracker: Option<&Selection>) -> Result<Self, ParseError> {
        let text = text.trim();
        let bare = text.strip_prefix('#').unwrap_or(text);
        if bare.is_positive_integer() {
            let tracker = tracker.ok_or_else(|| ParseError::NeedsTracker(text.to_owned()))?;
            return Self::new(tracker.provider.as_str(), tracker.scope.as_str(), bare)
                .map_err(ParseError::Reference);
        }
        if text.is_network_url() {
            let url = Url::parse(text).map_err(ParseError::Url)?;
            if let Some(selection) = tracker
                && selection.provider.as_str() == Provider::AZURE_DEVOPS
                && let Ok(collection) = Collection::parse(selection.scope.as_str())
                && let Some(id) = collection.work_item_id(&url)
            {
                return Self::new(Provider::AZURE_DEVOPS, selection.scope.as_str(), id)
                    .map_err(ParseError::Reference);
            }
            return Self::from_url(&url);
        }
        if let Some(url) = text.strip_prefix("url:")
            && url.is_network_url()
            && Url::parse(url).is_ok()
            && let Some((scheme, remainder)) = url.split_once(':')
        {
            return Self::new(Provider::URL, scheme, remainder).map_err(ParseError::Reference);
        }
        if let Some((provider, rest)) = text.split_once(':')
            && let Some((scope, id)) = rest.rsplit_once(':')
        {
            // A path in code, such as `std::fs::read`, and a time are written almost the same way.
            let code = scope.starts_with(':') || scope.ends_with(':');
            if code || !provider.contains(char::is_alphabetic) {
                return Err(ParseError::Unrecognised(text.to_owned()));
            }
            return Self::new(provider, scope, id).map_err(ParseError::Reference);
        }
        if text.contains(':') && !text.starts_with("url:") {
            return Self::from_url(&Url::parse(text).map_err(ParseError::Url)?);
        }
        Err(ParseError::Unrecognised(text.to_owned()))
    }

    /// A reference for a tracker URL, or a generic `url:` reference for any other URL.
    fn from_url(url: &Url) -> Result<Self, ParseError> {
        let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
        let azure_cloud = url.scheme() == "https" && url.port().is_none();
        match (url.host_str().unwrap_or_default(), segments.as_slice()) {
            ("github.com", [owner, repo, "issues" | "pull", id, ..]) => {
                Self::new(Provider::GITHUB, &format!("github.com/{owner}/{repo}"), id)
                    .map_err(ParseError::Reference)
            }
            (
                "dev.azure.com",
                [org, "_workitems", "edit", id, ..] | [org, _, "_workitems", "edit", id, ..],
            ) if azure_cloud => {
                Self::new(Provider::AZURE_DEVOPS, &format!("dev.azure.com/{org}"), id)
                    .map_err(ParseError::Reference)
            }
            (host, [.., "_workitems", "edit", id])
                if azure_cloud
                    && host
                        .strip_suffix(".visualstudio.com")
                        .is_some_and(|org| !org.is_empty() && !org.contains('.')) =>
            {
                let org = host.trim_end_matches(".visualstudio.com");
                Self::new(Provider::AZURE_DEVOPS, &format!("dev.azure.com/{org}"), id)
                    .map_err(ParseError::Reference)
            }
            _ => {
                let remainder = &url.as_str()[url.scheme().len() + 1..];
                Self::new(Provider::URL, url.scheme(), remainder).map_err(ParseError::Reference)
            }
        }
    }

    /// The owning tracker.
    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    /// Where the id is unique.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// The tracker's id for the item.
    pub fn native_id(&self) -> &NativeId {
        &self.native_id
    }

    /// How people write the item where `selected` is the project's tracker: `#620` in it,
    /// `widget#14` in another GitHub repository, and `AB#123` in another Azure organization.
    pub fn short(&self, selected: Option<&Selection>) -> String {
        let id = self.native_id.as_str();
        // A scope or a page's address ends in its most telling part.
        let last = |text: &str| {
            text.rsplit('/')
                .find(|part| !part.is_empty())
                .map(str::to_owned)
        };
        if selected.is_some_and(|selected| selected.contains(self)) {
            return format!("#{id}");
        }
        match self.provider.as_str() {
            Provider::GITHUB => format!("{}#{id}", last(self.scope.as_str()).unwrap_or_default()),
            Provider::AZURE_DEVOPS => format!("AB#{id}"),
            _ => last(id).unwrap_or_else(|| id.to_owned()),
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}",
            self.provider.as_str(),
            self.scope.as_str(),
            self.native_id.as_str()
        )
    }
}

/// Shapes of text that a reference can be written in.
#[ext(StrExt)]
impl str {
    /// Whether the text is a URL with an authority, such as `https://host/...`.
    fn is_network_url(&self) -> bool {
        self.split_once(':')
            .is_some_and(|(_, remainder)| remainder.starts_with("//"))
    }

    /// Whether the text is a positive decimal integer.
    fn is_positive_integer(&self) -> bool {
        !self.is_empty()
            && self.bytes().all(|b| b.is_ascii_digit())
            && self.bytes().any(|b| b != b'0')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Selection {
        Selection::new("github", "github.com/tj-agents/core").unwrap()
    }

    fn parsed(text: &str) -> String {
        Reference::parse(text, Some(&core())).unwrap().to_string()
    }

    #[test]
    fn bare_and_hash_ids_resolve_against_the_selected_tracker() {
        assert_eq!(parsed("461"), "github:github.com/tj-agents/core:461");
        assert_eq!(parsed("#461"), "github:github.com/tj-agents/core:461");
    }

    #[test]
    fn bare_id_without_a_selected_tracker_is_refused() {
        assert_eq!(
            Reference::parse("461", None),
            Err(ParseError::NeedsTracker("461".to_owned()))
        );
    }

    #[test]
    fn bare_ids_use_an_explicit_tracker_scope_independent_of_the_code_host() {
        let tracker = Selection::new("azure-devops", "dev.azure.com/Contoso").unwrap();
        assert_eq!(
            Reference::parse("#00461", Some(&tracker))
                .unwrap()
                .to_string(),
            "azure-devops:dev.azure.com/contoso:461"
        );
    }

    #[test]
    fn github_issue_and_pull_urls() {
        assert_eq!(
            parsed("https://github.com/TJ-Agents/Agent/issues/76"),
            "github:github.com/tj-agents/agent:76"
        );
        assert_eq!(
            parsed("https://github.com/tj-agents/cli/pull/28?x=1#c"),
            "github:github.com/tj-agents/cli:28"
        );
    }

    #[test]
    fn azure_devops_urls_scope_to_the_organisation() {
        for url in [
            "https://dev.azure.com/Contoso/Web/_workitems/edit/00461",
            "https://dev.azure.com/Contoso/_workitems/edit/461?view=full#discussion",
            "https://contoso.visualstudio.com/Web/_workitems/edit/461/",
            "https://contoso.visualstudio.com/_workitems/edit/461",
        ] {
            assert_eq!(parsed(url), "azure-devops:dev.azure.com/contoso:461");
        }
    }

    #[test]
    fn unknown_urls_round_trip_through_display_and_stored_fields() {
        for (input, canonical) in [
            (
                "HTTPS://Tracker.Example:443/work/../items/APP-12?view=a:b#comment:2",
                "https://tracker.example/items/APP-12?view=a:b#comment:2",
            ),
            (
                "https://tracker.example:8443/project%20one/items/APP-12",
                "https://tracker.example:8443/project%20one/items/APP-12",
            ),
            (
                "http://[::1]:8080/items/12?next=https://example.com/a#details",
                "http://[::1]:8080/items/12?next=https://example.com/a#details",
            ),
            ("tracker://work/items/12", "tracker://work/items/12"),
            ("https://tracker.example", "https://tracker.example/"),
            ("mailto:work@example.com", "mailto:work@example.com"),
            ("custom:ticket-42", "custom:ticket-42"),
        ] {
            let reference = Reference::parse(input, None).unwrap();
            let (scheme, remainder) = canonical.split_once(':').unwrap();
            assert_eq!(reference.provider().as_str(), "url");
            assert_eq!(reference.scope().as_str(), scheme);
            assert_eq!(reference.native_id().as_str(), remainder);
            assert_eq!(reference.to_string(), format!("url:{canonical}"));
            assert_eq!(
                Reference::parse(&reference.to_string(), None).unwrap(),
                reference
            );
            assert_eq!(Reference::new("url", scheme, remainder).unwrap(), reference);
        }
    }

    #[test]
    fn azure_server_references_keep_the_collection_authority_and_path() {
        let scope = "https://tfs.example:8443/tfs/Contoso";
        let tracker = Selection::new(Provider::AZURE_DEVOPS, scope).unwrap();
        let item = Reference::parse("42", Some(&tracker)).unwrap();
        let explicit = format!("azure-devops:{scope}:42");
        assert_eq!(item.to_string(), explicit);
        assert_eq!(Reference::parse(&explicit, None).unwrap(), item);
        let local = format!("{scope}/Project/_workitems/edit/42");
        assert_eq!(Reference::parse(&local, Some(&tracker)).unwrap(), item);
        for cloud in [
            "https://dev.azure.com/Contoso",
            "https://contoso.visualstudio.com",
        ] {
            assert_eq!(
                Reference::new(Provider::AZURE_DEVOPS, cloud, "42")
                    .unwrap()
                    .to_string(),
                "azure-devops:dev.azure.com/contoso:42"
            );
        }
        let custom_port = "https://dev.azure.com:8443/Contoso/Project/_workitems/edit/42";
        assert_eq!(
            Reference::parse(custom_port, None)
                .unwrap()
                .provider()
                .as_str(),
            Provider::URL
        );
        for other in [
            "https://other.example:8443/tfs/Contoso",
            "https://tfs.example/tfs/Contoso",
            "https://tfs.example:8443/tfs/contoso",
            "https://tfs.example:8443/other/Contoso",
            "http://tfs.example:8443/tfs/Contoso",
        ] {
            assert_ne!(
                Reference::new(Provider::AZURE_DEVOPS, other, "42").unwrap(),
                item
            );
            let url = format!("{other}/Project/_workitems/edit/42");
            assert_ne!(Reference::parse(&url, Some(&tracker)).unwrap(), item);
        }
    }

    #[test]
    fn unknown_url_paths_queries_fragments_and_ports_remain_part_of_identity() {
        let original = Reference::parse("https://tracker.example/items/ABC", None).unwrap();
        for other in [
            "https://tracker.example/items/abc",
            "https://tracker.example/items/ABC?view=1",
            "https://tracker.example/items/ABC#comment",
            "https://tracker.example:8443/items/ABC",
            "http://tracker.example/items/ABC",
        ] {
            assert_ne!(original, Reference::parse(other, None).unwrap());
        }
    }

    #[test]
    fn unknown_paths_on_known_hosts_are_still_addressable() {
        for url in [
            "https://github.com/acme/project/discussions/123",
            "https://dev.azure.com/acme/Project/_dashboards/dashboard/123",
        ] {
            assert_eq!(parsed(url), format!("url:{url}"));
        }
    }

    #[test]
    fn explicit_url_provider_values_keep_their_stored_identity() {
        for (scope, id) in [
            ("acme", "APP-12"),
            ("invalid_scheme", "APP-12"),
            ("acme:sub", "APP-12"),
            ("https", "//Tracker.Example:443/items/12?view=a:b"),
            ("https", "//github.com/Acme/App/issues/00461"),
            ("https://tracker.example", "APP-12"),
        ] {
            let reference = Reference::new("url", scope, id).unwrap();
            assert_eq!(reference.provider().as_str(), "url");
            assert_eq!(reference.scope().as_str(), scope);
            assert_eq!(reference.native_id().as_str(), id);
            assert_eq!(
                Reference::parse(&reference.to_string(), None).unwrap(),
                reference
            );
        }
        let reference = Reference::new("url", "acme", "APP:12").unwrap();
        assert_eq!(reference.scope().as_str(), "acme");
        assert_eq!(reference.native_id().as_str(), "APP:12");
    }

    #[test]
    fn explicit_form_accepts_any_provider() {
        assert_eq!(
            parsed("github:github.com/tj-agents/core:473"),
            "github:github.com/tj-agents/core:473"
        );
        assert_eq!(
            parsed("jira:example.atlassian.net:PROJ-12"),
            "jira:example.atlassian.net:PROJ-12"
        );
        let reference = Reference::parse("jira:https://tracker.example:APP-12", None).unwrap();
        assert_eq!(reference.provider().as_str(), "jira");
        assert_eq!(reference.scope().as_str(), "https://tracker.example");
        assert_eq!(reference.native_id().as_str(), "APP-12");
        assert_eq!(reference.to_string(), "jira:https://tracker.example:APP-12");
        assert_eq!(parsed("custom:tenant:ticket-42"), "custom:tenant:ticket-42");
    }

    #[test]
    fn a_path_in_code_and_a_time_are_no_items() {
        for text in ["std::fs::read", "a::b", "a::b:c", "10:30:45"] {
            assert!(Reference::parse(text, None).is_err(), "{text}");
        }
    }

    #[test]
    fn known_providers_need_numeric_ids() {
        assert!(matches!(
            Reference::new("github", "github.com/a/b", "abc"),
            Err(ReferenceError::NotNumeric { .. })
        ));
        assert!(Reference::new("github", "github.com/a/b", "0").is_err());
    }

    #[test]
    fn known_ids_are_canonical_and_scopes_shaped() {
        assert_eq!(
            parsed("github:github.com/a/b:0461"),
            "github:github.com/a/b:461"
        );
        assert!(matches!(
            Reference::new("github", "a/b", "461"),
            Err(ReferenceError::Selection(SelectionError::Shape { .. }))
        ));
        assert!(Reference::new("azure-devops", "dev.azure.com/org/project", "1").is_err());
        assert_eq!(
            parsed("https://contoso.visualstudio.com/DefaultCollection/Web/_workitems/edit/7"),
            "azure-devops:dev.azure.com/contoso:7"
        );
    }

    #[test]
    fn rejects_unrecognised_text() {
        assert!(Reference::parse("not a ref", None).is_err());
        for url in [
            "https://",
            "https://bad host/items/12",
            "https://tracker.example:wrong/items/12",
            "https://[broken/items/12",
            "1http://tracker.example/items/12",
            "url:relative/path",
            "/items/12",
        ] {
            assert!(Reference::parse(url, None).is_err(), "{url}");
        }
        assert!(Reference::new("url", "https", "//bad host/items/12").is_err());
    }
}
