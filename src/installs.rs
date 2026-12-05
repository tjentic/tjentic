use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde::Deserialize;
use thiserror::Error;

use crate::{domain::plugin::Revision, worktree::REPOSITORY_VARIABLES};

/// The plugin copies Claude Code installed, as its own record in the profile lists them.
#[derive(Debug, Default)]
pub struct Claude(Vec<(String, String, PathBuf)>);

/// Claude's record of its installs could not be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The record.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The file isn't the record Claude writes.
    #[error("{} isn't Claude's record of its plugin installs", .path.display())]
    Shape {
        /// The record.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
}

#[derive(Deserialize)]
struct File {
    plugins: BTreeMap<String, Vec<Entry>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    install_path: PathBuf,
    git_commit_sha: Option<String>,
}

impl Claude {
    /// The installs `plugins/installed_plugins.json` in the Claude `profile` lists; none when
    /// Claude has installed nothing there.
    pub fn read(profile: &Path) -> Result<Self, ReadError> {
        let path = profile.join("plugins").join("installed_plugins.json");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(source) => return Err(ReadError::Read { path, source }),
        };
        let file: File =
            serde_json::from_str(&text).map_err(|source| ReadError::Shape { path, source })?;
        Ok(Self(
            file.plugins
                .into_iter()
                .flat_map(|(identity, entries)| {
                    entries.into_iter().filter_map(move |entry| {
                        Some((
                            identity.clone(),
                            entry.git_commit_sha?.to_ascii_lowercase(),
                            entry.install_path,
                        ))
                    })
                })
                .collect(),
        ))
    }

    /// The folder of a copy Claude installed of `revision`, from the tjentic marketplace, when
    /// one is still there. It names the copy, not what is in it now: comparing its files with
    /// the publisher's tree is TJ's own revisions' work.
    pub fn copy(&self, revision: &Revision) -> Option<&Path> {
        let identity = format!("{}@tjentic", revision.plugin());
        let commit = revision.pin().commit().as_str().to_ascii_lowercase();
        self.0
            .iter()
            .find(|(each, at, path)| *each == identity && *at == commit && path.is_dir())
            .map(|(_, _, path)| path.as_path())
    }
}

/// The marketplace manifest, relative to its copy.
const MANIFEST: &str = ".claude-plugin/marketplace.json";

/// The repository the tjentic marketplace may be registered from, as GitHub names it.
const REPOSITORY: &str = "tjentic/marketplace";

/// Where Claude's record says a marketplace comes from, in the forms TJ reads.
#[derive(Debug, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
enum Source {
    /// A git repository by its address.
    Git {
        /// The address.
        url: String,
    },
    /// A repository by its address.
    Url {
        /// The address.
        url: String,
    },
    /// A GitHub repository by its name.
    Github {
        /// `OWNER/NAME`.
        repo: String,
    },
    /// Any other kind of source, such as a local folder.
    #[serde(other)]
    Other,
}

impl Source {
    /// Whether this names [`REPOSITORY`] on GitHub, by any of the addresses git takes for it:
    /// HTTPS or SSH, with or without `.git`. GitHub's names ignore case.
    fn is_repository(&self) -> bool {
        let named = match self {
            Self::Git { url } | Self::Url { url } => [
                "https://github.com/",
                "git@github.com:",
                "ssh://git@github.com/",
            ]
            .iter()
            .find_map(|prefix| url.strip_prefix(prefix)),
            Self::Github { repo } => Some(repo.as_str()),
            Self::Other => None,
        };
        named.is_some_and(|name| {
            let name = name.trim_end_matches('/');
            name.strip_suffix(".git")
                .unwrap_or(name)
                .eq_ignore_ascii_case(REPOSITORY)
        })
    }

    /// How the source reads in a message.
    fn describe(&self) -> String {
        match self {
            Self::Git { url } | Self::Url { url } => url.clone(),
            Self::Github { repo } => format!("GitHub's {repo}"),
            Self::Other => "a kind of source TJ doesn't read".to_owned(),
        }
    }
}

/// Claude's copy of the tjentic marketplace could not be found or trusted.
#[derive(Debug, Error)]
pub enum MarketplaceError {
    /// Claude's record of its marketplaces could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The record.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The record isn't the one Claude writes.
    #[error("{} isn't Claude's record of its marketplaces", .path.display())]
    Shape {
        /// The record.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// Claude has no marketplace named tjentic.
    #[error("Claude has no tjentic marketplace in {}: add tjentic/marketplace to it", .profile.display())]
    Unregistered {
        /// The Claude profile.
        profile: PathBuf,
    },
    /// Claude's tjentic marketplace comes from another repository.
    #[error("Claude's tjentic marketplace comes from {source_text}, not tjentic/marketplace")]
    Source {
        /// Where it comes from, as Claude records it.
        source_text: String,
    },
    /// The copy's manifest isn't the one its commit holds.
    #[error("{} isn't as tjentic/marketplace committed it: update the marketplace in Claude", .path.display())]
    Modified {
        /// The manifest.
        path: PathBuf,
    },
    /// Git couldn't tell whether the manifest is as committed.
    #[error("git can't check {}: {reason}", .path.display())]
    Unchecked {
        /// The manifest.
        path: PathBuf,
        /// What git said.
        reason: String,
    },
    /// Git could not be run.
    #[error("cannot run git to check {}", .path.display())]
    Git {
        /// The manifest.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    source: Source,
    install_location: PathBuf,
}

/// The copy of the tjentic marketplace Claude registered in its `profile`, once its source is
/// tjentic/marketplace and its manifest is the one its checked-out commit holds, as Claude's
/// own update leaves it.
pub fn marketplace(profile: &Path) -> Result<PathBuf, MarketplaceError> {
    let path = profile.join("plugins").join("known_marketplaces.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(MarketplaceError::Unregistered {
                profile: profile.to_path_buf(),
            });
        }
        Err(source) => return Err(MarketplaceError::Read { path, source }),
    };
    let mut known: BTreeMap<String, Known> =
        serde_json::from_str(&text).map_err(|source| MarketplaceError::Shape { path, source })?;
    let found = known
        .remove("tjentic")
        .ok_or_else(|| MarketplaceError::Unregistered {
            profile: profile.to_path_buf(),
        })?;
    if !found.source.is_repository() {
        return Err(MarketplaceError::Source {
            source_text: found.source.describe(),
        });
    }
    // Shown with the platform's separators; git takes `MANIFEST` as it is.
    let manifest = found
        .install_location
        .join(MANIFEST.split('/').collect::<PathBuf>());
    // `ls-files` fails with 1 for an untracked manifest, and `diff --quiet` exits 1 for a
    // changed one; anything else is git's own failure, which it explains.
    for check in [
        &["ls-files", "--error-unmatch", "--", MANIFEST][..],
        &["diff", "--no-ext-diff", "--quiet", "HEAD", "--", MANIFEST][..],
    ] {
        let mut git = Command::new("git");
        for variable in REPOSITORY_VARIABLES {
            git.env_remove(variable);
        }
        let output = git
            .arg("-C")
            .arg(&found.install_location)
            .args(check)
            .output()
            .map_err(|source| MarketplaceError::Git {
                path: manifest.clone(),
                source,
            })?;
        match output.status.code() {
            Some(0) => {}
            Some(1) => return Err(MarketplaceError::Modified { path: manifest }),
            _ => {
                return Err(MarketplaceError::Unchecked {
                    path: manifest,
                    reason: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                });
            }
        }
    }
    Ok(found.install_location)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn source(record: serde_json::Value) -> Source {
        serde_json::from_value(record).unwrap()
    }

    #[test]
    fn the_marketplace_is_trusted_by_any_address_of_its_repository_and_no_other() {
        for url in [
            "https://github.com/tjentic/marketplace.git",
            "https://github.com/tjentic/marketplace",
            "https://github.com/TJentic/Marketplace/",
            "git@github.com:tjentic/marketplace.git",
            "ssh://git@github.com/tjentic/marketplace.git",
        ] {
            assert!(
                source(json!({"source": "git", "url": url})).is_repository(),
                "{url}"
            );
        }
        assert!(source(json!({"source": "github", "repo": "tjentic/marketplace"})).is_repository());
        for record in [
            json!({"source": "git", "url": "https://github.com/someone/marketplace.git"}),
            json!({"source": "git", "url": "https://example.com/tjentic/marketplace.git"}),
            json!({"source": "git", "url": "https://github.com/tjentic/marketplace-fork"}),
            json!({"source": "github", "repo": "tjentic/marketplace/extra"}),
            json!({"source": "directory", "path": "/tmp/marketplace"}),
        ] {
            assert!(!source(record.clone()).is_repository(), "{record}");
        }
    }
}
