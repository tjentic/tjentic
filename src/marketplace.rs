//! The manifest of the marketplace TJ pins.
//!
//! TJ reads Claude Code's manifest. Only it records each plugin's dependencies, and the
//! marketplace's own checks hold both clients' manifests to the same pins.

/// The marketplace on GitHub, read at each launch.
pub mod remote;

use serde::Deserialize;
use thiserror::Error;

use crate::domain::{
    forge::{Oid, Repository},
    plugin::{
        DuplicateError, FolderError, Marketplace, Name, NameError, Origin, Pin, PinError, Plugin,
        Source as Published, Unpinned,
    },
};

/// Why a manifest is not the marketplace's plugin list.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest is another marketplace's than the repository's settings declare.
    #[error("it is the marketplace {name:?}, not {expected:?}, which the settings declare")]
    Marketplace {
        /// The name the manifest gives.
        name: String,
        /// The name the settings declare.
        expected: String,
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
    #[serde(default)]
    metadata: Metadata,
    plugins: Vec<Entry>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    /// The folder of the marketplace's repository that its plugins' relative paths start in.
    #[serde(default, rename = "pluginRoot")]
    root: String,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    source: Source,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    /// `false` when the entry, not the plugin's own manifest, defines the plugin.
    strict: Option<bool>,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

/// Where a plugin's files are.
#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    /// A folder of the marketplace's own repository.
    Folder(String),
    Published {
        #[serde(rename = "source")]
        kind: String,
        /// Absent reads as empty, which is no GitHub repository.
        #[serde(default)]
        url: String,
        /// `owner/name`, in a `github` source.
        #[serde(default)]
        repo: String,
        /// The plugin's folder in a `git-subdir` source.
        #[serde(default)]
        path: String,
        sha: Option<String>,
    },
}

/// A plugin another needs: one of this marketplace, unless it names another.
#[derive(Deserialize)]
#[serde(untagged)]
enum Dependency {
    Name(String),
    Detailed {
        name: String,
        marketplace: Option<String>,
    },
}

/// The components an entry can define beside the plugin's own files, where a copy of those files
/// lacks them.
const COMPONENTS: [&str; 6] = [
    "agents",
    "commands",
    "hooks",
    "lspServers",
    "mcpServers",
    "skills",
];

impl Entry {
    /// The plugin, as `origin`, read at `commit`, lists it: at its pin, or why it has none.
    /// Relative paths start in the folder `root`. What gives a commit but names no revision TJ
    /// could hold is refused.
    fn listed(
        self,
        origin: &Origin,
        commit: &Oid,
        root: &str,
    ) -> Result<Result<Plugin, (Name, Unpinned)>, EntryError> {
        let name = Name::parse(&self.name).map_err(EntryError::Name)?;
        let inline = if self.strict == Some(false) {
            Some("components")
        } else {
            COMPONENTS
                .into_iter()
                .find(|&component| self.rest.contains_key(component))
        };
        if let Some(inline) = inline {
            return Ok(Err((name, Unpinned::Inline(inline.to_owned()))));
        }
        let mut dependencies = Vec::new();
        for dependency in self.dependencies {
            let (needed, elsewhere) = match dependency {
                Dependency::Name(text) => match text.split_once('@') {
                    Some((needed, marketplace)) => {
                        (needed.to_owned(), Some(marketplace.to_owned()))
                    }
                    None => (text, None),
                },
                Dependency::Detailed { name, marketplace } => (name, marketplace),
            };
            if let Some(elsewhere) = elsewhere.filter(|elsewhere| elsewhere != origin.name()) {
                let needed = format!("{needed}@{elsewhere}");
                return Ok(Err((name, Unpinned::Dependency(needed))));
            }
            match Name::parse(&needed) {
                Ok(needed) => dependencies.push(needed),
                Err(source) => {
                    return Err(EntryError::Dependency {
                        plugin: name,
                        source,
                    });
                }
            }
        }
        let (published, sha, folder) = match self.source {
            Source::Folder(path) => {
                let folder: Vec<&str> = root
                    .split('/')
                    .chain(path.split('/'))
                    .filter(|part| !matches!(*part, "" | "."))
                    .collect();
                (
                    Ok(origin.repository().clone()),
                    Some(commit.as_str().to_owned()),
                    Some(folder.join("/")).filter(|folder| !folder.is_empty()),
                )
            }
            Source::Published {
                kind,
                url,
                repo,
                path,
                sha,
            } => match kind.as_str() {
                "github" => (Repository::parse(&repo).map_err(|_| repo), sha, None),
                "url" => (Repository::parse_url(&url).map_err(|_| url), sha, None),
                "git-subdir" => (
                    Repository::parse_url(&url).map_err(|_| url),
                    sha,
                    Some(path),
                ),
                _ => return Ok(Err((name, Unpinned::Kind(kind)))),
            },
        };
        let repository = match published {
            Ok(repository) => repository,
            Err(address) => return Ok(Err((name, Unpinned::Host(address)))),
        };
        let Some(sha) = sha else {
            return Ok(Err((name, Unpinned::Commit)));
        };
        let pin = match Pin::parse(&sha) {
            Ok(pin) => pin,
            Err(source) => {
                return Err(EntryError::Pin {
                    plugin: name,
                    source,
                });
            }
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
        Ok(Ok(Plugin::new(
            name,
            pin,
            source,
            dependencies.into_iter().collect(),
        )))
    }
}

impl Manifest {
    /// The plugins it lists, when it is `origin`'s manifest, which its repository holds at
    /// `commit`.
    fn into_marketplace(self, origin: &Origin, commit: &Oid) -> Result<Marketplace, ManifestError> {
        if self.name != origin.name() {
            return Err(ManifestError::Marketplace {
                name: self.name,
                expected: origin.name().to_owned(),
            });
        }
        let plugins = self
            .plugins
            .into_iter()
            .map(|entry| entry.listed(origin, commit, &self.metadata.root))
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
    /// The marketplace's own commit the manifest is read at.
    const COMMIT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// The marketplace a manifest listing `plugins` gives.
    fn read(plugins: &str) -> Result<Marketplace, ManifestError> {
        let text = format!(r#"{{"name": "acme", "plugins": [{plugins}]}}"#);
        serde_json::from_str::<Manifest>(&text)
            .unwrap()
            .into_marketplace(&origin(), &Oid::parse(COMMIT).unwrap())
    }

    /// Why the one plugin a manifest lists, `example`, has no pin.
    fn unpinned(entry: &str) -> Unpinned {
        let marketplace = read(entry).unwrap();
        let expected = |reason| Marketplace::new([Err((name("example"), reason))]).unwrap();
        [
            Unpinned::Commit,
            Unpinned::Kind("npm".to_owned()),
            Unpinned::Host("https://example/acme/example.git".to_owned()),
            Unpinned::Inline("components".to_owned()),
            Unpinned::Inline("hooks".to_owned()),
            Unpinned::Dependency("alpha@other".to_owned()),
        ]
        .into_iter()
        .find(|reason| marketplace == expected(reason.clone()))
        .unwrap_or_else(|| panic!("{marketplace:?}"))
    }

    fn origin() -> Origin {
        Origin::new(
            "acme".to_owned(),
            Repository::parse("acme/marketplace").unwrap(),
        )
    }

    fn entry(name: &str, kind: &str, sha: &str) -> String {
        format!(
            r#"{{"name": "{name}", "source": {{"source": "{kind}", "url": "https://github.com/acme/{name}.git", "sha": "{sha}"}}}}"#
        )
    }

    fn name(text: &str) -> Name {
        Name::parse(text).unwrap()
    }

    #[test]
    fn a_manifest_gives_each_plugins_pin_and_dependencies() {
        let marketplace = read(
            r#"
            {"name": "example", "source": {"source": "url", "url": "https://github.com/acme/example-standards.git",
             "sha": "263f0415132214dea3b9444e835e6e10d102e045"}, "category": "Productivity"},
            {"name": "beta", "source": {"source": "git-subdir", "url": "https://github.com/acme/example-standards", "path": "plugins/beta",
             "sha": "263F0415132214DEA3B9444E835E6E10D102E045"}, "dependencies": ["example"]}
            "#,
        )
        .unwrap();

        let repository = Repository::parse("acme/example-standards").unwrap();
        let expected = Marketplace::new([
            Ok(Plugin::new(
                name("example"),
                Pin::parse(PIN).unwrap(),
                Published::root(repository.clone()),
                BTreeSet::new(),
            )),
            Ok(Plugin::new(
                name("beta"),
                Pin::parse(PIN).unwrap(),
                Published::folder(repository, "plugins/beta").unwrap(),
                BTreeSet::from([name("example")]),
            )),
        ])
        .unwrap();
        assert_eq!(marketplace, expected);
    }

    #[test]
    fn a_plugin_in_the_marketplaces_own_repository_is_pinned_to_the_commit_read() {
        let repository = Repository::parse("acme/marketplace").unwrap();
        for (root, path, source) in [
            (
                "",
                "./plugins/example",
                Published::folder(repository.clone(), "plugins/example").unwrap(),
            ),
            (
                "./plugins",
                "example",
                Published::folder(repository.clone(), "plugins/example").unwrap(),
            ),
            ("", "./", Published::root(repository.clone())),
        ] {
            let text = format!(
                r#"{{"name": "acme", "metadata": {{"pluginRoot": "{root}"}}, "plugins": [{{"name": "example", "source": "{path}"}}]}}"#
            );

            let marketplace = serde_json::from_str::<Manifest>(&text)
                .unwrap()
                .into_marketplace(&origin(), &Oid::parse(COMMIT).unwrap())
                .unwrap();

            let plugin = marketplace.plugin(&name("example")).unwrap();
            assert_eq!(plugin.pin(), &Pin::parse(COMMIT).unwrap(), "{path}");
            assert_eq!(plugin.source(), &source, "{path}");
        }
    }

    #[test]
    fn a_github_source_with_a_commit_is_pinned() {
        let marketplace = read(&format!(
            r#"{{"name": "Example_1", "source": {{"source": "github", "repo": "acme/example", "sha": "{PIN}"}}}}"#
        ))
        .unwrap();

        let plugin = marketplace.plugin(&name("Example_1")).unwrap();
        assert_eq!(
            plugin.source(),
            &Published::root(Repository::parse("acme/example").unwrap())
        );
    }

    #[test]
    fn a_plugin_tj_cannot_pin_is_listed_with_why() {
        let example = entry("example", "url", PIN);
        let with = |field: &str| {
            example.replace(
                r#""name": "example","#,
                &format!(r#""name": "example", {field},"#),
            )
        };
        for (entry, reason) in [
            (
                r#"{"name": "example", "source": {"source": "github", "repo": "acme/example"}}"#
                    .to_owned(),
                Unpinned::Commit,
            ),
            (
                r#"{"name": "example", "source": {"source": "npm", "package": "example"}}"#
                    .to_owned(),
                Unpinned::Kind("npm".to_owned()),
            ),
            (
                example.replace("https://github.com/", "https://example/"),
                Unpinned::Host("https://example/acme/example.git".to_owned()),
            ),
            (
                with(r#""strict": false"#),
                Unpinned::Inline("components".to_owned()),
            ),
            (with(r#""hooks": {}"#), Unpinned::Inline("hooks".to_owned())),
            (
                with(r#""dependencies": ["alpha@other"]"#),
                Unpinned::Dependency("alpha@other".to_owned()),
            ),
            (
                with(r#""dependencies": [{"name": "alpha", "marketplace": "other"}]"#),
                Unpinned::Dependency("alpha@other".to_owned()),
            ),
        ] {
            assert_eq!(unpinned(&entry), reason, "{entry}");
        }
    }

    #[test]
    fn a_folder_outside_its_repository_is_refused() {
        for path in ["../up", "/root", "", "a/../b", r"a\\b"] {
            let outside = format!(
                r#"{{"name": "example", "source": {{"source": "git-subdir", "url": "https://github.com/acme/r", "path": "{path}", "sha": "{PIN}"}}}}"#
            );
            assert!(
                matches!(
                    read(&outside),
                    Err(ManifestError::Entry(EntryError::Folder { .. }))
                ),
                "{path}"
            );
        }
        assert!(matches!(
            read(r#"{"name": "example", "source": "../up"}"#),
            Err(ManifestError::Entry(EntryError::Folder { .. }))
        ));
    }

    #[test]
    fn a_pin_that_is_no_full_commit_is_refused() {
        assert_eq!(
            read(&entry("example", "url", "263f041")).unwrap_err(),
            ManifestError::Entry(EntryError::Pin {
                plugin: name("example"),
                source: Pin::parse("263f041").unwrap_err()
            })
        );
    }

    #[test]
    fn another_marketplaces_manifest_is_refused() {
        let manifest = serde_json::from_str::<Manifest>(r#"{"name": "other", "plugins": []}"#);

        let error = manifest
            .unwrap()
            .into_marketplace(&origin(), &Oid::parse(COMMIT).unwrap())
            .unwrap_err();

        assert_eq!(
            error,
            ManifestError::Marketplace {
                name: "other".to_owned(),
                expected: "acme".to_owned()
            }
        );
    }

    #[test]
    fn a_bad_name_dependency_or_duplicate_is_refused() {
        let example = entry("example", "url", PIN);

        assert_eq!(
            read(&entry("a b", "url", PIN)),
            Err(ManifestError::Entry(EntryError::Name(
                Name::parse("a b").unwrap_err()
            )))
        );
        assert_eq!(
            read(&example.replace(
                r#""name": "example","#,
                r#""name": "example", "dependencies": ["a b"],"#
            )),
            Err(ManifestError::Entry(EntryError::Dependency {
                plugin: name("example"),
                source: Name::parse("a b").unwrap_err()
            }))
        );
        assert!(matches!(
            read(&format!("{example}, {example}")),
            Err(ManifestError::Duplicate(_))
        ));
    }
}
