//! A marketplace's manifest.
//!
//! TJ reads Claude Code's manifest. Only it records each plugin's dependencies, and TJ's pins hold
//! for both clients.

/// Marketplaces on GitHub, read at each launch.
pub mod remote;

use std::collections::BTreeSet;

use display_full_error::DisplayFullErrorExt as _;
use serde::{Deserialize, de::IgnoredAny};
use thiserror::Error;

use crate::domain::{
    forge::{Oid, Repository},
    plugin::{
        DuplicateError, Entry as Listed, FolderError, Marketplace, Name, Origin, Pin, PinError,
        Plugin, Source as Published, Unpinned,
    },
};

/// Why a manifest is not the declared marketplace's plugin list.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    /// The manifest gives another name than the settings declare the marketplace under.
    #[error("it is the marketplace {name:?}, and the settings declare it as {declared:?}")]
    Marketplace {
        /// The name the manifest gives.
        name: String,
        /// The name the settings give.
        declared: String,
    },
    /// Two entries have one name.
    #[error("a plugin is listed twice")]
    Duplicate(#[source] DuplicateError),
}

/// Why one plugin's entry is malformed.
#[derive(Debug, Error)]
enum EntryError {
    /// It hasn't an entry's shape.
    #[error("it isn't a plugin's entry")]
    Form(#[source] serde_json::Error),
    /// Its commit is not a full one.
    #[error("invalid pin")]
    Pin(#[source] PinError),
    /// Its folder is not one inside its repository.
    #[error("invalid folder")]
    Folder(#[source] FolderError),
}

/// The parts of the manifest read here.
#[derive(Deserialize)]
struct Manifest {
    name: String,
    #[serde(default)]
    metadata: Metadata,
    /// Each read on its own, so a malformed one stops only a project that selects it.
    plugins: Vec<serde_json::Value>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    /// The folder its plugins' relative paths start in.
    #[serde(default, rename = "pluginRoot")]
    root: String,
}

#[derive(Deserialize)]
struct Entry {
    source: Source,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    /// `false` when the entry, not the plugin's own manifest, defines the plugin.
    strict: Option<bool>,
    #[serde(flatten)]
    components: Components,
}

/// What an entry can define beside the plugin's own files.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Components {
    agents: Option<IgnoredAny>,
    channels: Option<IgnoredAny>,
    commands: Option<IgnoredAny>,
    /// Holds themes and monitors, which Claude also reads outside it.
    experimental: Option<IgnoredAny>,
    hooks: Option<IgnoredAny>,
    lsp_servers: Option<IgnoredAny>,
    mcp_servers: Option<IgnoredAny>,
    monitors: Option<IgnoredAny>,
    output_styles: Option<IgnoredAny>,
    settings: Option<IgnoredAny>,
    skills: Option<IgnoredAny>,
    themes: Option<IgnoredAny>,
    user_config: Option<IgnoredAny>,
    workflows: Option<IgnoredAny>,
}

impl Components {
    fn any(&self) -> bool {
        [
            &self.agents,
            &self.channels,
            &self.commands,
            &self.experimental,
            &self.hooks,
            &self.lsp_servers,
            &self.mcp_servers,
            &self.monitors,
            &self.output_styles,
            &self.settings,
            &self.skills,
            &self.themes,
            &self.user_config,
            &self.workflows,
        ]
        .into_iter()
        .any(Option::is_some)
    }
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

/// A plugin another needs, of this marketplace unless it names one.
#[derive(Deserialize)]
#[serde(untagged)]
enum Dependency {
    /// `<plugin>` or `<plugin>@<marketplace>`, either with a version after `@^`, which says
    /// nothing here: the marketplace pins the one version there is.
    Name(String),
    Detailed {
        name: String,
        marketplace: Option<String>,
    },
}

impl Dependency {
    fn parts(&self) -> (&str, Option<&str>) {
        match self {
            Self::Name(text) => {
                let plugin = text.split_once("@^").map_or(&**text, |(plugin, _)| plugin);
                plugin
                    .split_once('@')
                    .map_or((plugin, None), |(name, marketplace)| {
                        (name, Some(marketplace))
                    })
            }
            Self::Detailed { name, marketplace } => (name, marketplace.as_deref()),
        }
    }
}

impl Entry {
    /// The plugin `name` as `origin`, read at `commit`, lists it. Relative paths start in the
    /// folder `root`.
    fn listed(
        self,
        name: &Name,
        origin: &Origin,
        commit: &Oid,
        root: &str,
    ) -> Result<Listed, EntryError> {
        let mut dependencies = BTreeSet::new();
        let mut lacking = None;
        for dependency in &self.dependencies {
            match dependency.parts() {
                (needed, Some(marketplace)) if marketplace != origin.name() => {
                    lacking = Some(Unpinned::Dependency(format!("{needed}@{marketplace}")));
                }
                (needed, _) => match Name::parse(needed) {
                    Ok(needed) => {
                        dependencies.insert(needed);
                    }
                    Err(_) => lacking = Some(Unpinned::Unnamed(needed.to_owned())),
                },
            }
        }
        let source = if self.strict == Some(false) || self.components.any() {
            Err(Unpinned::Inline)
        } else if let Some(reason) = lacking {
            Err(reason)
        } else {
            self.source.published(origin, commit, root)?
        };
        Ok(match source {
            Ok((pin, source)) => {
                Listed::Pinned(Plugin::new(name.clone(), pin, source, dependencies))
            }
            Err(reason) => Listed::Unpinned {
                reason,
                dependencies,
            },
        })
    }
}

impl Source {
    /// The commit and place it names, or why TJ can't hold a plugin there.
    fn published(
        self,
        origin: &Origin,
        commit: &Oid,
        root: &str,
    ) -> Result<Result<(Pin, Published), Unpinned>, EntryError> {
        let (repository, sha, folder) = match self {
            Self::Folder(path) => {
                // Such as `./plugins/example`, or `./` for the repository itself.
                let folder = [root, &path]
                    .into_iter()
                    .flat_map(|path| path.split('/'))
                    .filter(|part| !matches!(*part, "" | "."))
                    .collect::<Vec<_>>()
                    .join("/");
                (
                    Ok(origin.repository().clone()),
                    Some(commit.as_str().to_owned()),
                    (!folder.is_empty()).then_some(folder),
                )
            }
            Self::Published {
                kind,
                url,
                repo,
                path,
                sha,
            } => match kind.as_str() {
                "github" => (Repository::parse(&repo), sha, None),
                "url" => (Repository::parse_url(&url), sha, None),
                "git-subdir" => (Repository::parse_url(&url), sha, Some(path)),
                _ => return Ok(Err(Unpinned::Kind(kind))),
            },
        };
        let Ok(repository) = repository else {
            return Ok(Err(Unpinned::Host));
        };
        let Some(sha) = sha else {
            return Ok(Err(Unpinned::Commit));
        };
        let pin = Pin::parse(&sha).map_err(EntryError::Pin)?;
        let source = match folder {
            None => Published::root(repository),
            Some(folder) => Published::folder(repository, &folder).map_err(EntryError::Folder)?,
        };
        Ok(Ok((pin, source)))
    }
}

impl Manifest {
    /// The plugins it lists, when it is `origin`'s manifest, which its repository holds at
    /// `commit`.
    fn into_marketplace(self, origin: &Origin, commit: &Oid) -> Result<Marketplace, ManifestError> {
        if self.name != origin.name() {
            return Err(ManifestError::Marketplace {
                name: self.name,
                declared: origin.name().to_owned(),
            });
        }
        // An entry whose name TJ can't hold is left to the client, so it is passed over.
        let entries = self.plugins.into_iter().filter_map(|entry| {
            let name = Name::parse(entry.get("name")?.as_str()?).ok()?;
            let listed = serde_json::from_value::<Entry>(entry)
                .map_err(EntryError::Form)
                .and_then(|entry| entry.listed(&name, origin, commit, &self.metadata.root))
                .unwrap_or_else(|error| Listed::Refused(error.display_full().to_string()));
            Some((name, listed))
        });
        Marketplace::new(entries).map_err(ManifestError::Duplicate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "263f0415132214dea3b9444e835e6e10d102e045";
    /// The marketplace's own commit.
    const COMMIT: &str = "ffffffffffffffffffffffffffffffffffffffff";

    fn name(text: &str) -> Name {
        Name::parse(text).unwrap()
    }

    /// The marketplace `acme` whose manifest is `text`.
    fn manifest(text: &str) -> Result<Marketplace, ManifestError> {
        let origin = Origin::new(
            "acme".to_owned(),
            Repository::parse("acme/marketplace").unwrap(),
            None,
        );
        serde_json::from_str::<Manifest>(text)
            .unwrap()
            .into_marketplace(&origin, &Oid::parse(COMMIT).unwrap())
    }

    /// The marketplace that lists `plugins`.
    fn read(plugins: &str) -> Result<Marketplace, ManifestError> {
        manifest(&format!(r#"{{"name": "acme", "plugins": [{plugins}]}}"#))
    }

    /// What the marketplace says of `example`, whose entry holds `fields`.
    fn example(fields: &str) -> Listed {
        let marketplace = read(&format!(r#"{{"name": "example", {fields}}}"#)).unwrap();
        marketplace.entry(&name("example")).unwrap().clone()
    }

    #[test]
    fn an_entry_gives_its_pin_its_place_and_what_it_needs() {
        let standards = || Repository::parse("acme/standards").unwrap();
        let own = || Repository::parse("acme/marketplace").unwrap();
        let git = r#""url": "https://github.com/acme/standards.git", "sha": "263F0415132214DEA3B9444E835E6E10D102E045""#;
        for (fields, pin, source) in [
            (
                format!(r#""source": {{"source": "url", {git}}}, "category": "x""#),
                PIN,
                Published::root(standards()),
            ),
            (
                format!(
                    r#""source": {{"source": "github", "repo": "acme/standards", "sha": "{PIN}"}}"#
                ),
                PIN,
                Published::root(standards()),
            ),
            (
                format!(r#""source": {{"source": "git-subdir", "path": "plugins/x", {git}}}"#),
                PIN,
                Published::folder(standards(), "plugins/x").unwrap(),
            ),
            // The marketplace's own files are pinned by its own commit.
            (
                r#""source": "./plugins/x""#.to_owned(),
                COMMIT,
                Published::folder(own(), "plugins/x").unwrap(),
            ),
            (
                r#""source": "./""#.to_owned(),
                COMMIT,
                Published::root(own()),
            ),
        ] {
            let needs = r#""dependencies": ["alpha", "beta@acme@^1.2", {"name": "gamma"}]"#;
            assert_eq!(
                example(&format!("{fields}, {needs}")),
                Listed::Pinned(Plugin::new(
                    name("example"),
                    Pin::parse(pin).unwrap(),
                    source,
                    ["alpha", "beta", "gamma"].map(name).into(),
                )),
                "{fields}"
            );
        }
    }

    #[test]
    fn a_relative_path_starts_in_the_manifests_plugin_root() {
        let marketplace = manifest(
            r#"{"name": "acme", "metadata": {"pluginRoot": "./plugins"},
                "plugins": [{"name": "example", "source": "example"}]}"#,
        )
        .unwrap();

        assert_eq!(
            marketplace
                .plugin(&name("example"))
                .unwrap()
                .source()
                .subfolder(),
            Some("plugins/example")
        );
    }

    #[test]
    fn an_entry_that_gives_no_revision_tj_could_hold_is_left_to_the_client() {
        let pinned = format!(
            r#""source": {{"source": "github", "repo": "acme/standards", "sha": "{PIN}"}}"#
        );
        for (fields, reason) in [
            (
                r#""source": {"source": "github", "repo": "acme/standards"}"#.to_owned(),
                Unpinned::Commit,
            ),
            (
                format!(
                    r#""source": {{"source": "url", "url": "https://example.com/x.git", "sha": "{PIN}"}}"#
                ),
                Unpinned::Host,
            ),
            (
                r#""source": {"source": "npm", "package": "x"}"#.to_owned(),
                Unpinned::Kind("npm".to_owned()),
            ),
            (format!(r#"{pinned}, "strict": false"#), Unpinned::Inline),
            (
                format!(r#"{pinned}, "mcpServers": "./x.json""#),
                Unpinned::Inline,
            ),
            (
                format!(r#"{pinned}, "outputStyles": "./styles""#),
                Unpinned::Inline,
            ),
            (
                format!(r#"{pinned}, "settings": {{"agent": "x"}}"#),
                Unpinned::Inline,
            ),
            (
                format!(r#"{pinned}, "dependencies": ["notes@elsewhere"]"#),
                Unpinned::Dependency("notes@elsewhere".to_owned()),
            ),
            (
                format!(r#"{pinned}, "dependencies": ["my_tool"]"#),
                Unpinned::Unnamed("my_tool".to_owned()),
            ),
        ] {
            assert_eq!(
                example(&fields),
                Listed::Unpinned {
                    reason,
                    dependencies: BTreeSet::new()
                },
                "{fields}"
            );
        }
    }

    #[test]
    fn a_malformed_entry_is_refused_on_its_own_saying_why() {
        let subdir = |path: &str| {
            format!(
                r#""source": {{"source": "git-subdir", "url": "https://github.com/acme/r", "path": "{path}", "sha": "{PIN}"}}"#
            )
        };
        for (fields, reason) in [
            (
                r#""source": {"source": "github", "repo": "acme/r", "sha": "263f041"}"#.to_owned(),
                "\"263f041\" is not a pin",
            ),
            (r#""source": 7"#.to_owned(), "it isn't a plugin's entry"),
            (r#""source": "../up""#.to_owned(), "invalid folder"),
            (subdir("../up"), "invalid folder"),
            (subdir("/root"), "invalid folder"),
            (subdir("a/../b"), "invalid folder"),
            (subdir(""), "invalid folder"),
            (subdir(r"a\\b"), "invalid folder"),
        ] {
            let listed = example(&fields);

            assert!(
                matches!(&listed, Listed::Refused(why) if why.contains(reason)),
                "{fields}: {listed:?}"
            );
        }
    }

    #[test]
    fn a_manifest_of_another_name_or_with_a_plugin_twice_is_refused() {
        assert_eq!(
            manifest(r#"{"name": "other", "plugins": []}"#),
            Err(ManifestError::Marketplace {
                name: "other".to_owned(),
                declared: "acme".to_owned()
            })
        );
        let entry = r#"{"name": "example", "source": "./x"}"#;
        assert!(matches!(
            read(&format!("{entry}, {entry}")),
            Err(ManifestError::Duplicate(_))
        ));
    }
}
