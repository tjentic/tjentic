//! The `tjentic` marketplace's manifest, read from a copy of its repository.
//!
//! TJ reads Claude Code's manifest. Only it records each plugin's dependencies, and the
//! marketplace's own checks hold both clients' manifests to the same pins.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    config::StrExt,
    domain::plugin::{DuplicateError, Marketplace, Name, NameError, Pin, PinError, Plugin},
};

/// A folder holding a copy of the marketplace repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folder(PathBuf);

/// Why a folder gives no marketplace.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The manifest cannot be read.
    #[error("cannot read the marketplace manifest {}", .path.display())]
    Read {
        /// The manifest.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The manifest is not JSON in the expected shape.
    #[error("cannot parse the marketplace manifest {}", .path.display())]
    Parse {
        /// The manifest.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// The manifest lists something TJ refuses.
    #[error("invalid marketplace manifest {}", .path.display())]
    Manifest {
        /// The manifest.
        path: PathBuf,
        /// What it lists, and why it is refused.
        #[source]
        source: ManifestError,
    },
}

/// Why a manifest is not the marketplace's plugin list.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest is another marketplace's.
    #[error("it is the marketplace {name:?}, not tjentic")]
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
    /// Absent reads as empty, which is refused as a pin.
    #[serde(default)]
    sha: String,
}

impl TryFrom<Entry> for Plugin {
    type Error = EntryError;

    fn try_from(entry: Entry) -> Result<Self, EntryError> {
        let name = Name::parse(&entry.name).map_err(EntryError::Name)?;
        // The two kinds a Git commit pins: a repository, or one of its folders.
        if !matches!(entry.source.kind.as_str(), "url" | "git-subdir") {
            return Err(EntryError::Source {
                plugin: name,
                kind: entry.source.kind,
            });
        }
        let pin = match Pin::parse(&entry.source.sha) {
            Ok(pin) => pin,
            Err(source) => {
                return Err(EntryError::Pin {
                    plugin: name,
                    source,
                });
            }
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
        Ok(Plugin::new(name, pin, dependencies))
    }
}

impl TryFrom<Manifest> for Marketplace {
    type Error = ManifestError;

    fn try_from(manifest: Manifest) -> Result<Self, ManifestError> {
        if manifest.name != Marketplace::NAME {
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

impl Folder {
    /// The copy of the marketplace repository in `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_path_buf())
    }

    /// The marketplace's plugin list, from this copy's manifest.
    pub fn read(&self) -> Result<Marketplace, ReadError> {
        let path = self.0.join(".claude-plugin").join("marketplace.json");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(ReadError::Read { path, source }),
        };
        let manifest: Manifest = match serde_json::from_str(text.without_byte_order_mark()) {
            Ok(manifest) => manifest,
            Err(source) => return Err(ReadError::Parse { path, source }),
        };
        Marketplace::try_from(manifest).map_err(|source| ReadError::Manifest { path, source })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const PIN: &str = "263f0415132214dea3b9444e835e6e10d102e045";

    /// The marketplace a manifest listing `plugins` gives.
    fn read(plugins: &str) -> Result<Marketplace, ManifestError> {
        let text = format!(r#"{{"name": "tjentic", "plugins": [{plugins}]}}"#);
        Marketplace::try_from(serde_json::from_str::<Manifest>(&text).unwrap())
    }

    fn entry(name: &str, kind: &str, sha: &str) -> String {
        format!(
            r#"{{"name": "{name}", "source": {{"source": "{kind}", "url": "https://example/{name}.git", "sha": "{sha}"}}}}"#
        )
    }

    fn name(text: &str) -> Name {
        Name::parse(text).unwrap()
    }

    #[test]
    fn a_manifest_gives_each_plugins_pin_and_dependencies() {
        let marketplace = read(
            r#"
            {"name": "rust", "source": {"source": "url", "url": "u",
             "sha": "263f0415132214dea3b9444e835e6e10d102e045"}, "category": "Productivity"},
            {"name": "diesel", "source": {"source": "git-subdir", "url": "u", "path": "plugins/diesel",
             "sha": "263F0415132214DEA3B9444E835E6E10D102E045"}, "dependencies": ["rust"]}
            "#,
        )
        .unwrap();

        let expected = Marketplace::new([
            Plugin::new(name("rust"), Pin::parse(PIN).unwrap(), BTreeSet::new()),
            Plugin::new(
                name("diesel"),
                Pin::parse(PIN).unwrap(),
                BTreeSet::from([name("rust")]),
            ),
        ])
        .unwrap();
        assert_eq!(marketplace, expected);
    }

    #[test]
    fn a_short_or_missing_pin_is_refused() {
        for (plugin, text) in [
            (entry("rust", "url", "263f041"), "263f041"),
            (
                r#"{"name": "rust", "source": {"source": "url", "url": "u"}}"#.to_owned(),
                "",
            ),
        ] {
            let error = read(&plugin).unwrap_err();

            assert_eq!(
                error,
                ManifestError::Entry(EntryError::Pin {
                    plugin: name("rust"),
                    source: Pin::parse(text).unwrap_err()
                })
            );
        }
    }

    #[test]
    fn an_unknown_source_kind_is_refused_by_name() {
        for kind in ["github", "npm"] {
            let error = read(&entry("rust", kind, PIN)).unwrap_err();

            assert_eq!(
                error,
                ManifestError::Entry(EntryError::Source {
                    plugin: name("rust"),
                    kind: kind.to_owned()
                })
            );
        }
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
        let rust = entry("rust", "url", PIN);

        assert_eq!(
            read(&entry("Rust", "url", PIN)),
            Err(ManifestError::Entry(EntryError::Name(
                Name::parse("Rust").unwrap_err()
            )))
        );
        assert_eq!(
            read(&rust.replace(
                r#""name": "rust","#,
                r#""name": "rust", "dependencies": ["dev@other"],"#
            )),
            Err(ManifestError::Entry(EntryError::Dependency {
                plugin: name("rust"),
                source: Name::parse("dev@other").unwrap_err()
            }))
        );
        assert!(matches!(
            read(&format!("{rust}, {rust}")),
            Err(ManifestError::Duplicate(_))
        ));
    }
}
