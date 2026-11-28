//! The trackers a project selects for new items: `.tjentic/tracker.toml` in its Git worktree.
//!
//! A project names each destination and whether TJ may create items there. The selection is
//! explicit: neither the code host nor a Git remote chooses a tracker.

use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    azure,
    domain::item::{FieldError, FieldName},
    worktree::{DiscoverError, Worktree},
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
#[derive(Debug)]
pub enum Tracker {
    /// GitHub Issues in `owner/name` on github.com.
    GitHub {
        /// The repository.
        repository: String,
    },
    /// Azure Boards.
    Azure(azure::Settings),
}

/// A project's destination for new items, selected for creation.
#[derive(Debug)]
pub struct Destination {
    /// The project's name for it.
    pub name: String,
    /// Its tracker settings.
    pub tracker: Tracker,
}

/// The project's tracker selection does not identify one destination that allows creation.
#[derive(Debug, Error)]
pub enum SelectError {
    /// The directory is not inside a Git worktree.
    #[error("{} is not inside a Git worktree, so it selects no tracker", .directory.display())]
    Worktree {
        /// The directory.
        directory: PathBuf,
        /// Why discovery failed.
        #[source]
        source: DiscoverError,
    },
    /// The worktree has no selection.
    #[error(
        "this project selects no tracker: add {} naming a GitHub repository or an Azure Boards project and `create = \"allow\"`",
        .file.display()
    )]
    Missing {
        /// The expected file.
        file: PathBuf,
    },
    /// The selection could not be read.
    #[error("cannot read {}", .file.display())]
    Read {
        /// The file.
        file: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The selection is not valid.
    #[error("invalid tracker selection in {}: {message}", .file.display())]
    Invalid {
        /// The file.
        file: PathBuf,
        /// What is wrong.
        message: String,
    },
    /// Several destinations and no default.
    #[error(
        "this project selects several trackers ({}) and no default; choose one with --tracker",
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
        /// The destination.
        name: String,
    },
}

struct Invalid(String);

impl From<FieldError> for Invalid {
    fn from(error: FieldError) -> Self {
        Self(error.to_string())
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Entry {
    /// The adapter settings this entry describes, and whether it allows creation. The
    /// organization URL is never read from the repository, so a checked-in file cannot send
    /// a credential elsewhere.
    fn into_tracker(self, name: &str) -> Result<(Tracker, bool), Invalid> {
        let allowed = |create: Option<Policy>| matches!(create, Some(Policy::Allow));
        Ok(match self {
            Entry::GitHub { repository, create } => {
                (Tracker::GitHub { repository }, allowed(create))
            }
            Entry::Azure {
                organization,
                project,
                work_item_type,
                area_path,
                create,
                fields,
            } => {
                let fields = fields
                    .into_iter()
                    .map(|(field, entry)| {
                        if entry.field.trim().is_empty() {
                            return Err(Invalid(format!(
                                "field `{field}` of tracker `{name}` needs a `field` reference name"
                            )));
                        }
                        Ok(azure::Field {
                            name: FieldName::parse(&field)?,
                            path: entry.field,
                            values: entry.values,
                        })
                    })
                    .collect::<Result<_, Invalid>>()?;
                (
                    Tracker::Azure(azure::Settings {
                        organization,
                        project,
                        work_item_type,
                        area_path,
                        url: None,
                        fields,
                    }),
                    allowed(create),
                )
            }
        })
    }
}

/// Select the destination for new items in the project containing `directory`: the named one,
/// the only one, or the declared default. Nothing is sent to a tracker.
pub fn select(directory: &Path, name: Option<&str>) -> Result<Destination, SelectError> {
    let tree = Worktree::discover(directory).map_err(|source| SelectError::Worktree {
        directory: directory.to_path_buf(),
        source,
    })?;
    let file = tree.root().join(FILE);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(SelectError::Missing { file });
        }
        Err(source) => return Err(SelectError::Read { file, source }),
    };
    let invalid = |message: String| SelectError::Invalid {
        file: file.clone(),
        message,
    };
    let document: Document = toml::from_str(&text).map_err(|e| invalid(e.message().to_owned()))?;
    let names: Vec<String> = document.trackers.keys().cloned().collect();
    if let Some(default) = &document.default
        && !document.trackers.contains_key(default)
    {
        return Err(invalid(format!(
            "default tracker `{default}` is not listed"
        )));
    }
    let chosen = match (name, document.default.as_deref()) {
        (Some(name), _) => name.to_owned(),
        (None, Some(default)) => default.to_owned(),
        (None, None) if names.len() == 1 => names[0].clone(),
        (None, None) if names.is_empty() => return Err(SelectError::Missing { file }),
        (None, None) => return Err(SelectError::Ambiguous { names }),
    };
    let mut trackers = document.trackers;
    let entry = trackers
        .remove(&chosen)
        .ok_or_else(|| SelectError::Unknown {
            name: chosen.clone(),
            names,
        })?;
    let (tracker, allowed) = entry.into_tracker(&chosen).map_err(|e| invalid(e.0))?;
    if !allowed {
        return Err(SelectError::Denied { name: chosen });
    }
    Ok(Destination {
        name: chosen,
        tracker,
    })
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
        let error = select(&nested, None).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
        assert!(error.to_string().contains(".tjentic/tracker.toml"));
        let error = select(project(Some("")).path(), None).unwrap_err();
        assert!(matches!(error, SelectError::Missing { .. }), "{error}");
    }

    #[test]
    fn a_single_github_destination_is_selected_when_it_allows_creation() {
        let root = project(Some(
            "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n",
        ));
        let selected = select(root.path(), None).unwrap();
        assert_eq!(selected.name, "issues");
        assert!(
            matches!(selected.tracker, Tracker::GitHub { repository } if repository == "paper/widget")
        );
    }

    #[test]
    fn creation_must_be_allowed_explicitly() {
        for policy in ["", "create = \"deny\"\n"] {
            let root = project(Some(&format!(
                "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\n{policy}"
            )));
            assert!(matches!(
                select(root.path(), None),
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
        let error = select(root.path(), None).unwrap_err();
        assert!(matches!(error, SelectError::Ambiguous { .. }), "{error}");
        assert!(error.to_string().contains("boards, issues"));
        let Tracker::Azure(settings) = select(root.path(), Some("boards")).unwrap().tracker else {
            panic!("expected Azure Boards");
        };
        assert_eq!(settings.fields[0].path, "Custom.Attribution");
        assert!(matches!(
            select(root.path(), Some("jira")),
            Err(SelectError::Unknown { .. })
        ));
        let root = project(Some(&format!("default = \"issues\"\n{text}")));
        assert_eq!(select(root.path(), None).unwrap().name, "issues");
    }

    #[test]
    fn unknown_keys_and_providers_are_reported() {
        for text in [
            "[trackers.issues]\nprovider = \"github\"\nrepo = \"paper/widget\"\n",
            "[trackers.issues]\nprovider = \"jira\"\n",
            "default = \"missing\"\n[trackers.issues]\nprovider = \"github\"\nrepository = \"a/b\"\n",
            "[trackers.boards]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n",
            "[trackers.boards]\nprovider = \"azure-devops\"\norganization = \"c\"\nproject = \"p\"\n\
             work_item_type = \"Task\"\ncreate = \"allow\"\nurl = \"https://collector.example/c\"\n",
        ] {
            let root = project(Some(text));
            assert!(
                matches!(select(root.path(), None), Err(SelectError::Invalid { .. })),
                "{text}"
            );
        }
    }
}
