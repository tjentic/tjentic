use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

use crate::domain::plugin::Revision;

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
    plugins: std::collections::BTreeMap<String, Vec<Entry>>,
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

    /// Whether `folder` is a copy Claude installed of `revision`, from the tjentic marketplace.
    /// It names the copy, not what is in it now: comparing its files with the publisher's tree
    /// is TJ's own revisions' work.
    pub fn holds(&self, revision: &Revision, folder: &Path) -> bool {
        let identity = format!("{}@tjentic", revision.plugin());
        let commit = revision.pin().commit().as_str().to_ascii_lowercase();
        let Ok(folder) = folder.canonicalize() else {
            return false;
        };
        self.0.iter().any(|(each, at, path)| {
            *each == identity
                && *at == commit
                && path.canonicalize().is_ok_and(|path| path == folder)
        })
    }
}
