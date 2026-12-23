//! What a project selects in its own files: its plugins ([`selection`]), and the trackers for
//! new items in `.tjentic/tracker.toml`.
//!
//! A project names each tracker destination and whether TJ may create items there. The tracker
//! selection is explicit: neither the code host nor a Git remote chooses a tracker for
//! `tj item create`. `tj review` alone, when a project selects none, files the findings outside
//! a pull request's change in the pull request's own repository.

/// The review procedures in `.tjentic/config.toml`.
pub mod review;
pub mod selection;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    azure,
    domain::{
        forge::{Oid, Repository, RepositoryError},
        item::{FieldError, FieldName},
        plugin::Location,
    },
    worktree::{self, DiscoverError, Worktree},
};

/// Where the selection lives, relative to the worktree root.
pub const FILE: &str = ".tjentic/tracker.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    default: Option<String>,
    #[serde(default)]
    trackers: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Policy {
    Allow,
    Deny,
}

#[derive(Deserialize)]
#[serde(tag = "provider", deny_unknown_fields)]
enum Entry {
    #[serde(rename = "github")]
    GitHub {
        repository: String,
        create: Option<Policy>,
    },
    #[serde(rename = "azure-devops")]
    Azure {
        organization: String,
        project: String,
        work_item_type: String,
        area_path: Option<String>,
        url: Option<String>,
        create: Option<Policy>,
        #[serde(default)]
        fields: BTreeMap<String, FieldEntry>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldEntry {
    field: String,
    #[serde(default)]
    values: Vec<String>,
}

/// The adapter settings of a selected destination.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tracker {
    /// GitHub Issues on github.com.
    GitHub {
        /// Where issues are created.
        repository: Repository,
    },
    /// Azure Boards.
    Azure(Box<azure::Settings>),
}

/// A project's destination for new items, selected for creation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Destination {
    /// The project's name for it.
    pub name: String,
    /// The tracker it creates items in, and how.
    pub tracker: Tracker,
}

/// The project's tracker selection does not identify one destination that allows creation.
#[derive(Debug, Error)]
pub enum SelectError {
    /// The directory is not inside a Git worktree.
    #[error("{} is not inside a Git worktree, so it selects no tracker", .directory.display())]
    Worktree {
        /// The directory searched for a Git worktree.
        directory: PathBuf,
        /// Why discovery failed.
        #[source]
        source: DiscoverError,
    },
    /// The worktree has no selection.
    #[error(
        "this project selects no tracker: add {file} naming a GitHub repository or an Azure Boards project and `create = \"allow\"`"
    )]
    Missing {
        /// The expected file.
        file: Location,
    },
    /// The selection could not be read.
    #[error("cannot read {file}")]
    Read {
        /// The project's tracker selection file.
        file: Location,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The selection could not be read at a commit.
    #[error("cannot read {FILE} at {commit}")]
    ReadAt {
        /// The commit, such as a base branch's head.
        commit: String,
        /// Why.
        #[source]
        source: ReadAtError,
    },
    /// The selection is not a TOML table of trackers.
    #[error("{file} is not a valid tracker selection")]
    Syntax {
        /// The project's tracker selection file.
        file: Location,
        /// Why.
        #[source]
        source: toml::de::Error,
    },
    /// The default names no listed tracker.
    #[error("the default tracker `{name}` is not listed in {file}")]
    Default {
        /// The project's tracker selection file.
        file: Location,
        /// The name the file gives as its default.
        name: String,
    },
    /// The chosen tracker's settings are not valid.
    #[error("tracker `{name}` in {file} is not valid")]
    Entry {
        /// The project's tracker selection file.
        file: Location,
        /// The project's name for the destination.
        name: String,
        /// What is wrong.
        #[source]
        source: Box<EntryError>,
    },
    /// Several destinations and no default.
    #[error(
        "this project selects several trackers ({}) and no default; name one as the tracker",
        .names.join(", ")
    )]
    Ambiguous {
        /// The destination names.
        names: Vec<String>,
    },
    /// No destination has the requested name.
    #[error("this project selects no tracker named `{name}`; it selects {}", .names.join(", "))]
    Unknown {
        /// The requested name.
        name: String,
        /// The destination names.
        names: Vec<String>,
    },
    /// The project does not allow TJ to create items in this destination.
    #[error(
        "this project does not allow TJ to create items in tracker `{name}`; its selection must say `create = \"allow\"`"
    )]
    Denied {
        /// The project's name for the destination.
        name: String,
    },
}

/// A tracker's settings do not describe a destination.
#[derive(Debug, Error)]
pub enum EntryError {
    /// The GitHub repository is not `owner/name`.
    #[error(transparent)]
    Repository(RepositoryError),
    /// A required field is not declared correctly.
    #[error(transparent)]
    Field(FieldEntryError),
    /// The Azure DevOps settings do not describe a destination.
    #[error(transparent)]
    Azure(azure::SettingsError),
}

/// A `[trackers.NAME.fields.FIELD]` table does not declare a field.
#[derive(Debug, Error)]
pub enum FieldEntryError {
    /// The table's key is not a field name.
    #[error(transparent)]
    Name(FieldError),
    /// The table names no work item field.
    #[error(transparent)]
    Path(azure::PathError),
}

impl Entry {
    fn allows_creation(&self) -> bool {
        matches!(
            self,
            Self::GitHub {
                create: Some(Policy::Allow),
                ..
            } | Self::Azure {
                create: Some(Policy::Allow),
                ..
            }
        )
    }
}

impl TryFrom<Entry> for Tracker {
    type Error = EntryError;

    fn try_from(entry: Entry) -> Result<Self, EntryError> {
        Ok(match entry {
            Entry::GitHub { repository, .. } => Self::GitHub {
                repository: Repository::parse(&repository).map_err(EntryError::Repository)?,
            },
            Entry::Azure {
                organization,
                project,
                work_item_type,
                area_path,
                url,
                fields,
                ..
            } => Self::Azure(Box::new(
                azure::Settings::new(
                    organization,
                    project,
                    work_item_type,
                    area_path,
                    url,
                    fields
                        .into_iter()
                        .map(azure::Field::try_from)
                        .collect::<Result<_, _>>()
                        .map_err(EntryError::Field)?,
                )
                .map_err(EntryError::Azure)?,
            )),
        })
    }
}

/// Why a commit's selection could not be read.
#[derive(Debug, Error)]
pub enum ReadAtError {
    /// Git could not give the file.
    #[error(transparent)]
    Git(worktree::FileError),
    /// The file isn't text.
    #[error("it is not UTF-8 text")]
    Encoding(#[source] std::string::FromUtf8Error),
}

/// A `[trackers.NAME.fields.FIELD]` table and its key.
impl TryFrom<(String, FieldEntry)> for azure::Field {
    type Error = FieldEntryError;

    fn try_from((name, entry): (String, FieldEntry)) -> Result<Self, FieldEntryError> {
        Self::new(
            FieldName::parse(&name).map_err(FieldEntryError::Name)?,
            entry.field,
            entry.values,
        )
        .map_err(FieldEntryError::Path)
    }
}

impl Destination {
    /// Select the destination for new items in the project containing `directory`: the named
    /// one, the only one, or the declared default. Nothing is sent to a tracker.
    pub fn select(directory: &Path, name: Option<&str>) -> Result<Self, SelectError> {
        let tree = Worktree::discover(directory).map_err(|source| SelectError::Worktree {
            directory: directory.to_path_buf(),
            source,
        })?;
        let path = tree.root().join(FILE);
        let read = fs::read_to_string(&path);
        let file = Location::new(path);
        let text = match read {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SelectError::Missing { file });
            }
            Err(source) => return Err(SelectError::Read { file, source }),
        };
        Self::parse(&text, file, name)
    }

    /// Select the destination as [`Destination::select`] does, from the selection `worktree`'s
    /// repository holds at `commit`, such as a base branch's head, so a pull request under
    /// review can't choose its own.
    pub fn select_at(
        worktree: &Worktree,
        commit: &Oid,
        name: Option<&str>,
    ) -> Result<Self, SelectError> {
        let failed = |source| SelectError::ReadAt {
            commit: commit.as_str().to_owned(),
            source,
        };
        let file = Location::committed(FILE.into(), commit.as_str().to_owned());
        let Some(bytes) = worktree
            .file_at(commit, FILE)
            .map_err(|source| failed(ReadAtError::Git(source)))?
        else {
            return Err(SelectError::Missing { file });
        };
        let text =
            String::from_utf8(bytes).map_err(|source| failed(ReadAtError::Encoding(source)))?;
        Self::parse(&text, file, name)
    }

    /// The destination `text`, the selection read from `file`, gives for `name`.
    fn parse(text: &str, file: Location, name: Option<&str>) -> Result<Self, SelectError> {
        let document: Document = match toml::from_str(text) {
            Ok(document) => document,
            Err(source) => return Err(SelectError::Syntax { file, source }),
        };
        let names: Vec<String> = document.trackers.keys().cloned().collect();
        if let Some(default) = document.default.as_deref()
            && !document.trackers.contains_key(default)
        {
            return Err(SelectError::Default {
                file,
                name: default.to_owned(),
            });
        }
        let chosen = match (name, document.default.as_deref()) {
            (Some(name), _) => name.to_owned(),
            (None, Some(default)) => default.to_owned(),
            (None, None) if names.len() == 1 => names[0].clone(),
            (None, None) if names.is_empty() => return Err(SelectError::Missing { file }),
            (None, None) => return Err(SelectError::Ambiguous { names }),
        };
        let mut trackers = document.trackers;
        let Some(entry) = trackers.remove(&chosen) else {
            return Err(SelectError::Unknown {
                name: chosen,
                names,
            });
        };
        let allowed = entry.allows_creation();
        let tracker = match Tracker::try_from(entry) {
            Ok(tracker) => tracker,
            Err(source) => {
                return Err(SelectError::Entry {
                    file,
                    name: chosen,
                    source: Box::new(source),
                });
            }
        };
        if !allowed {
            return Err(SelectError::Denied { name: chosen });
        }
        Ok(Self {
            name: chosen,
            tracker,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn project(selection: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .arg(root.path())
                .status()
                .unwrap()
                .success()
        );
        if let Some(text) = selection {
            fs::create_dir(root.path().join(".tjentic")).unwrap();
            fs::write(root.path().join(FILE), text).unwrap();
        }
        root
    }

    #[test]
    fn a_project_without_a_selection_is_reported_before_anything_is_written() {
        let root = project(None);
        let nested = root.path().join("src");
        fs::create_dir(&nested).unwrap();
        let error = Destination::select(&nested, None).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
        assert!(error.to_string().contains(".tjentic/tracker.toml"));
        let error = Destination::select(project(Some("")).path(), None).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
    }

    #[test]
    fn a_single_github_destination_is_selected_when_it_allows_creation() {
        let root = project(Some(
            "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n",
        ));
        let selected = Destination::select(root.path(), None).unwrap();
        assert_eq!(selected.name, "issues");
        assert!(
            matches!(selected.tracker, Tracker::GitHub { repository } if repository.to_string() == "paper/widget")
        );
    }

    #[test]
    fn a_selection_at_a_commit_ignores_the_working_tree() {
        let selection = |repository: &str| {
            format!(
                "[trackers.issues]\nprovider = \"github\"\nrepository = \"{repository}\"\ncreate = \"allow\"\n"
            )
        };
        let root = project(Some(&selection("paper/widget")));
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(root.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "selection"]);
        let commit = Oid::parse(git(&["rev-parse", "HEAD"]).trim()).unwrap();
        fs::write(root.path().join(FILE), selection("paper/other")).unwrap();
        let tree = Worktree::discover(root.path()).unwrap();

        let selected = Destination::select_at(&tree, &commit, None).unwrap();

        assert!(
            matches!(selected.tracker, Tracker::GitHub { repository } if repository.to_string() == "paper/widget")
        );
        git(&["rm", "-q", "-f", FILE]);
        git(&["commit", "-q", "-m", "none"]);
        let commit = Oid::parse(git(&["rev-parse", "HEAD"]).trim()).unwrap();
        let error = Destination::select_at(&tree, &commit, None).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
    }

    #[test]
    fn creation_must_be_allowed_explicitly() {
        for policy in ["", "create = \"deny\"\n"] {
            let root = project(Some(&format!(
                "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\n{policy}"
            )));
            assert!(matches!(
                Destination::select(root.path(), None),
                Err(SelectError::Denied { .. })
            ));
        }
    }

    #[test]
    fn several_destinations_need_a_default_or_a_name() {
        let text = "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n\
            [trackers.boards]\nprovider = \"azure-devops\"\norganization = \"contoso\"\nproject = \"Web\"\n\
            work_item_type = \"Task\"\ncreate = \"allow\"\n\
            [trackers.boards.fields.attribution]\nfield = \"Custom.Attribution\"\nvalues = [\"TechOps\"]\n";
        let root = project(Some(text));
        let error = Destination::select(root.path(), None).unwrap_err();
        assert!(matches!(error, SelectError::Ambiguous { .. }), "{error}");
        assert!(error.to_string().contains("boards, issues"));
        let Tracker::Azure(settings) = Destination::select(root.path(), Some("boards"))
            .unwrap()
            .tracker
        else {
            panic!("expected Azure Boards");
        };
        let attribution = azure::Field::new(
            FieldName::parse("attribution").unwrap(),
            "Custom.Attribution".to_owned(),
            vec!["TechOps".to_owned()],
        )
        .unwrap();
        let expected = azure::Settings::new(
            "contoso".to_owned(),
            "Web".to_owned(),
            "Task".to_owned(),
            None,
            None,
            vec![attribution],
        )
        .unwrap();
        assert_eq!(*settings, expected);
        assert!(matches!(
            Destination::select(root.path(), Some("jira")),
            Err(SelectError::Unknown { .. })
        ));
        let root = project(Some(&format!("default = \"issues\"\n{text}")));
        assert_eq!(
            Destination::select(root.path(), None).unwrap().name,
            "issues"
        );
    }

    #[test]
    fn unknown_keys_providers_and_defaults_are_reported() {
        for text in [
            "[trackers.issues]\nprovider = \"github\"\nrepo = \"paper/widget\"\n",
            "[trackers.issues]\nprovider = \"jira\"\n",
            "[trackers.boards]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n",
        ] {
            let root = project(Some(text));
            assert!(
                matches!(
                    Destination::select(root.path(), None),
                    Err(SelectError::Syntax { .. })
                ),
                "{text}"
            );
        }
        let root = project(Some(
            "default = \"missing\"\n[trackers.issues]\nprovider = \"github\"\nrepository = \"a/b\"\n",
        ));
        assert!(matches!(
            Destination::select(root.path(), None),
            Err(SelectError::Default { name, .. }) if name == "missing"
        ));
    }

    #[test]
    fn the_chosen_trackers_settings_are_checked() {
        let entry = |root: &tempfile::TempDir| match Destination::select(root.path(), None) {
            Err(SelectError::Entry { name, source, .. }) if name == "t" => *source,
            other => panic!("{other:?}"),
        };
        let root = project(Some(
            "[trackers.t]\nprovider = \"github\"\nrepository = \"pa per/w\"\ncreate = \"allow\"\n",
        ));
        assert!(matches!(entry(&root), EntryError::Repository(_)));
        let azure = |field: &str| {
            project(Some(&format!(
                "[trackers.t]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n\
                 work_item_type = \"Task\"\ncreate = \"allow\"\n{field}"
            )))
        };
        assert!(matches!(
            entry(&azure(
                "[trackers.t.fields.\"a b\"]\nfield = \"Custom.A\"\n"
            )),
            EntryError::Field(FieldEntryError::Name(_))
        ));
        assert!(matches!(
            entry(&azure("[trackers.t.fields.a]\nfield = \" \"\n")),
            EntryError::Field(FieldEntryError::Path(error)) if error.to_string().contains("`a`")
        ));
    }
}
