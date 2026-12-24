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
use thiserror::Error;

use crate::{
    config::{self, PathExt, StrExt},
    domain::{
        forge::Oid,
        plugin::{self, Listing, Location, SelectError, Versions},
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
    /// Codex's or TJ's settings are not TOML with the expected plugins.
    #[error("invalid TOML settings")]
    Toml(#[source] Box<toml::de::Error>),
}

/// A file that lists plugins, in a folder of the repository or of its Git folder.
struct SettingsFile {
    folder: &'static str,
    name: &'static str,
    /// The `plugin@marketplace` identities that this text of the file turns on.
    enabled: fn(&str) -> Result<BTreeSet<String>, ParseError>,
}

const CLAUDE: SettingsFile = SettingsFile {
    folder: ".claude",
    name: "settings.json",
    enabled: ClaudeSettings::enabled,
};

const CODEX: SettingsFile = SettingsFile {
    folder: ".codex",
    name: "config.toml",
    enabled: CodexSettings::enabled,
};

/// The personal layer, in the Git folder: every worktree of a clone shares it, and Git never
/// commits it.
const PERSONAL: SettingsFile = SettingsFile {
    folder: "tjentic",
    name: "config.toml",
    enabled: Personal::enabled,
};

/// The parts of `.claude/settings.json` read here.
#[derive(Deserialize)]
struct ClaudeSettings {
    #[serde(default, rename = "enabledPlugins")]
    plugins: BTreeMap<String, Switch>,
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
    /// How TJ starts Claude Code, which only the user's own `config.toml` sets.
    claude: Option<IgnoredAny>,
    /// Which terminal a handoff opens, which only that file sets too.
    terminal: Option<IgnoredAny>,
}

impl ClaudeSettings {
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

impl CodexSettings {
    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        let plugins = toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .plugins;
        // Codex turns a listed plugin on unless it, or else `_default`, says otherwise.
        let fallback = plugins
            .fallback
            .and_then(|plugin| plugin.enabled)
            .unwrap_or(true);
        Ok(plugins
            .listed
            .into_iter()
            .filter(|(_, plugin)| plugin.enabled.unwrap_or(fallback))
            .map(|(identity, _)| identity)
            .collect())
    }
}

impl Personal {
    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        let personal =
            toml::from_str::<Self>(text).map_err(|source| ParseError::Toml(Box::new(source)))?;
        for (table, set) in [("claude", personal.claude), ("terminal", personal.terminal)] {
            if set.is_some() {
                return Err(ParseError::UserTable(table));
            }
        }
        Ok(personal.plugins)
    }
}

impl SettingsFile {
    /// What this file's text at `location` enables.
    fn listing(&self, text: &str, location: Location) -> Result<Listing, ReadError> {
        match (self.enabled)(text.without_byte_order_mark()) {
            Ok(enabled) => Ok(Listing::new(location, enabled)),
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
        let claude = self.versions(&CLAUDE, default.as_ref(), &bases)?;
        let codex = self.versions(&CODEX, default.as_ref(), &bases)?;
        let personal = self.personal()?;
        select(&claude, &codex, personal.as_ref())
    }

    /// The plugins a review of a pull request applies, from `repository`, which holds its
    /// commits: what the base branch's head `base` selects, plus what the pull request's head
    /// `head` adds since `merge_base`, so a pull request can't drop a plugin to escape its
    /// rules, and then this clone's personal ones.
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
        select(&claude, &codex, personal.as_ref())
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
        let text = path
            .read_if_present()
            .map_err(|source| ReadError::File {
                path: path.clone(),
                source,
            })?
            .unwrap_or_default();
        // An absent file reads as an empty one, which each client takes as no settings.
        let checkout = file.listing(&text, Location::new(path))?;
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

/// What both clients' files and the personal layer select, naming the versions TJ couldn't
/// read where they may be why an entry is refused.
fn select(
    claude: &Versions,
    codex: &Versions,
    personal: Option<&Listing>,
) -> Result<plugin::Selection, ReadError> {
    plugin::Selection::from_settings(claude, codex, personal).map_err(|source| {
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

/// What the file enabled at any of `bases`, where a branch left the default branch, and the
/// versions there TJ couldn't read.
fn inherited(
    worktree: &Worktree,
    file: &SettingsFile,
    bases: &[Oid],
) -> Result<(BTreeSet<String>, Vec<Location>), ReadError> {
    let mut base = BTreeSet::new();
    let mut unread = Vec::new();
    for commit in bases {
        match committed(worktree, file, commit, commit.as_str()) {
            Ok(listing) => base.extend(listing.into_enabled()),
            // Nothing can repair an old commit, so a version TJ can't read there counts as
            // enabling nothing. All the checkout enables in that file then counts as the
            // branch's own, even what a client read through a link at the time.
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
        let enabled = ClaudeSettings::enabled(
            r#"{"permissions": {}, "enabledPlugins": {
                "example@tommystandards": true, "alpha@tommystandards": false, "omega@tommystandards": ["1.0.0"]}}"#,
        )
        .unwrap();

        assert_eq!(enabled, identities(&["example@tommystandards"]));
    }

    #[test]
    fn claude_settings_without_plugins_enable_none() {
        for text in ["", " \n", "{}", r#"{"model": "opus"}"#] {
            assert_eq!(ClaudeSettings::enabled(text).unwrap(), identities(&[]));
        }
    }

    #[test]
    fn codex_turns_a_listed_plugin_on_unless_it_says_otherwise() {
        let enabled = CodexSettings::enabled(
            "model = \"sol\"\n[plugins.\"example@tommystandards\"]\n\
             [plugins.\"alpha@tommystandards\"]\nenabled = true\n\
             [plugins.\"omega@tommystandards\"]\nenabled = false\n",
        )
        .unwrap();

        assert_eq!(
            enabled,
            identities(&["alpha@tommystandards", "example@tommystandards"])
        );
    }

    #[test]
    fn codex_default_settles_only_the_plugins_that_do_not_say() {
        let enabled = CodexSettings::enabled(
            "[plugins._default]\nenabled = false\n[plugins.\"example@tommystandards\"]\n\
             [plugins.\"alpha@tommystandards\"]\nenabled = true\n",
        )
        .unwrap();

        assert_eq!(enabled, identities(&["alpha@tommystandards"]));
    }

    #[test]
    fn codex_settings_without_plugins_enable_none() {
        for text in ["", "model = \"sol\"\n", "[plugins]\n"] {
            assert_eq!(CodexSettings::enabled(text).unwrap(), identities(&[]));
        }
    }

    #[test]
    fn the_personal_layer_lists_plugins_beside_other_settings() {
        let enabled =
            Personal::enabled("plugins = [\"zeta@tommystandards\"]\n[tracker]\ndefault = \"x\"\n");

        assert_eq!(enabled.unwrap(), identities(&["zeta@tommystandards"]));
        assert!(matches!(
            Personal::enabled("plugins = \"zeta@tommystandards\"\n"),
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

            assert_eq!(listing.unwrap().into_enabled(), identities(&[]));
        }
    }
}
