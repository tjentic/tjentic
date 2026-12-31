//! The plugins a project's sessions load and the marketplace that pins them, read from Claude's
//! and Codex's settings in the repository and from the personal layer in the clone's Git folder.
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
use thiserror::Error;

use crate::{
    config::{self, PathExt, StrExt},
    domain::{
        forge::{Oid, Repository, RepositoryError},
        plugin::{self, Declared, Inherited, Listing, Location, Origin, SelectError, Versions},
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
    /// The personal layer holds a table that only the user's own settings may.
    #[error(
        "the [{0}] table belongs in config.toml in your TJ settings folder, for all your projects, not in a clone's"
    )]
    UserTable(&'static str),
    /// A marketplace is declared on GitHub without a repository.
    #[error("invalid repository of the marketplace {name}")]
    Marketplace {
        /// The marketplace.
        name: String,
        /// Why.
        #[source]
        source: RepositoryError,
    },
    /// Codex's or TJ's settings are not TOML with the expected plugins.
    #[error("invalid TOML settings")]
    Toml(#[source] Box<toml::de::Error>),
}

/// A file that lists plugins, in a folder of the repository or of its Git folder.
struct SettingsFile {
    folder: &'static str,
    name: &'static str,
    /// What this text of the file turns on and declares.
    read: fn(&str) -> Result<Settings, ParseError>,
}

/// The `plugin@marketplace` identities a file turns on, and the marketplaces it declares.
type Settings = (BTreeSet<String>, Declared);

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
    #[serde(default, rename = "extraKnownMarketplaces")]
    marketplaces: BTreeMap<String, Marketplace>,
}

/// A marketplace as Claude's settings declare it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Marketplace {
    Published { source: Published },
    Other(IgnoredAny),
}

/// Where a marketplace is published.
#[derive(Deserialize)]
struct Published {
    #[serde(rename = "source")]
    kind: String,
    /// `owner/name`, in a `github` source.
    #[serde(default)]
    repo: String,
    /// The repository's address, in a `git` source.
    #[serde(default)]
    url: String,
    #[serde(rename = "ref")]
    reference: Option<String>,
    /// Where its manifest is, when that isn't `.claude-plugin/marketplace.json`.
    path: Option<String>,
}

impl Marketplace {
    /// Where the marketplace `name` is on GitHub, or `None` for one TJ can't read: published
    /// elsewhere, or with its manifest at a path of its own.
    fn origin(self, name: &str) -> Result<Option<Origin>, ParseError> {
        let Self::Published { source } = self else {
            return Ok(None);
        };
        if source.path.is_some() {
            return Ok(None);
        }
        let repository = match source.kind.as_str() {
            "github" => {
                Repository::parse(&source.repo).map_err(|error| ParseError::Marketplace {
                    name: name.to_owned(),
                    source: error,
                })?
            }
            "git" => match Repository::parse_url(&source.url) {
                Ok(repository) => repository,
                Err(_) => return Ok(None),
            },
            _ => return Ok(None),
        };
        Ok(Some(Origin::new(
            name.to_owned(),
            repository,
            // An empty `ref` names none, so the default branch is read.
            source.reference.filter(|reference| !reference.is_empty()),
        )))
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
    /// Each marketplace this clone declares, by name, as its `owner/name` on GitHub.
    #[serde(default)]
    marketplaces: BTreeMap<String, String>,
    /// How TJ starts Claude Code, which only the user's own `config.toml` sets.
    claude: Option<IgnoredAny>,
    /// Which terminal a handoff opens, which only that file sets too.
    terminal: Option<IgnoredAny>,
}

impl ClaudeSettings {
    fn read(text: &str) -> Result<Settings, ParseError> {
        // An empty file is no settings.
        if text.trim().is_empty() {
            return Ok(Settings::default());
        }
        let settings: Self = serde_json::from_str(text).map_err(ParseError::Json)?;
        let enabled = settings
            .plugins
            .into_iter()
            .filter(|(_, switch)| matches!(switch, Switch::Flag(true)))
            .map(|(identity, _)| identity)
            .collect();
        let marketplaces = settings
            .marketplaces
            .into_iter()
            .map(|(name, marketplace)| {
                let origin = marketplace.origin(&name)?;
                Ok((name, origin))
            })
            .collect::<Result<_, ParseError>>()?;
        Ok((enabled, marketplaces))
    }
}

impl CodexSettings {
    /// What it enables. A marketplace it declares is for a plain `codex` only.
    fn read(text: &str) -> Result<Settings, ParseError> {
        let plugins = toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .plugins;
        // Codex turns a listed plugin on unless it, or else `_default`, says otherwise.
        let fallback = plugins
            .fallback
            .and_then(|plugin| plugin.enabled)
            .unwrap_or(true);
        let enabled = plugins
            .listed
            .into_iter()
            .filter(|(_, plugin)| plugin.enabled.unwrap_or(fallback))
            .map(|(identity, _)| identity)
            .collect();
        Ok((enabled, Declared::new()))
    }
}

impl Personal {
    fn read(text: &str) -> Result<Settings, ParseError> {
        let personal =
            toml::from_str::<Self>(text).map_err(|source| ParseError::Toml(Box::new(source)))?;
        for (table, set) in [("claude", personal.claude), ("terminal", personal.terminal)] {
            if set.is_some() {
                return Err(ParseError::UserTable(table));
            }
        }
        let marketplaces = personal
            .marketplaces
            .into_iter()
            .map(|(name, repository)| match Repository::parse(&repository) {
                Ok(repository) => {
                    let origin = Origin::new(name.clone(), repository, None);
                    Ok((name, Some(origin)))
                }
                Err(source) => Err(ParseError::Marketplace { name, source }),
            })
            .collect::<Result<_, _>>()?;
        Ok((personal.plugins, marketplaces))
    }
}

impl SettingsFile {
    /// What this file's text at `location` enables and declares.
    fn listing(&self, text: &str, location: Location) -> Result<Listing, ReadError> {
        match (self.read)(text.without_byte_order_mark()) {
            Ok((enabled, marketplaces)) => Ok(Listing::new(location, enabled, marketplaces)),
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
        let guessed = match &default {
            Some(branch) => branch.is_guessed(),
            // The main worktree has no commit, so one here is a linked worktree's, and may be
            // anyone's branch.
            None => self
                .0
                .has_commit()
                .map_err(|source| ReadError::DefaultBranch(DefaultBranchError::Query(source)))?,
        };
        if guessed {
            claude = claude.guessing();
        }
        let codex = self.versions(&CODEX, default.as_ref(), &bases)?;
        let personal = self.personal()?;
        checked(
            &claude,
            &codex,
            plugin::Selection::of_session(&claude, &codex, personal.as_ref()),
        )
    }

    /// The plugins a review of a pull request applies, from `repository`, which holds its
    /// commits: what the base branch's head `base` selects, plus what the pull request's head
    /// `head` adds since `merge_base`, so a pull request can't drop a plugin to escape its
    /// rules, and then this clone's personal ones. The base branch alone declares the marketplace.
    pub fn proposed(
        &self,
        repository: &Worktree,
        base: &Oid,
        merge_base: &Oid,
        head: &Oid,
    ) -> Result<plugin::Selection, ReadError> {
        let versions = |file: &SettingsFile| -> Result<Versions, ReadError> {
            let default = committed(repository, file, base, base.as_str())?;
            let inherited = inherited(repository, file, std::slice::from_ref(merge_base))?;
            let head = committed(repository, file, head, head.as_str())?;
            Ok(Versions::new(Some(default), inherited, head))
        };
        let claude = versions(&CLAUDE)?;
        let codex = versions(&CODEX)?;
        let personal = self.personal()?;
        checked(
            &claude,
            &codex,
            plugin::Selection::of_review(&claude, &codex, personal.as_ref()),
        )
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
        let base = inherited(&self.0, file, bases)?;
        let folder = self.0.root().join(file.folder);
        let path = folder.join(file.name);
        // A link would be read here, perhaps from outside the repository, and refused once
        // committed.
        if let Some(link) = [&folder, &path].into_iter().find(|path| path.is_symlink()) {
            return Err(ReadError::Linked { path: link.clone() });
        }
        let text = path
            .read_if_present()
            .map_err(|source| ReadError::File {
                path: path.clone(),
                source,
            })?
            .unwrap_or_default();
        // An absent file reads as an empty one, which each client takes as no settings.
        let checkout = file.listing(&text, Location::new(path))?;
        Ok(Versions::new(default, base, checkout))
    }

    /// The personal layer, when the clone has one.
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

/// `selection`, which both clients' files gave, naming the versions TJ couldn't read where they
/// may be why an entry is refused.
fn checked(
    claude: &Versions,
    codex: &Versions,
    selection: Result<plugin::Selection, SelectError>,
) -> Result<plugin::Selection, ReadError> {
    selection.map_err(|source| {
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
    })
}

/// What the file held at any of `bases`, where a branch left the default branch.
fn inherited(
    worktree: &Worktree,
    file: &SettingsFile,
    bases: &[Oid],
) -> Result<Inherited, ReadError> {
    let mut base = Inherited::default();
    for commit in bases {
        match committed(worktree, file, commit, commit.as_str()) {
            Ok(listing) => base.add(listing),
            // Nothing can repair an old commit, so a version TJ can't read there counts as
            // holding nothing. All the checkout holds in that file then counts as the
            // branch's own, even what a client read through a link at the time.
            Err(
                ReadError::Parse { location, .. }
                | ReadError::Committed {
                    location,
                    source: worktree::FileError::NotRegular { .. },
                },
            ) => base.add_unread(location),
            Err(error) => return Err(error),
        }
    }
    Ok(base)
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
        Ok(bytes) => bytes.unwrap_or_default(),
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
        let enabled = ClaudeSettings::read(
            r#"{"permissions": {}, "enabledPlugins": {
                "example@acme": true, "alpha@acme": false, "omega@acme": ["1.0.0"]}}"#,
        )
        .unwrap();

        assert_eq!(enabled.0, identities(&["example@acme"]));
    }

    #[test]
    fn claude_settings_without_plugins_enable_none() {
        for text in ["", " \n", "{}", r#"{"model": "opus"}"#] {
            assert_eq!(ClaudeSettings::read(text).unwrap().0, identities(&[]));
        }
    }

    #[test]
    fn codex_turns_a_listed_plugin_on_unless_it_says_otherwise() {
        let enabled = CodexSettings::read(
            "model = \"sol\"\n[plugins.\"example@acme\"]\n\
             [plugins.\"alpha@acme\"]\nenabled = true\n\
             [plugins.\"omega@acme\"]\nenabled = false\n",
        )
        .unwrap();

        assert_eq!(enabled.0, identities(&["alpha@acme", "example@acme"]));
    }

    #[test]
    fn codex_default_settles_only_the_plugins_that_do_not_say() {
        let enabled = CodexSettings::read(
            "[plugins._default]\nenabled = false\n[plugins.\"example@acme\"]\n\
             [plugins.\"alpha@acme\"]\nenabled = true\n",
        )
        .unwrap();

        assert_eq!(enabled.0, identities(&["alpha@acme"]));
    }

    #[test]
    fn codex_settings_without_plugins_enable_none() {
        for text in ["", "model = \"sol\"\n", "[plugins]\n"] {
            assert_eq!(CodexSettings::read(text).unwrap().0, identities(&[]));
        }
    }

    #[test]
    fn the_personal_layer_lists_plugins_beside_other_settings() {
        let enabled = Personal::read("plugins = [\"zeta@acme\"]\n[tracker]\ndefault = \"x\"\n");

        assert_eq!(enabled.unwrap().0, identities(&["zeta@acme"]));
        assert!(matches!(
            Personal::read("plugins = \"zeta@acme\"\n"),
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

            let empty = Listing::new(
                Location::new("settings".into()),
                BTreeSet::new(),
                Declared::new(),
            );
            assert_eq!(listing.unwrap(), empty);
        }
    }

    #[test]
    fn claude_declares_a_marketplace_tj_can_pin_only_on_github() {
        let origin = |reference: Option<&str>| {
            let repository = Repository::parse("acme/marketplace").unwrap();
            Some(Origin::new(
                "acme".to_owned(),
                repository,
                reference.map(str::to_owned),
            ))
        };
        for (source, expected) in [
            (
                r#"{"source": "github", "repo": "acme/marketplace"}"#,
                origin(None),
            ),
            (
                r#"{"source": "github", "repo": "acme/marketplace", "ref": ""}"#,
                origin(None),
            ),
            (
                r#"{"source": "git", "url": "https://github.com/acme/marketplace.git", "ref": "v1"}"#,
                origin(Some("v1")),
            ),
            (
                r#"{"source": "git", "url": "https://example.com/acme/marketplace.git"}"#,
                None,
            ),
            (r#"{"source": "directory", "path": "/marketplace"}"#, None),
            (
                r#"{"source": "github", "repo": "acme/marketplace", "path": "other.json"}"#,
                None,
            ),
            (r#""elsewhere""#, None),
        ] {
            let text =
                format!(r#"{{"extraKnownMarketplaces": {{"acme": {{"source": {source}}}}}}}"#);

            let (_, declared) = ClaudeSettings::read(&text).unwrap();

            assert_eq!(declared["acme"], expected, "{source}");
        }
    }

    #[test]
    fn a_marketplace_declared_on_github_without_a_repository_is_refused_by_name() {
        let refused = [
            ClaudeSettings::read(
                r#"{"extraKnownMarketplaces": {"acme": {"source": {"source": "github", "repo": "acme"}}}}"#,
            ),
            Personal::read("[marketplaces]\nacme = \"acme\"\n"),
        ];

        for settings in refused {
            let error = settings.unwrap_err();
            assert!(
                matches!(&error, ParseError::Marketplace { name, .. } if name == "acme"),
                "{error:?}"
            );
        }
    }
}
