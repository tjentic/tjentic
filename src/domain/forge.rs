use std::{fmt, num::NonZeroU32};

use thiserror::Error;

const GITHUB: &str = "https://github.com/";
/// The path segment of an issue's URL.
const ISSUES: &str = "issues";
/// The path segment of a pull request's URL.
const PULL: &str = "pull";

/// A GitHub repository: `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repository {
    owner: String,
    name: String,
}

/// The text does not name a GitHub repository.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a GitHub repository `owner/name`")]
pub struct RepositoryError(String);

impl Repository {
    /// Parse `owner/name`, each part made of ASCII letters, digits, `-`, `_` and `.`.
    pub fn parse(text: &str) -> Result<Self, RepositoryError> {
        let invalid = || RepositoryError(text.to_owned());
        let (owner, name) = text.split_once('/').ok_or_else(invalid)?;
        for part in [owner, name] {
            if matches!(part, "" | "." | "..")
                || !part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            {
                return Err(invalid());
            }
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// Parse the repository an HTTPS GitHub `url` names, as git takes it, with or without `.git`.
    pub fn parse_url(url: &str) -> Result<Self, RepositoryError> {
        let name = url
            .strip_prefix("https://github.com/")
            .ok_or_else(|| RepositoryError(url.to_owned()))?
            .trim_end_matches('/');
        Self::parse(name.strip_suffix(".git").unwrap_or(name))
    }

    /// Parse the repository a clone's remote `url` names, in any form Git takes: HTTPS, SSH or
    /// `git@host:owner/name`. It is the last two parts of the path, whatever the host.
    pub(crate) fn parse_remote(url: &str) -> Result<Self, RepositoryError> {
        let path = url.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let mut parts = path.rsplit(['/', ':']);
        let (Some(name), Some(owner)) = (parts.next(), parts.next()) else {
            return Err(RepositoryError(url.to_owned()));
        };
        Self::parse(&format!("{owner}/{name}"))
    }

    /// The user or organization that owns it.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Its name within the owner.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether `other` names the same repository. GitHub ignores the case of both parts.
    pub(crate) fn is(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// A GitHub URL must identify a single issue or pull request.
#[derive(Debug, Error)]
pub enum ReferenceError {
    /// The URL does not have the scheme, host and path of the expected resource.
    #[error("expected https://github.com/OWNER/REPO/{0}/NUMBER")]
    Format(&'static str),
    /// The repository is not `owner/name`.
    #[error("invalid repository name")]
    Repository(#[source] RepositoryError),
    /// GitHub numbers are positive decimal integers.
    #[error("invalid GitHub issue or pull request number")]
    Number,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Reference {
    url: String,
    repository: Repository,
    number: u32,
}

impl Reference {
    /// Its canonical URL, `kind` being [`ISSUES`] or [`PULL`], whatever spelling of the number was
    /// parsed.
    fn write(&self, f: &mut fmt::Formatter<'_>, kind: &'static str) -> fmt::Result {
        write!(f, "{GITHUB}{}/{kind}/{}", self.repository, self.number)
    }

    fn parse(url: &str, kind: &'static str) -> Result<Self, ReferenceError> {
        let mut parts = url
            .strip_prefix(GITHUB)
            .ok_or(ReferenceError::Format(kind))?
            .split('/');
        let (Some(owner), Some(repo), Some(resource), Some(number), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(ReferenceError::Format(kind));
        };
        if resource != kind {
            return Err(ReferenceError::Format(kind));
        }
        let repository =
            Repository::parse(&format!("{owner}/{repo}")).map_err(ReferenceError::Repository)?;
        // Preview issue URLs retained the spelling accepted by u32::from_str.
        // Pull request links come from GitHub and retain their unsigned URL syntax.
        if kind == PULL && !number.bytes().all(|c| c.is_ascii_digit()) {
            return Err(ReferenceError::Number);
        }
        let number = number
            .parse()
            .ok()
            .filter(|&number| number > 0)
            .ok_or(ReferenceError::Number)?;
        Ok(Self {
            url: url.to_owned(),
            repository,
            number,
        })
    }
}

/// The issue whose closing pull requests supply observations for the wait.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IssueRef(Reference);

impl IssueRef {
    /// Validate the HTTPS URL of a GitHub issue.
    pub fn parse(url: &str) -> Result<Self, ReferenceError> {
        Reference::parse(url, ISSUES).map(Self)
    }
    /// Borrow the original URL used to persist this link.
    pub fn as_str(&self) -> &str {
        &self.0.url
    }
    pub(crate) fn repository(&self) -> &Repository {
        &self.0.repository
    }
    pub(crate) fn number(&self) -> u32 {
        self.0.number
    }
}

/// Its canonical full URL, for naming it in text instead of a bare `#14`.
impl fmt::Display for IssueRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.write(f, ISSUES)
    }
}

/// A link to one specific GitHub pull request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PullRef(Reference);

impl PullRef {
    /// Validate the HTTPS URL of a GitHub pull request.
    pub fn parse(url: &str) -> Result<Self, ReferenceError> {
        Reference::parse(url, PULL).map(Self)
    }
    /// Pull request `number` of `repository`, at its canonical URL.
    pub fn new(repository: Repository, number: NonZeroU32) -> Self {
        Self(Reference {
            url: format!("{GITHUB}{repository}/{PULL}/{number}"),
            repository,
            number: number.get(),
        })
    }
    /// Borrow the original URL used to persist this link.
    pub fn as_str(&self) -> &str {
        &self.0.url
    }
    pub(crate) fn repository(&self) -> &Repository {
        &self.0.repository
    }
    pub(crate) fn number(&self) -> u32 {
        self.0.number
    }
}

/// Its canonical full URL, for naming it in text instead of a bare `#14`.
impl fmt::Display for PullRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.write(f, PULL)
    }
}

/// A complete SHA-1 or SHA-256 Git object identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Oid(String);

/// The candidate revision is not a full hexadecimal Git object name.
#[derive(Debug, Error)]
#[error("invalid Git object id: expected 40 or 64 hexadecimal digits")]
pub struct OidError;

impl Oid {
    /// Accept full object names and normalize hexadecimal case.
    pub fn parse(value: &str) -> Result<Self, OidError> {
        if matches!(value.len(), 40 | 64) && value.bytes().all(|c| c.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err(OidError)
        }
    }
    /// Borrow the canonical hexadecimal encoding.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first seven digits, as Git abbreviates a commit for people to read.
    pub fn short(&self) -> &str {
        &self.0[..7]
    }
}

/// The state of a linked pull request at the time GitHub answered.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    /// The pull request is still open.
    Open,
    /// The pull request was closed without a merge.
    Closed,
    /// GitHub confirmed the merge and identified the resulting commit.
    Merged(Oid),
}

/// One observed pull request and its most recent head.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pull {
    reference: PullRef,
    head: Oid,
    state: State,
}

impl Pull {
    /// Capture an observation of the given candidate.
    pub fn new(reference: PullRef, head: Oid, state: State) -> Self {
        Self {
            reference,
            head,
            state,
        }
    }
    /// Identify the observed pull request.
    pub fn reference(&self) -> &PullRef {
        &self.reference
    }
    /// Identify the candidate revision seen by GitHub.
    pub fn head(&self) -> &Oid {
        &self.head
    }
    /// Borrow the lifecycle information included in this observation.
    pub fn state(&self) -> &State {
        &self.state
    }
}

/// Whether the issue still identifies a single candidate without ambiguity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Links {
    /// Exactly one pull request closes the issue.
    Single(Pull),
    /// The issue has zero or several closing pull requests.
    NotSingle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_identify_one_expected_resource() {
        let issue = IssueRef::parse("https://github.com/tools/engine/issues/13").unwrap();
        assert_eq!(
            (
                issue.repository().owner(),
                issue.repository().name(),
                issue.number()
            ),
            ("tools", "engine", 13)
        );
        let preview_url = "https://github.com/tools/engine/issues/+0010";
        let preview = IssueRef::parse(preview_url).unwrap();
        assert_eq!(preview.as_str(), preview_url);
        assert_eq!(preview.number(), 10);
        for url in [
            "https://github.com/tools/engine/issues/13",
            "https://github.com/tools/engine/pull/0",
            "https://github.com/tools/engine/pull/1?query",
            "https://github.com/tools/../pull/1",
            "https://github.com/tools/engine/pull/+1",
        ] {
            assert!(PullRef::parse(url).is_err());
        }
    }

    #[test]
    fn pull_requests_and_issues_are_named_by_their_full_url_never_a_bare_number() {
        let pull = PullRef::parse("https://github.com/tools/engine/pull/14").unwrap();
        let issue = IssueRef::parse("https://github.com/tools/engine/issues/14").unwrap();
        let text = format!("{pull} closes {issue}");
        assert_eq!(
            text,
            "https://github.com/tools/engine/pull/14 closes https://github.com/tools/engine/issues/14"
        );
        assert!(!text.contains('#'), "{text}");
        let preview = IssueRef::parse("https://github.com/tools/engine/issues/+0014").unwrap();
        assert_eq!(
            preview.to_string(),
            "https://github.com/tools/engine/issues/14"
        );
        let numbered = PullRef::new(
            Repository::parse("tools/engine").unwrap(),
            NonZeroU32::new(14).unwrap(),
        );
        assert_eq!(numbered, pull);
        assert_eq!(numbered.to_string(), pull.to_string());
    }

    #[test]
    fn repositories_are_an_owner_and_a_name_of_plain_characters() {
        let repository = Repository::parse("Paper/Widget.rs").unwrap();
        assert_eq!(
            (repository.owner(), repository.name()),
            ("Paper", "Widget.rs")
        );
        assert_eq!(repository.to_string(), "Paper/Widget.rs");
        for bad in [
            "paper",
            "paper/",
            "/widget",
            "paper/widget/x",
            "pa per/w",
            "../w",
            "paper/..",
        ] {
            assert_eq!(
                Repository::parse(bad),
                Err(RepositoryError(bad.to_owned())),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_remote_names_its_repository_in_every_form_git_takes() {
        for url in [
            "https://github.com/paper/widget.git",
            "https://user@github.com/paper/widget/",
            "ssh://git@github.com/paper/widget.git",
            "git@github.com:paper/widget.git",
        ] {
            assert_eq!(
                Repository::parse_remote(url).unwrap().to_string(),
                "paper/widget",
                "{url}"
            );
        }
        assert!(Repository::parse_remote("widget").is_err());
    }

    #[test]
    fn accepts_full_git_names_and_canonicalizes_case() {
        for len in [40, 64] {
            assert_eq!(
                Oid::parse(&"A".repeat(len)).unwrap().as_str(),
                "a".repeat(len)
            );
        }
        assert!(Oid::parse(&"0".repeat(39)).is_err());
        assert!(Oid::parse(&"g".repeat(40)).is_err());
    }
}
