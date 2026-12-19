//! The `tommystandards` marketplace's manifest.
//!
//! TJ reads Claude Code's manifest. Only it records each plugin's dependencies, and the
//! marketplace's own checks hold both clients' manifests to the same pins.

/// The marketplace on GitHub, read at each launch.
pub mod remote;

use serde::Deserialize;
use thiserror::Error;

use crate::domain::{
    forge::Repository,
    plugin::{
        DuplicateError, FolderError, Marketplace, Name, NameError, Pin, PinError, Plugin,
        Source as Published,
    },
};

/// Why a manifest is not the marketplace's plugin list.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest is another marketplace's.
    #[error("it is the marketplace {name:?}, not tommystandards")]
    Marketplace {
        /// The name the manifest gives.
        name: String,
    },
    /// One of its plugins is refused.
    #[error("invalid plugin entry")]
    Entry(#[source] EntryError),
    /// Two entries have one name.
    #[error("a plugin is listed twice")]
    Duplicate(#[source] DuplicateError),
}

/// Why one plugin's entry is refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EntryError {
    /// The entry's name is not a plugin name.
    #[error("invalid plugin name")]
    Name(#[source] NameError),
    /// The entry's commit is not a full one.
    #[error("invalid pin for {plugin}")]
    Pin {
        /// The entry.
        plugin: Name,
        /// Why.
        #[source]
        source: PinError,
    },
    /// The plugin is published in a way TJ does not know how to fetch.
    #[error("{plugin} has the source kind {kind:?}, which TJ does not know")]
    Source {
        /// The entry.
        plugin: Name,
        /// The kind it names.
        kind: String,
    },
    /// The source is not a repository on GitHub, where TJ downloads revisions from.
    #[error("{plugin} is published at {url:?}, which isn't a GitHub repository")]
    Repository {
        /// The entry.
        plugin: Name,
        /// The address it gives.
        url: String,
    },
    /// The source's folder is not one inside its repository.
    #[error("invalid folder for {plugin}")]
    Folder {
        /// The entry.
        plugin: Name,
        /// Why.
        #[source]
        source: FolderError,
    },
    /// A dependency is not a plugin name.
    #[error("invalid dependency of {plugin}")]
    Dependency {
        /// The entry.
        plugin: Name,
        /// Why.
        #[source]
        source: NameError,
    },
}

/// The parts of the manifest read here.
#[derive(Deserialize)]
struct Manifest {
    name: String,
    plugins: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    source: Source,
    #[serde(default)]
    dependencies: Vec<String>,
}

#[derive(Deserialize)]
struct Source {
    #[serde(rename = "source")]
    kind: String,
    /// Absent reads as empty, which is refused as a GitHub repository.
    #[serde(default)]
    url: String,
    /// The plugin's folder in a `git-subdir` source.
    path: Option<String>,
    /// Absent reads as empty, which is refused as a pin.
    #[serde(default)]
    sha: String,
}

impl TryFrom<Entry> for Plugin {
    type Error = EntryError;

    fn try_from(entry: Entry) -> Result<Self, EntryError> {
        let name = Name::parse(&entry.name).map_err(EntryError::Name)?;
        // The two kinds a Git commit pins: a repository, or one of its folders.
        let folder = match entry.source.kind.as_str() {
            "url" => None,
            "git-subdir" => Some(entry.source.path.unwrap_or_default()),
            _ => {
                return Err(EntryError::Source {
                    plugin: name,
                    kind: entry.source.kind,
                });
            }
        };
        let pin = match Pin::parse(&entry.source.sha) {
            Ok(pin) => pin,
            Err(source) => {
                return Err(EntryError::Pin {
                    plugin: name,
                    source,
                });
            }
        };
        let Ok(repository) = Repository::parse_url(&entry.source.url) else {
            return Err(EntryError::Repository {
                plugin: name,
                url: entry.source.url,
            });
        };
        let source = match folder {
            None => Published::root(repository),
            Some(folder) => match Published::folder(repository, &folder) {
                Ok(source) => source,
                Err(source) => {
                    return Err(EntryError::Folder {
                        plugin: name,
                        source,
                    });
                }
            },
        };
        let dependencies = match entry
            .dependencies
            .iter()
            .map(|dependency| Name::parse(dependency))
            .collect()
        {
            Ok(dependencies) => dependencies,
            Err(source) => {
                return Err(EntryError::Dependency {
                    plugin: name,
                    source,
                });
            }
        };
        Ok(Plugin::new(name, pin, source, dependencies))
    }
}

impl TryFrom<Manifest> for Marketplace {
    type Error = ManifestError;

    fn try_from(manifest: Manifest) -> Result<Self, ManifestError> {
        if ![Marketplace::NAME, Marketplace::FORMER_NAME].contains(&manifest.name.as_str()) {
            return Err(ManifestError::Marketplace {
                name: manifest.name,
            });
        }
        let plugins = manifest
            .plugins
            .into_iter()
            .map(Plugin::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(ManifestError::Entry)?;
        Marketplace::new(plugins).map_err(ManifestError::Duplicate)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const PIN: &str = "263f0415132214dea3b9444e835e6e10d102e045";

    /// The marketplace a manifest listing `plugins` gives.
    fn read(plugins: &str) -> Result<Marketplace, ManifestError> {
        let text = format!(r#"{{"name": "tommystandards", "plugins": [{plugins}]}}"#);
        Marketplace::try_from(serde_json::from_str::<Manifest>(&text).unwrap())
    }

    fn entry(name: &str, kind: &str, sha: &str) -> String {
        format!(
            r#"{{"name": "{name}", "source": {{"source": "{kind}", "url": "https://github.com/tjentic/{name}.git", "sha": "{sha}"}}}}"#
        )
    }

    fn name(text: &str) -> Name {
        Name::parse(text).unwrap()
    }

    #[test]
    fn a_manifest_gives_each_plugins_pin_and_dependencies() {
        let marketplace = read(
            r#"
            {"name": "example", "source": {"source": "url", "url": "https://github.com/tjentic/example-standards.git",
             "sha": "263f0415132214dea3b9444e835e6e10d102e045"}, "category": "Productivity"},
            {"name": "beta", "source": {"source": "git-subdir", "url": "https://github.com/tjentic/example-standards", "path": "plugins/beta",
             "sha": "263F0415132214DEA3B9444E835E6E10D102E045"}, "dependencies": ["example"]}
            "#,
        )
        .unwrap();

        let repository = Repository::parse("tjentic/example-standards").unwrap();
        let expected = Marketplace::new([
            Plugin::new(
                name("example"),
                Pin::parse(PIN).unwrap(),
                Published::root(repository.clone()),
                BTreeSet::new(),
            ),
            Plugin::new(
                name("beta"),
                Pin::parse(PIN).unwrap(),
                Published::folder(repository, "plugins/beta").unwrap(),
                BTreeSet::from([name("example")]),
            ),
        ])
        .unwrap();
        assert_eq!(marketplace, expected);
    }

    #[test]
    fn a_source_outside_github_or_its_repository_is_refused() {
        let elsewhere =
            entry("example", "url", PIN).replace("https://github.com/", "https://example/");
        assert_eq!(
            read(&elsewhere),
            Err(ManifestError::Entry(EntryError::Repository {
                plugin: name("example"),
                url: "https://example/tjentic/example.git".to_owned()
            }))
        );
        for path in ["../up", "/root", "", "a/../b", r"a\\b"] {
            let outside = format!(
                r#"{{"name": "example", "source": {{"source": "git-subdir", "url": "https://github.com/tjentic/r", "path": "{path}", "sha": "{PIN}"}}}}"#
            );
            assert!(
                matches!(
                    read(&outside),
                    Err(ManifestError::Entry(EntryError::Folder { .. }))
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn a_short_or_missing_pin_is_refused() {
        for (plugin, text) in [
            (entry("example", "url", "263f041"), "263f041"),
            (
                r#"{"name": "example", "source": {"source": "url", "url": "u"}}"#.to_owned(),
                "",
            ),
        ] {
            let error = read(&plugin).unwrap_err();

            assert_eq!(
                error,
                ManifestError::Entry(EntryError::Pin {
                    plugin: name("example"),
                    source: Pin::parse(text).unwrap_err()
                })
            );
        }
    }

    #[test]
    fn an_unknown_source_kind_is_refused_by_name() {
        for kind in ["github", "npm"] {
            let error = read(&entry("example", kind, PIN)).unwrap_err();

            assert_eq!(
                error,
                ManifestError::Entry(EntryError::Source {
                    plugin: name("example"),
                    kind: kind.to_owned()
                })
            );
        }
    }

    #[test]
    fn a_manifest_under_the_marketplaces_former_name_is_read() {
        let manifest = serde_json::from_str::<Manifest>(r#"{"name": "tjentic", "plugins": []}"#);

        assert!(Marketplace::try_from(manifest.unwrap()).is_ok());
    }

    #[test]
    fn another_marketplaces_manifest_is_refused() {
        let manifest = serde_json::from_str::<Manifest>(r#"{"name": "other", "plugins": []}"#);

        let error = Marketplace::try_from(manifest.unwrap()).unwrap_err();

        assert_eq!(
            error,
            ManifestError::Marketplace {
                name: "other".to_owned()
            }
        );
    }

    #[test]
    fn a_bad_name_dependency_or_duplicate_is_refused() {
        let example = entry("example", "url", PIN);

        assert_eq!(
            read(&entry("Rust", "url", PIN)),
            Err(ManifestError::Entry(EntryError::Name(
                Name::parse("Rust").unwrap_err()
            )))
        );
        assert_eq!(
            read(&example.replace(
                r#""name": "example","#,
                r#""name": "example", "dependencies": ["alpha@other"],"#
            )),
            Err(ManifestError::Entry(EntryError::Dependency {
                plugin: name("example"),
                source: Name::parse("alpha@other").unwrap_err()
            }))
        );
        assert!(matches!(
            read(&format!("{example}, {example}")),
            Err(ManifestError::Duplicate(_))
        ));
    }
}
