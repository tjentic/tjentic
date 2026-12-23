//! The plugins a project's sessions load, read from Claude's and Codex's settings in the
//! repository and from the personal layer in the clone's Git folder.
//!
//! The committed settings are read three times: on the default branch, where the checked-out
//! branch left it, and in the checkout, so that a branch loads the project's selection however
//! old it is. [`plugin::Selection`] holds the rule. Nothing outside the repository is read.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    string::FromUtf8Error,
};

use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;
use thiserror::Error;

use crate::{
    config::{self, PathExt, StrExt},
    domain::{
        forge::{Oid, Repository},
        plugin::{
            self, Declaration, Declarations, Inherited, Listing, Location, SelectError, Versions,
        },
    },
    worktree::{self, Branch, DefaultBranchError, GitError, QueryError, Worktree},
};

/// A worktree of a repository that selects plugins.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Checkout(Worktree);

/// Why a project's files give no selection.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The default branch cannot be told.
    #[error("cannot find the repository's default branch")]
    DefaultBranch(#[source] DefaultBranchError),
    /// The point where the checked-out branch left the default branch cannot be told.
    #[error("cannot find where this branch left {branch}")]
    MergeBase {
        /// The default branch.
        branch: String,
        /// Why.
        #[source]
        source: QueryError,
    },
    /// The Git folder that holds the personal layer cannot be found.
    #[error("cannot find the repository's Git folder")]
    CommonDir(#[source] GitError),
    /// A commit's settings file cannot be read.
    #[error("cannot read {location}")]
    Committed {
        /// The file and the commit.
        location: Location,
        /// Why.
        #[source]
        source: worktree::FileError,
    },
    /// A settings file on disk cannot be read.
    #[error("cannot read {}", .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: config::ReadError,
    },
    /// A client's settings file, or its folder, is a symbolic link in the checkout.
    #[error(
        "{} is a symbolic link: the repository must hold the file or folder itself",
        .path.display()
    )]
    Linked {
        /// The link.
        path: PathBuf,
    },
    /// A settings file does not list plugins in the expected shape.
    #[error("cannot parse the plugins in {location}")]
    Parse {
        /// The file.
        location: Location,
        /// Why.
        #[source]
        source: ParseError,
    },
    /// The files name plugins TJ refuses.
    #[error("cannot select this project's plugins")]
    Select(#[source] SelectError),
    /// An entry is refused, and old versions of its file could not be read, which may be why.
    #[error(
        "cannot select this project's plugins (could not read {unread}, where this branch left the default branch, so what the checkout enables there counts as the branch's own)"
    )]
    SelectWithUnread {
        /// The files that could not be read, joined by `and`.
        unread: String,
        /// What is refused.
        #[source]
        source: Box<SelectError>,
    },
}

/// Why a settings file's text lists no plugins.
#[derive(Debug, Error)]
pub enum ParseError {
    /// The committed file is not text.
    #[error("the file is not UTF-8 text")]
    Encoding(#[source] FromUtf8Error),
    /// Claude's settings are not JSON with an `enabledPlugins` table.
    #[error("invalid Claude settings")]
    Json(#[source] serde_json::Error),
    /// Codex's or TJ's settings are not TOML with the expected plugins.
    #[error("invalid TOML settings")]
    Toml(#[source] Box<toml::de::Error>),
    /// The personal layer declares a marketplace by something that names no repository.
    #[error(
        "[marketplaces] gives {name} as {repository:?}, which isn't a GitHub repository: write it as {name} = \"<owner>/<repository>\""
    )]
    Repository {
        /// The marketplace.
        name: String,
        /// What its source gives.
        repository: String,
    },
}

/// A file that lists plugins, in a folder of the repository or of its Git folder.
struct SettingsFile {
    folder: &'static str,
    name: &'static str,
    /// What this text of the file enables and declares.
    read: fn(&str) -> Result<Contents, ParseError>,
}

/// What a settings file's text enables, as `plugin@marketplace` identities, and the
/// marketplaces it declares.
struct Contents {
    enabled: BTreeSet<String>,
    /// Those Codex's file names only to turn them off.
    off: BTreeSet<String>,
    declared: Declarations,
}

const CLAUDE: SettingsFile = SettingsFile {
    folder: ".claude",
    name: "settings.json",
    read: ClaudeSettings::read,
};

const CODEX: SettingsFile = SettingsFile {
    folder: ".codex",
    name: "config.toml",
    read: CodexSettings::read,
};

/// The personal layer, in the Git folder: every worktree of a clone shares it, and Git never
/// commits it.
const PERSONAL: SettingsFile = SettingsFile {
    folder: "tjentic",
    name: "config.toml",
    read: Personal::read,
};

/// The parts of `.claude/settings.json` read here.
#[derive(Deserialize)]
struct ClaudeSettings {
    #[serde(default, rename = "enabledPlugins")]
    plugins: BTreeMap<String, Switch>,
    /// Each read by itself, so one TJ can't read stops only a project that uses it.
    #[serde(default, rename = "extraKnownMarketplaces")]
    marketplaces: Value,
}

/// A marketplace Claude's settings declare.
#[derive(Deserialize)]
struct KnownMarketplace {
    source: MarketplaceSource,
}

/// Where a declared marketplace is published. Only a GitHub repository holds pins TJ reads.
#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
enum MarketplaceSource {
    /// `owner/name` on GitHub.
    Github {
        repo: String,
        #[serde(flatten)]
        place: Place,
    },
    /// A Git URL, which is on GitHub when it starts `https://github.com/`.
    Git {
        url: String,
        #[serde(flatten)]
        place: Place,
    },
    /// A URL, folder or file, which holds no pins TJ reads.
    #[serde(other)]
    Elsewhere,
}

/// Where in its repository a marketplace is.
#[derive(Deserialize)]
struct Place {
    /// The branch, tag or commit to read it at, rather than the default branch.
    #[serde(rename = "ref")]
    reference: Option<String>,
    /// Its manifest, where it isn't [`MANIFEST`].
    path: Option<String>,
}

/// The manifest TJ reads, and Claude by default, in a marketplace's repository.
const MANIFEST: &str = ".claude-plugin/marketplace.json";

impl From<MarketplaceSource> for Declaration {
    fn from(source: MarketplaceSource) -> Self {
        let (written, repository, place) = match source {
            MarketplaceSource::Github { repo, place } => {
                let repository = Repository::parse(&repo);
                (repo, repository, place)
            }
            MarketplaceSource::Git { url, place } if url.starts_with("https://github.com/") => {
                let repository = Repository::parse_url(&url);
                (url, repository, place)
            }
            MarketplaceSource::Git { .. } | MarketplaceSource::Elsewhere => return Self::Elsewhere,
        };
        match (repository, place) {
            (
                _,
                Place {
                    path: Some(path), ..
                },
            ) if path.trim_start_matches("./") != MANIFEST => Self::Elsewhere,
            (Ok(repository), Place { reference, .. }) => Self::GitHub {
                repository,
                reference,
            },
            (Err(_), _) => Self::Unclear(written),
        }
    }
}

/// Claude turns a plugin on only for `true`; it accepts a list of versions and leaves it off.
#[derive(Deserialize)]
#[serde(untagged)]
enum Switch {
    Flag(bool),
    Other(IgnoredAny),
}

/// The parts of `.codex/config.toml` read here.
#[derive(Deserialize)]
struct CodexSettings {
    #[serde(default)]
    plugins: CodexPlugins,
}

/// Codex's `[plugins]` table.
#[derive(Default, Deserialize)]
struct CodexPlugins {
    /// `[plugins._default]`, which is no plugin.
    #[serde(rename = "_default")]
    fallback: Option<CodexPlugin>,
    #[serde(flatten)]
    listed: BTreeMap<String, CodexPlugin>,
}

#[derive(Deserialize)]
struct CodexPlugin {
    enabled: Option<bool>,
}

/// The parts of the personal layer read here. Its other keys belong to other features.
#[derive(Deserialize)]
struct Personal {
    #[serde(default)]
    plugins: BTreeSet<String>,
    /// Marketplaces on GitHub by name, each `owner/name`, for a repository that declares none.
    #[serde(default)]
    marketplaces: BTreeMap<String, String>,
}

impl ClaudeSettings {
    fn read(text: &str) -> Result<Contents, ParseError> {
        Ok(Contents {
            enabled: Self::enabled(text)?,
            off: BTreeSet::new(),
            declared: Self::declared(text)?,
        })
    }

    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        // An empty file is no settings.
        if text.trim().is_empty() {
            return Ok(BTreeSet::new());
        }
        let settings: Self = serde_json::from_str(text).map_err(ParseError::Json)?;
        Ok(settings
            .plugins
            .into_iter()
            .filter(|(_, switch)| matches!(switch, Switch::Flag(true)))
            .map(|(identity, _)| identity)
            .collect())
    }
}

impl ClaudeSettings {
    fn declared(text: &str) -> Result<Declarations, ParseError> {
        if text.trim().is_empty() {
            return Ok(Declarations::default());
        }
        let settings: Self = serde_json::from_str(text).map_err(ParseError::Json)?;
        let Value::Object(marketplaces) = settings.marketplaces else {
            return Ok(Declarations::default());
        };
        Ok(marketplaces
            .into_iter()
            .map(|(name, marketplace)| {
                let written = marketplace.to_string();
                let declaration = serde_json::from_value::<KnownMarketplace>(marketplace)
                    .map_or(Declaration::Unclear(written), |known| known.source.into());
                (name, declaration)
            })
            .collect())
    }
}

impl CodexSettings {
    /// Codex's own declarations aren't read: TJ reads the marketplace from Claude's.
    fn read(text: &str) -> Result<Contents, ParseError> {
        let (enabled, off) = Self::switches(text)?;
        Ok(Contents {
            enabled,
            off,
            declared: Declarations::default(),
        })
    }

    /// The plugins it turns on, and those it turns off.
    fn switches(text: &str) -> Result<(BTreeSet<String>, BTreeSet<String>), ParseError> {
        let plugins = toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .plugins;
        // Codex turns a listed plugin on unless it, or else `_default`, says otherwise.
        let fallback = plugins
            .fallback
            .and_then(|plugin| plugin.enabled)
            .unwrap_or(true);
        let (mut on, mut off) = (BTreeSet::new(), BTreeSet::new());
        for (identity, plugin) in plugins.listed {
            if plugin.enabled.unwrap_or(fallback) {
                on.insert(identity);
            } else {
                off.insert(identity);
            }
        }
        Ok((on, off))
    }
}

impl Personal {
    fn read(text: &str) -> Result<Contents, ParseError> {
        Ok(Contents {
            enabled: Self::enabled(text)?,
            off: BTreeSet::new(),
            declared: Self::declared(text)?,
        })
    }

    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        Ok(toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .plugins)
    }

    fn declared(text: &str) -> Result<Declarations, ParseError> {
        toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .marketplaces
            .into_iter()
            .map(|(name, repository)| match Repository::parse(&repository) {
                Ok(repository) => Ok((
                    name,
                    Declaration::GitHub {
                        repository,
                        reference: None,
                    },
                )),
                Err(_) => Err(ParseError::Repository { name, repository }),
            })
            .collect()
    }
}

impl SettingsFile {
    /// What this file's text at `location` enables.
    fn listing(&self, text: &str, location: Location) -> Result<Listing, ReadError> {
        match (self.read)(text.without_byte_order_mark()) {
            Ok(contents) => Ok(Listing::new(location, contents.enabled)
                .turning_off(contents.off)
                .declaring(contents.declared)),
            Err(source) => Err(ReadError::Parse { location, source }),
        }
    }

    /// The path as Git names it.
    fn tracked(&self) -> String {
        format!("{}/{}", self.folder, self.name)
    }
}

impl Checkout {
    /// The checkout in `worktree`.
    pub fn new(worktree: Worktree) -> Self {
        Self(worktree)
    }

    /// The plugins that a session in this checkout loads.
    pub fn selection(&self) -> Result<plugin::Selection, ReadError> {
        let default = self.0.default_branch().map_err(ReadError::DefaultBranch)?;
        let bases = match &default {
            Some(branch) => {
                self.0
                    .merge_bases(branch.commit())
                    .map_err(|source| ReadError::MergeBase {
                        branch: branch.name().to_owned(),
                        source,
                    })?
            }
            None => Vec::new(),
        };
        let mut claude = self.versions(&CLAUDE, default.as_ref(), &bases)?;
        if self
            .0
            .default_is_guessed()
            .map_err(|source| ReadError::DefaultBranch(DefaultBranchError::Query(source)))?
        {
            claude = claude.guessing();
        }
        let codex = self.versions(&CODEX, default.as_ref(), &bases)?;
        let personal = self.personal()?;
        plugin::Selection::from_settings(&claude, &codex, personal.as_ref())
            .map_err(|source| refused(source, &claude, &codex))
    }

    /// The plugins a review of a pull request applies, from `repository`, which holds its
    /// commits: what the base branch's head `base` selects, plus what the pull request's head
    /// `head` adds since `merge_base`, so a pull request can't drop a plugin to escape its
    /// rules, and then this clone's personal ones. The marketplace is the base branch's.
    pub fn proposed(
        &self,
        repository: &Worktree,
        base: &Oid,
        merge_base: &Oid,
        head: &Oid,
    ) -> Result<plugin::Selection, ReadError> {
        let versions = |file: &SettingsFile| -> Result<Versions, ReadError> {
            let default = committed(repository, file, base, base.as_str())?;
            let (inherited, unread) =
                inherited(repository, file, std::slice::from_ref(merge_base))?;
            let head = committed(repository, file, head, head.as_str())?;
            Ok(Versions::new(Some(default), inherited, unread, head))
        };
        let claude = versions(&CLAUDE)?;
        let codex = versions(&CODEX)?;
        let personal = self.personal()?;
        plugin::Selection::for_review(&claude, &codex, personal.as_ref())
            .map_err(|source| refused(source, &claude, &codex))
    }

    fn versions(
        &self,
        file: &SettingsFile,
        default: Option<&Branch>,
        bases: &[Oid],
    ) -> Result<Versions, ReadError> {
        let default = default
            .map(|branch| committed(&self.0, file, branch.commit(), branch.name()))
            .transpose()?;
        let (base, unread) = inherited(&self.0, file, bases)?;
        let folder = self.0.root().join(file.folder);
        let path = folder.join(file.name);
        // A link would be read here, perhaps from outside the repository, and refused once
        // committed.
        if let Some(link) = [&folder, &path].into_iter().find(|path| path.is_symlink()) {
            return Err(ReadError::Linked { path: link.clone() });
        }
        let text = path.read_if_present().map_err(|source| ReadError::File {
            path: path.clone(),
            source,
        })?;
        // An absent file enables nothing, as each client takes it.
        let location = Location::new(path);
        let checkout = match text {
            Some(text) => file.listing(&text, location)?,
            None => Listing::missing(location),
        };
        Ok(Versions::new(default, base, unread, checkout))
    }

    /// The personal layer's plugins, when the clone has one.
    fn personal(&self) -> Result<Option<Listing>, ReadError> {
        let path = self
            .0
            .common_dir()
            .map_err(ReadError::CommonDir)?
            .join(PERSONAL.folder)
            .join(PERSONAL.name);
        let text = path.read_if_present().map_err(|source| ReadError::File {
            path: path.clone(),
            source,
        })?;
        text.map(|text| PERSONAL.listing(&text, Location::new(path)))
            .transpose()
    }
}

/// `source`, naming the versions of both clients' files TJ couldn't read where they may be why.
fn refused(source: SelectError, claude: &Versions, codex: &Versions) -> ReadError {
    let unread: Vec<String> = [claude, codex]
        .into_iter()
        .flat_map(|versions| versions.unread_behind(&source))
        .map(Location::to_string)
        .collect();
    if unread.is_empty() {
        ReadError::Select(source)
    } else {
        ReadError::SelectWithUnread {
            unread: unread.join(" and "),
            source: Box::new(source),
        }
    }
}

/// What the file held at any of `bases`, where a branch left the default branch, and the
/// versions there TJ couldn't read.
fn inherited(
    worktree: &Worktree,
    file: &SettingsFile,
    bases: &[Oid],
) -> Result<(Inherited, Vec<Location>), ReadError> {
    let mut base = Inherited::default();
    let mut unread = Vec::new();
    for commit in bases {
        match committed(worktree, file, commit, commit.as_str()) {
            Ok(listing) => base.add(listing),
            // Nothing can repair an old commit, so a version TJ can't read there counts as
            // holding nothing. All the checkout enables or declares in that file then counts as
            // the branch's own, even what a client read through a link at the time.
            Err(
                ReadError::Parse { location, .. }
                | ReadError::Committed {
                    location,
                    source: worktree::FileError::NotRegular { .. },
                },
            ) => unread.push(location),
            Err(error) => return Err(error),
        }
    }
    Ok((base, unread))
}

/// What `commit` of `worktree`'s repository, shown as `revision`, enables in the file. Nothing
/// where it has no file.
fn committed(
    worktree: &Worktree,
    file: &SettingsFile,
    commit: &Oid,
    revision: &str,
) -> Result<Listing, ReadError> {
    let tracked = file.tracked();
    let location = Location::committed(PathBuf::from(&tracked), revision.to_owned());
    let bytes = match worktree.file_at(commit, &tracked) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(Listing::missing(location)),
        Err(source) => return Err(ReadError::Committed { location, source }),
    };
    match String::from_utf8(bytes) {
        Ok(text) => file.listing(&text, location),
        Err(source) => Err(ReadError::Parse {
            location,
            source: ParseError::Encoding(source),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identities(enabled: &[&str]) -> BTreeSet<String> {
        enabled
            .iter()
            .map(|&identity| identity.to_owned())
            .collect()
    }

    #[test]
    fn claude_turns_a_plugin_on_only_for_true() {
        let enabled = ClaudeSettings::enabled(
            r#"{"permissions": {}, "enabledPlugins": {
                "example@acme": true, "alpha@acme": false, "omega@acme": ["1.0.0"]}}"#,
        )
        .unwrap();

        assert_eq!(enabled, identities(&["example@acme"]));
    }

    #[test]
    fn claude_settings_without_plugins_enable_none() {
        for text in ["", " \n", "{}", r#"{"model": "opus"}"#] {
            assert_eq!(ClaudeSettings::enabled(text).unwrap(), identities(&[]));
        }
    }

    #[test]
    fn codex_turns_a_listed_plugin_on_unless_it_says_otherwise() {
        let (enabled, off) = CodexSettings::switches(
            "model = \"sol\"\n[plugins.\"example@acme\"]\n\
             [plugins.\"alpha@acme\"]\nenabled = true\n\
             [plugins.\"omega@acme\"]\nenabled = false\n",
        )
        .unwrap();

        assert_eq!(enabled, identities(&["alpha@acme", "example@acme"]));
        assert_eq!(off, identities(&["omega@acme"]));
    }

    #[test]
    fn codex_default_settles_only_the_plugins_that_do_not_say() {
        let (enabled, off) = CodexSettings::switches(
            "[plugins._default]\nenabled = false\n[plugins.\"example@acme\"]\n\
             [plugins.\"alpha@acme\"]\nenabled = true\n",
        )
        .unwrap();

        assert_eq!(enabled, identities(&["alpha@acme"]));
        assert_eq!(off, identities(&["example@acme"]));
    }

    #[test]
    fn codex_settings_without_plugins_enable_none() {
        for text in ["", "model = \"sol\"\n", "[plugins]\n"] {
            assert_eq!(CodexSettings::switches(text).unwrap().0, identities(&[]));
        }
    }

    #[test]
    fn the_personal_layer_lists_plugins_beside_other_settings() {
        let enabled = Personal::enabled("plugins = [\"zeta@acme\"]\n[tracker]\ndefault = \"x\"\n");

        assert_eq!(enabled.unwrap(), identities(&["zeta@acme"]));
        assert!(matches!(
            Personal::enabled("plugins = \"zeta@acme\"\n"),
            Err(ParseError::Toml(_))
        ));
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_settings() {
        for file in [CLAUDE, CODEX] {
            let text = if file.folder == ".claude" {
                "\u{feff}{}"
            } else {
                "\u{feff}[plugins]\n"
            };

            let listing = file.listing(text, Location::new("settings".into()));

            assert_eq!(
                listing.unwrap(),
                Listing::new(Location::new("settings".into()), BTreeSet::new())
            );
        }
    }

    fn on_github(repository: &str, reference: Option<&str>) -> Declaration {
        Declaration::GitHub {
            repository: Repository::parse(repository).unwrap(),
            reference: reference.map(str::to_owned),
        }
    }

    /// What `.claude/settings.json` declares, when `sources` are its marketplaces' sources.
    fn declared(sources: &[(&str, &str)]) -> Declarations {
        let marketplaces: Vec<String> = sources
            .iter()
            .map(|(name, source)| format!(r#""{name}": {{"source": {source}}}"#))
            .collect();
        ClaudeSettings::declared(&format!(
            r#"{{"extraKnownMarketplaces": {{{}}}}}"#,
            marketplaces.join(", ")
        ))
        .unwrap()
    }

    #[test]
    fn claude_declares_the_marketplaces_it_names_on_github_and_elsewhere() {
        assert_eq!(
            declared(&[
                (
                    "acme",
                    r#"{"source": "github", "repo": "acme/marketplace"}"#
                ),
                (
                    "beta",
                    r#"{"source": "git", "url": "https://github.com/acme/beta.git", "ref": "v1"}"#
                ),
                (
                    "lab",
                    r#"{"source": "git", "url": "https://gitlab.com/acme/lab.git"}"#
                ),
                ("local", r#"{"source": "directory", "path": "/plugins"}"#),
                (
                    "nested",
                    r#"{"source": "github", "repo": "acme/all", "path": "sub/marketplace.json"}"#
                ),
            ]),
            [
                ("acme", on_github("acme/marketplace", None)),
                ("beta", on_github("acme/beta", Some("v1"))),
                ("lab", Declaration::Elsewhere),
                ("local", Declaration::Elsewhere),
                ("nested", Declaration::Elsewhere),
            ]
            .map(|(name, declaration)| (name.to_owned(), declaration))
            .into_iter()
            .collect()
        );
    }

    #[test]
    fn a_marketplace_declared_by_no_repository_leaves_the_settings_readable() {
        for (source, written) in [
            (r#"{"source": "github", "repo": "acme"}"#, "acme"),
            (
                r#"{"source": "git", "url": "https://github.com/acme"}"#,
                "https://github.com/acme",
            ),
            (
                r#"{"source": "github"}"#,
                r#"{"source":{"source":"github"}}"#,
            ),
        ] {
            assert_eq!(
                declared(&[("acme", source)]),
                [("acme".to_owned(), Declaration::Unclear(written.to_owned()))]
                    .into_iter()
                    .collect()
            );
        }
        assert_eq!(
            ClaudeSettings::declared(r#"{"extraKnownMarketplaces": null}"#).unwrap(),
            Declarations::default()
        );
    }

    #[test]
    fn the_personal_layer_declares_marketplaces_by_repository() {
        let declared = Personal::declared(
            "plugins = [\"zeta@acme\"]\n[marketplaces]\nacme = \"acme/marketplace\"\n",
        );

        assert_eq!(
            declared.unwrap(),
            [("acme".to_owned(), on_github("acme/marketplace", None))]
                .into_iter()
                .collect()
        );
        assert_eq!(
            Personal::declared("[marketplaces]\nacme = \"acme\"\n")
                .unwrap_err()
                .to_string(),
            "[marketplaces] gives acme as \"acme\", which isn't a GitHub repository: write it as \
             acme = \"<owner>/<repository>\""
        );
    }
}
