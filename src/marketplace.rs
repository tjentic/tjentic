//! The manifest of the marketplace TJ pins.
//!
//! TJ reads Claude Code's manifest only, and its pins hold for both clients: Codex's manifest
//! records no plugin's dependencies, and a second list of pins could disagree with the first.

/// The marketplace on GitHub, read at each launch.
pub mod remote;

use std::{collections::BTreeSet, fs, io, path::Path};

use display_full_error::DisplayFullErrorExt as _;
use easy_ext::ext;
use serde::Deserialize;
use thiserror::Error;

use crate::{
    domain::{
        forge::{Oid, Repository},
        plugin::{
            Declared, Dependency as Needed, Entry as Listed, FolderError, Marketplace, Name,
            NameError, Origin, Pin, PinError, Plugin, Source as Published, Unpinned,
        },
    },
    excerpt::StrExt as _,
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
}

/// Why one plugin's entry is refused, where a project selects it.
#[derive(Debug, Error)]
enum EntryError {
    /// The entry isn't one, such as a source with no kind.
    #[error("not a plugin's entry")]
    Form(#[source] serde_json::Error),
    /// The entry's commit is not a full one.
    #[error("invalid pin")]
    Pin(#[source] PinError),
    /// The source's folder is not one inside its repository.
    #[error("invalid folder")]
    Folder(#[source] FolderError),
    /// A dependency is not a plugin name.
    #[error("invalid dependency")]
    Dependency(#[source] NameError),
}

/// The parts of the manifest read here.
#[derive(Deserialize)]
struct Manifest {
    name: String,
    #[serde(default)]
    metadata: Metadata,
    /// Each read on its own, so one malformed entry leaves the others usable.
    plugins: Vec<serde_json::Value>,
}

#[derive(Default, Deserialize)]
struct Metadata {
    /// The folder of the marketplace's repository that its plugins' relative paths start in.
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

/// A plugin another needs: one of this marketplace, unless it names another. A name may end in a
/// version, as in `shared@^1.2` or `shared@acme@^1.2`, which Claude reads only after `@^`. TJ
/// drops it, since the marketplace pins the one version there is.
#[derive(Deserialize)]
#[serde(untagged)]
enum Dependency {
    Name(String),
    Detailed {
        name: String,
        marketplace: Option<String>,
    },
}

impl From<Dependency> for Needed {
    fn from(dependency: Dependency) -> Self {
        match dependency {
            Dependency::Name(text) => {
                let plugin = text.split_once("@^").map_or(&*text, |(plugin, _)| plugin);
                let (name, marketplace) = match plugin.split_once('@') {
                    Some((name, marketplace)) => (name, Some(marketplace.to_owned())),
                    None => (plugin, None),
                };
                Self {
                    name: name.to_owned(),
                    marketplace,
                }
            }
            Dependency::Detailed { name, marketplace } => Self { name, marketplace },
        }
    }
}

/// The parts of a plugin's own manifest read here.
#[derive(Default, Deserialize)]
struct Own {
    name: Option<String>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

/// What the plugin in `folder` says of itself, in its `.claude-plugin/plugin.json`. One with no
/// manifest says nothing, and one that can't be read says why.
pub fn declared(folder: &Path) -> io::Result<Declared> {
    let own: Own = match fs::read(folder.join(".claude-plugin").join("plugin.json")) {
        Ok(bytes) => {
            let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            match serde_json::from_slice(text) {
                Ok(own) => own,
                Err(error) => {
                    return Ok(Declared {
                        fault: Some(error.to_string()),
                        ..Declared::default()
                    });
                }
            }
        }
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Own::default()
        }
        Err(error) => return Err(error),
    };
    Ok(Declared {
        name: own.name,
        dependencies: own.dependencies.into_iter().map(Needed::from).collect(),
        fault: None,
    })
}

/// What an entry can define beside the plugin's own files, where a copy of those files lacks it.
const COMPONENTS: [&str; 14] = [
    "agents",
    "channels",
    "commands",
    "experimental",
    "hooks",
    "lspServers",
    "mcpServers",
    "monitors",
    "outputStyles",
    "settings",
    "skills",
    "themes",
    "userConfig",
    "workflows",
];

impl Entry {
    /// The plugin `name`, as `origin`, read at `commit`, lists it: at its pin, or why it has
    /// none. Relative paths start in the folder `root`. What gives a commit but names no
    /// revision TJ could hold is refused.
    fn listed(
        self,
        name: &Name,
        origin: &Origin,
        commit: &Oid,
        root: &str,
    ) -> Result<Listed, EntryError> {
        let inline = if self.strict == Some(false) {
            Some("components")
        } else {
            COMPONENTS
                .into_iter()
                .find(|&component| self.rest.contains_key(component))
        };
        let mut dependencies = BTreeSet::new();
        let mut foreign = None;
        for dependency in self.dependencies {
            let Needed {
                name: needed,
                marketplace: elsewhere,
            } = dependency.into();
            if let Some(elsewhere) = elsewhere.filter(|elsewhere| elsewhere != origin.name()) {
                foreign.get_or_insert(format!("{needed}@{elsewhere}"));
            } else {
                dependencies.insert(Name::parse(&needed).map_err(EntryError::Dependency)?);
            }
        }
        let source = match (inline, foreign) {
            (Some(inline), _) => Err(Unpinned::Inline(inline.to_owned())),
            (None, Some(needed)) => Err(Unpinned::Dependency(needed)),
            (None, None) => self.source.published(origin, commit, root)?,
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
    /// The commit and place it names, or why TJ can't hold a plugin there. Relative paths start
    /// in the folder `root` of `origin`'s repository, read at `commit`.
    fn published(
        self,
        origin: &Origin,
        commit: &Oid,
        root: &str,
    ) -> Result<Result<(Pin, Published), Unpinned>, EntryError> {
        let (address, sha, folder) = match self {
            Self::Folder(path) => {
                let source = match format!("{root}/{path}").inside() {
                    folder if folder.is_empty() => Published::root(origin.repository().clone()),
                    folder => Published::folder(origin.repository().clone(), &folder)
                        .map_err(EntryError::Folder)?,
                };
                let pin = Pin::parse(commit.as_str()).map_err(EntryError::Pin)?;
                return Ok(Ok((pin, source)));
            }
            Self::Published {
                kind,
                url,
                repo,
                path,
                sha,
            } => match kind.as_str() {
                "github" => (repo, sha, None),
                "url" => (url, sha, None),
                // An absolute path is refused below, not read as one in the repository.
                "git-subdir" if path.starts_with('/') => (url, sha, Some(path)),
                "git-subdir" => (url, sha, Some(path.inside())),
                _ => return Ok(Err(Unpinned::Kind(kind))),
            },
        };
        let Ok(repository) = Repository::parse_address(&address) else {
            return Ok(Err(Unpinned::Host(address.without_userinfo())));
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

#[ext(StrExt)]
impl str {
    /// This relative path without its empty and `.` parts, such as a leading `./`.
    fn inside(&self) -> String {
        self.split('/')
            .filter(|part| !matches!(*part, "" | "."))
            .collect::<Vec<_>>()
            .join("/")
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
        // An entry whose name no settings file could select is as good as not there.
        let entries = self.plugins.into_iter().filter_map(|entry| {
            let name = Name::parse(entry.get("name")?.as_str()?).ok()?;
            let listed = serde_json::from_value::<Entry>(entry)
                .map_err(EntryError::Form)
                .and_then(|entry| entry.listed(&name, origin, commit, &self.metadata.root))
                .unwrap_or_else(|refused| Listed::Refused(refused.display_full().to_string()));
            Some((name, listed))
        });
        Ok(Marketplace::new(entries))
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn a_dependencys_version_is_no_marketplace() {
        for (text, marketplace) in [
            ("shared", None),
            ("shared@^1.2", None),
            ("shared@acme", Some("acme")),
            ("shared@acme@^1.2", Some("acme")),
        ] {
            let needed = Needed::from(Dependency::Name(text.to_owned()));

            assert_eq!(needed.name, "shared", "{text}");
            assert_eq!(needed.marketplace.as_deref(), marketplace, "{text}");
        }
    }

    #[test]
    fn a_plugins_own_manifest_is_read_past_a_byte_order_mark_and_a_broken_one_says_why() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(declared(root.path()).unwrap(), Declared::default());
        let manifest = root.path().join(".claude-plugin").join("plugin.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();

        fs::write(&manifest, "\u{feff}{\"name\": \"example\"}").unwrap();
        let found = declared(root.path()).unwrap();
        assert_eq!(
            (found.name.as_deref(), found.fault),
            (Some("example"), None)
        );

        fs::write(&manifest, "{\"name\": ").unwrap();
        let found = declared(root.path()).unwrap();
        assert_eq!(found.name, None);
        assert!(found.fault.is_some());
    }

    /// A marketplace that lists `example` alone.
    fn only(listed: Listed) -> Marketplace {
        Marketplace::new([(name("example"), listed)])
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
            (
                name("example"),
                Listed::Pinned(Plugin::new(
                    name("example"),
                    Pin::parse(PIN).unwrap(),
                    Published::root(repository.clone()),
                    BTreeSet::new(),
                )),
            ),
            (
                name("beta"),
                Listed::Pinned(Plugin::new(
                    name("beta"),
                    Pin::parse(PIN).unwrap(),
                    Published::folder(repository, "plugins/beta").unwrap(),
                    BTreeSet::from([name("example")]),
                )),
            ),
        ]);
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
                with(r#""outputStyles": "./styles""#),
                Unpinned::Inline("outputStyles".to_owned()),
            ),
            (
                with(r#""dependencies": ["alpha@other"]"#),
                Unpinned::Dependency("alpha@other".to_owned()),
            ),
            (
                with(r#""dependencies": [{"name": "alpha", "marketplace": "other"}]"#),
                Unpinned::Dependency("alpha@other".to_owned()),
            ),
        ] {
            let expected = only(Listed::Unpinned {
                reason,
                dependencies: BTreeSet::new(),
            });
            assert_eq!(read(&entry).unwrap(), expected, "{entry}");
        }
    }

    #[test]
    fn a_login_in_a_plugins_address_is_left_out_of_why_it_is_unpinned() {
        for host in ["example", "github.com"] {
            let entry = entry("example", "url", PIN)
                .replace("https://github.com/", &format!("https://me:s3cret@{host}/"));

            let marketplace = read(&entry).unwrap();

            let expected = only(Listed::Unpinned {
                reason: Unpinned::Host(format!("https://{host}/acme/example.git")),
                dependencies: BTreeSet::new(),
            });
            assert_eq!(marketplace, expected, "{entry}");
        }
    }

    #[test]
    fn a_malformed_entry_is_refused_with_why_and_the_others_stay_usable() {
        let example = entry("example", "url", PIN);
        let folder = |path: &str| {
            format!(
                r#"{{"name": "example", "source": {{"source": "git-subdir", "url": "https://github.com/acme/r", "path": "{path}", "sha": "{PIN}"}}}}"#
            )
        };
        for (entry, why) in [
            (folder("../up"), "invalid folder"),
            (folder("/root"), "invalid folder"),
            (folder(""), "invalid folder"),
            (folder("a/../b"), "invalid folder"),
            (folder(r"a\\b"), "invalid folder"),
            (
                r#"{"name": "example", "source": "../up"}"#.to_owned(),
                "invalid folder",
            ),
            (entry("example", "url", "263f041"), "invalid pin"),
            (
                example.replace(
                    r#""name": "example","#,
                    r#""name": "example", "dependencies": ["a b"],"#,
                ),
                "invalid dependency",
            ),
            (
                r#"{"name": "example", "source": 3}"#.to_owned(),
                "not a plugin's entry",
            ),
        ] {
            let marketplace = read(&format!("{entry}, {}", self::entry("beta", "url", PIN)));

            let marketplace = marketplace.unwrap();
            let shown = format!("{marketplace:?}");
            assert!(shown.contains(why), "{entry}: {shown}");
            assert_eq!(marketplace.plugin(&name("example")), None, "{entry}");
            assert!(marketplace.plugin(&name("beta")).is_some(), "{entry}");
        }
    }

    #[test]
    fn an_entry_with_no_plugin_name_is_passed_over() {
        let text = format!(
            r#"{}, {{"source": "./x"}}, {}"#,
            entry("a b", "url", PIN),
            entry("example", "url", PIN)
        );

        let marketplace = read(&text).unwrap();

        assert!(marketplace.plugin(&name("example")).is_some());
    }

    #[test]
    fn a_plugin_on_github_is_pinned_however_its_address_is_written() {
        for (kind, address) in [
            ("url", "https://github.com/acme/r.git"),
            ("url", "git@github.com:acme/r.git"),
            ("git-subdir", "acme/r"),
            ("git-subdir", "ssh://git@github.com/acme/r.git"),
        ] {
            let text = format!(
                r#"{{"name": "example", "source": {{"source": "{kind}", "url": "{address}", "path": "./plugins/x", "sha": "{PIN}"}}}}"#
            );

            let marketplace = read(&text).unwrap();

            let source = marketplace.plugin(&name("example")).unwrap().source();
            assert_eq!(source.repository().to_string(), "acme/r", "{address}");
            let folder = (kind == "git-subdir").then_some("plugins/x");
            assert_eq!(source.subfolder(), folder, "{address}");
        }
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
}
