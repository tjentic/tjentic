//! What a project selects in its own files: its plugins ([`selection`]), and the trackers for
//! new items in `.tjentic/tracker.toml`.
//!
//! A project names each tracker destination and whether TJ may create items there. The tracker
//! selection is explicit: neither the code host nor a Git remote chooses a tracker for
//! `tj item create`. `tj review` alone, when a project selects none, files the findings outside
//! a pull request's change in the pull request's own repository.

/// Whether a work item's design is on the main branch.
pub mod design;
pub mod items;
pub mod lanes;
/// A repository's parts and what every change needs, in `.tjentic/config.toml`.
pub mod parts;
pub mod pinned;
/// The review procedures in `.tjentic/config.toml`.
pub mod review;
pub mod selection;
pub mod settings;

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
        item::{FieldError, FieldName, Kind, KindError, PriorityPlace},
        plugin::Location,
        tracker::Selection,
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

/// Where a destination keeps a work item's priority.
#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum PriorityEntry {
    #[default]
    Field,
    Labels,
}

impl From<PriorityEntry> for PriorityPlace {
    fn from(entry: PriorityEntry) -> Self {
        match entry {
            PriorityEntry::Field => Self::Field,
            PriorityEntry::Labels => Self::Labels,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "provider", deny_unknown_fields)]
enum Entry {
    #[serde(rename = "github")]
    GitHub {
        repository: String,
        create: Option<Policy>,
        #[serde(default)]
        priority: PriorityEntry,
    },
    #[serde(rename = "azure-devops")]
    Azure {
        organization: String,
        project: String,
        /// Retired: `types` maps each kind of work item to a type.
        work_item_type: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        types: BTreeMap<String, String>,
        area_path: Option<String>,
        url: Option<String>,
        create: Option<Policy>,
        #[serde(default)]
        priority: PriorityEntry,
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
        /// Where issues keep their priority.
        priority: PriorityPlace,
    },
    /// Azure Boards.
    Azure(Box<azure::Settings>),
}

impl Tracker {
    /// The scope its items' references are in.
    pub fn selection(&self) -> Selection {
        match self {
            Self::GitHub { repository, .. } => Selection::github(repository),
            Self::Azure(settings) => settings.selection().clone(),
        }
    }
}

/// What a destination is selected for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Creating and editing work items, which the selection must allow.
    Write,
    /// Reading work items, which a selection that denies creation still allows.
    Read,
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
    /// The entry sets `work_item_type`, which the `types` table replaced.
    #[error(
        "work_item_type was replaced by a types table, which names the work item type for each kind: [trackers.NAME.types] with Bug = \"...\", Task = \"...\" and Feature = \"...\""
    )]
    WorkItemType,
    /// A `types` key isn't a kind of work item.
    #[error("the types table maps only Bug, Task and Feature")]
    Kind(#[source] KindError),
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
            Entry::GitHub {
                repository,
                priority,
                ..
            } => Self::GitHub {
                repository: Repository::parse(&repository).map_err(EntryError::Repository)?,
                priority: priority.into(),
            },
            Entry::Azure {
                work_item_type: Some(_),
                ..
            } => return Err(EntryError::WorkItemType),
            Entry::Azure {
                organization,
                project,
                types,
                area_path,
                url,
                priority,
                fields,
                ..
            } => Self::Azure(Box::new(
                azure::Settings::new(
                    azure::Place {
                        organization,
                        project,
                        area_path,
                        url,
                    },
                    types
                        .into_iter()
                        .map(|(kind, name)| Ok((Kind::parse(&kind)?, name)))
                        .collect::<Result<_, KindError>>()
                        .map_err(EntryError::Kind)?,
                    priority.into(),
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
    /// Select the destination for `purpose` in the project containing `directory`: the named
    /// one, the only one, or the declared default. Nothing is sent to a tracker.
    pub fn select_for(
        directory: &Path,
        name: Option<&str>,
        purpose: Purpose,
    ) -> Result<Self, SelectError> {
        let (text, file) = Self::read(directory)?;
        Self::parse(&text, file, name, purpose)
    }

    /// Every destination the project containing `directory` lists, to read.
    pub fn all(directory: &Path) -> Result<Vec<Self>, SelectError> {
        let (text, file) = Self::read(directory)?;
        let document: Document = match toml::from_str(&text) {
            Ok(document) => document,
            Err(source) => return Err(SelectError::Syntax { file, source }),
        };
        document
            .trackers
            .into_iter()
            .map(|(name, entry)| Self::listed(name, entry, &file))
            .collect()
    }

    /// The selection of the project containing `directory`, and where it is.
    fn read(directory: &Path) -> Result<(String, Location), SelectError> {
        let tree = Worktree::discover(directory).map_err(|source| SelectError::Worktree {
            directory: directory.to_path_buf(),
            source,
        })?;
        let path = tree.root().join(FILE);
        let read = fs::read_to_string(&path);
        let file = Location::new(path);
        match read {
            Ok(text) => Ok((text, file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(SelectError::Missing { file })
            }
            Err(source) => Err(SelectError::Read { file, source }),
        }
    }

    /// The destination `file` lists as `name`.
    fn listed(name: String, entry: Entry, file: &Location) -> Result<Self, SelectError> {
        match Tracker::try_from(entry) {
            Ok(tracker) => Ok(Self { name, tracker }),
            Err(source) => Err(SelectError::Entry {
                file: file.clone(),
                name,
                source: Box::new(source),
            }),
        }
    }

    /// Select the destination as [`Destination::select_for`] does, from the selection `worktree`'s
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
        Self::parse(&text, file, name, Purpose::Write)
    }

    /// The destination `text`, the selection read from `file`, gives for `name` and `purpose`.
    fn parse(
        text: &str,
        file: Location,
        name: Option<&str>,
        purpose: Purpose,
    ) -> Result<Self, SelectError> {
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
        let selected = Self::listed(chosen, entry, &file)?;
        if !allowed && purpose == Purpose::Write {
            return Err(SelectError::Denied {
                name: selected.name,
            });
        }
        Ok(selected)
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
        let error = Destination::select_for(&nested, None, Purpose::Write).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
        assert!(error.to_string().contains(".tjentic/tracker.toml"));
        let error =
            Destination::select_for(project(Some("")).path(), None, Purpose::Write).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
    }

    #[test]
    fn a_single_github_destination_is_selected_when_it_allows_creation() {
        let root = project(Some(
            "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n",
        ));
        let selected = Destination::select_for(root.path(), None, Purpose::Write).unwrap();
        assert_eq!(selected.name, "issues");
        assert!(
            matches!(selected.tracker, Tracker::GitHub { repository, priority: PriorityPlace::Field } if repository.to_string() == "paper/widget")
        );
        let root = project(Some(
            "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\npriority = \"labels\"\n",
        ));
        assert!(matches!(
            Destination::select_for(root.path(), None, Purpose::Write)
                .unwrap()
                .tracker,
            Tracker::GitHub {
                priority: PriorityPlace::Labels,
                ..
            }
        ));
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
            matches!(selected.tracker, Tracker::GitHub { repository, .. } if repository.to_string() == "paper/widget")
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
                Destination::select_for(root.path(), None, Purpose::Write),
                Err(SelectError::Denied { .. })
            ));
        }
    }

    #[test]
    fn several_destinations_need_a_default_or_a_name() {
        let text = "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n\
            [trackers.boards]\nprovider = \"azure-devops\"\norganization = \"contoso\"\nproject = \"Web\"\n\
            create = \"allow\"\n\
            [trackers.boards.types]\nTask = \"Task\"\nBug = \"Bug\"\n\
            [trackers.boards.fields.attribution]\nfield = \"Custom.Attribution\"\nvalues = [\"TechOps\"]\n";
        let root = project(Some(text));
        let error = Destination::select_for(root.path(), None, Purpose::Write).unwrap_err();
        assert!(matches!(error, SelectError::Ambiguous { .. }), "{error}");
        assert!(error.to_string().contains("boards, issues"));
        let Tracker::Azure(settings) =
            Destination::select_for(root.path(), Some("boards"), Purpose::Write)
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
            azure::Place {
                organization: "contoso".to_owned(),
                project: "Web".to_owned(),
                area_path: None,
                url: None,
            },
            BTreeMap::from([
                (Kind::Task, "Task".to_owned()),
                (Kind::Bug, "Bug".to_owned()),
            ]),
            PriorityPlace::Field,
            vec![attribution],
        )
        .unwrap();
        assert_eq!(*settings, expected);
        assert!(matches!(
            Destination::select_for(root.path(), Some("jira"), Purpose::Write),
            Err(SelectError::Unknown { .. })
        ));
        let root = project(Some(&format!("default = \"issues\"\n{text}")));
        assert_eq!(
            Destination::select_for(root.path(), None, Purpose::Write)
                .unwrap()
                .name,
            "issues"
        );
    }

    #[test]
    fn unknown_keys_providers_and_defaults_are_reported() {
        for text in [
            "[trackers.issues]\nprovider = \"github\"\nrepo = \"paper/widget\"\n",
            "[trackers.issues]\nprovider = \"jira\"\n",
            "[trackers.issues]\nprovider = \"github\"\nrepository = \"a/b\"\npriority = \"words\"\n",
        ] {
            let root = project(Some(text));
            assert!(
                matches!(
                    Destination::select_for(root.path(), None, Purpose::Write),
                    Err(SelectError::Syntax { .. })
                ),
                "{text}"
            );
        }
        let root = project(Some(
            "default = \"missing\"\n[trackers.issues]\nprovider = \"github\"\nrepository = \"a/b\"\n",
        ));
        assert!(matches!(
            Destination::select_for(root.path(), None, Purpose::Write),
            Err(SelectError::Default { name, .. }) if name == "missing"
        ));
    }

    #[test]
    fn the_chosen_trackers_settings_are_checked() {
        let entry = |root: &tempfile::TempDir| match Destination::select_for(
            root.path(),
            None,
            Purpose::Write,
        ) {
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
                 create = \"allow\"\n[trackers.t.types]\nTask = \"Task\"\n{field}"
            )))
        };
        let retired = project(Some(
            "[trackers.t]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n\
             work_item_type = \"Task\"\ncreate = \"allow\"\n",
        ));
        let error = entry(&retired);
        assert!(matches!(error, EntryError::WorkItemType));
        assert!(error.to_string().contains("types"));
        let untyped = project(Some(
            "[trackers.t]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\ncreate = \"allow\"\n",
        ));
        assert!(matches!(
            entry(&untyped),
            EntryError::Azure(azure::SettingsError::NoTypes)
        ));
        let epic = project(Some(
            "[trackers.t]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n\
             create = \"allow\"\n[trackers.t.types]\nEpic = \"Epic\"\n",
        ));
        assert!(matches!(entry(&epic), EntryError::Kind(_)));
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
