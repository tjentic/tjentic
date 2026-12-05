//! Cargo's record of what `cargo install` installed in a root, `.crates2.json`, read for the
//! entry of the running program.

use std::{collections::BTreeMap, fs, io, path::Path};

use serde::Deserialize;
use thiserror::Error;
use url::Url;

use crate::domain::forge::Oid;

use super::{Origin, Reference, Source};

/// The record's file in an install root.
pub(super) const FILE_NAME: &str = ".crates2.json";

/// The package `tj` is installed as.
const PACKAGE: &str = "tj";

/// The record could not be read.
#[derive(Debug, Error)]
pub enum RecordError {
    /// The file exists but could not be read.
    #[error("cannot read {FILE_NAME}")]
    Read(#[source] io::Error),
    /// The file is not the JSON Cargo writes.
    #[error("{FILE_NAME} is not Cargo's install record")]
    Json(#[source] serde_json::Error),
    /// The entry's source is not a URL.
    #[error("{FILE_NAME} records tj's source as {id:?}, which isn't a URL")]
    Url {
        /// The source as recorded.
        id: String,
        /// Why it isn't a URL.
        #[source]
        source: url::ParseError,
    },
    /// A Git source names no full commit.
    #[error("{FILE_NAME} records tj's source as {id:?}, with no commit")]
    Commit {
        /// The source as recorded.
        id: String,
    },
}

/// The file as Cargo writes it: each install keyed by `<package> <version> (<source>)`.
#[derive(Deserialize)]
struct Crates2 {
    installs: BTreeMap<String, Entry>,
}

/// One install: the programs it put in the root's `bin` folder.
#[derive(Deserialize)]
struct Entry {
    bins: Vec<String>,
}

impl Origin {
    /// Where the record in the install root `root` says the program named `program` came from, or
    /// [`Origin::InPlace`] when no record lists it there.
    pub(super) fn read(root: &Path, program: &str) -> Result<Self, RecordError> {
        let text = match fs::read_to_string(root.join(FILE_NAME)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::InPlace),
            Err(error) => return Err(RecordError::Read(error)),
        };
        let record: Crates2 = serde_json::from_str(&text).map_err(RecordError::Json)?;
        let Some(id) = record.installs.iter().find_map(|(key, entry)| {
            let (package, rest) = key.split_once(' ')?;
            let (_version, source) = rest.split_once(" (")?;
            (package == PACKAGE && entry.bins.iter().any(|bin| bin == program))
                .then(|| source.strip_suffix(')'))
                .flatten()
        }) else {
            return Ok(Self::InPlace);
        };
        Self::parse(id)
    }

    /// The origin a Cargo source ID names: `git+<url>?branch=<name>#<commit>`, with `tag=` or `rev=`
    /// instead or neither, or another kind such as `path+file://…`.
    fn parse(id: &str) -> Result<Self, RecordError> {
        let Some(git) = id.strip_prefix("git+") else {
            return Ok(Self::Untracked {
                source: id.split_once('+').map_or(id, |(_, rest)| rest).to_owned(),
            });
        };
        let mut url = Url::parse(git).map_err(|source| RecordError::Url {
            id: id.to_owned(),
            source,
        })?;
        let commit = url
            .fragment()
            .and_then(|fragment| Oid::parse(fragment).ok())
            .ok_or_else(|| RecordError::Commit { id: id.to_owned() })?;
        let mut reference = Reference::Head;
        let mut pinned = false;
        for (key, value) in url.query_pairs() {
            match &*key {
                "branch" => reference = Reference::Branch(value.into_owned()),
                "tag" => reference = Reference::Tag(value.into_owned()),
                "rev" => pinned = true,
                _ => {}
            }
        }
        if pinned {
            return Ok(Self::Pinned { commit });
        }
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self::Tracking {
            source: Source {
                url: url.into(),
                reference,
            },
            commit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "82136bcf182b684d61fdab823c22a3c3d142bc91";

    fn record(root: &Path, id: &str, bins: &[&str]) {
        let installs = serde_json::json!({
            "installs": {
                "other 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)": {
                    "version_req": null, "bins": ["tj"], "features": [], "all_features": false,
                    "no_default_features": false, "profile": "release",
                },
                format!("tj 0.1.0 ({id})"): {
                    "version_req": null, "bins": bins, "features": [], "all_features": false,
                    "no_default_features": false, "profile": "release",
                },
            }
        });
        fs::write(root.join(FILE_NAME), installs.to_string()).unwrap();
    }

    fn origin_of(id: &str) -> Origin {
        let root = tempfile::tempdir().unwrap();
        record(root.path(), id, &["tj"]);
        Origin::read(root.path(), "tj").unwrap()
    }

    #[test]
    fn a_branch_install_tracks_its_branch_at_its_commit() {
        let origin = origin_of(&format!(
            "git+https://github.com/tjentic/tjentic.git?branch=feature%2Fself-update#{COMMIT}"
        ));
        assert_eq!(
            origin,
            Origin::Tracking {
                source: Source {
                    url: "https://github.com/tjentic/tjentic.git".to_owned(),
                    reference: Reference::Branch("feature/self-update".to_owned()),
                },
                commit: Oid::parse(COMMIT).unwrap(),
            }
        );
    }

    #[test]
    fn a_tag_or_the_default_branch_is_tracked_too() {
        let tag = origin_of(&format!("git+file:///srv/tj.git?tag=v1#{COMMIT}"));
        let head = origin_of(&format!("git+file:///srv/tj.git#{COMMIT}"));
        assert!(matches!(
            tag,
            Origin::Tracking { source: Source { reference: Reference::Tag(name), .. }, .. }
                if name == "v1"
        ));
        assert!(matches!(
            head,
            Origin::Tracking { source: Source { reference: Reference::Head, url }, .. }
                if url == "file:///srv/tj.git"
        ));
    }

    #[test]
    fn a_revision_is_pinned_and_a_folder_untracked() {
        let pinned = origin_of(&format!("git+file:///srv/tj.git?rev=82136bc#{COMMIT}"));
        let folder = origin_of("path+file:///home/me/tjentic");
        assert_eq!(
            pinned,
            Origin::Pinned {
                commit: Oid::parse(COMMIT).unwrap()
            }
        );
        assert_eq!(
            folder,
            Origin::Untracked {
                source: "file:///home/me/tjentic".to_owned()
            }
        );
    }

    #[test]
    fn a_program_no_record_lists_runs_in_place() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(Origin::read(root.path(), "tj").unwrap(), Origin::InPlace);
        record(root.path(), "path+file:///home/me/tjentic", &["tj-other"]);
        assert_eq!(Origin::read(root.path(), "tj").unwrap(), Origin::InPlace);
    }

    #[test]
    fn a_git_source_without_a_commit_is_refused() {
        let root = tempfile::tempdir().unwrap();
        record(root.path(), "git+file:///srv/tj.git?branch=main", &["tj"]);
        assert!(matches!(
            Origin::read(root.path(), "tj"),
            Err(RecordError::Commit { .. })
        ));
        fs::write(root.path().join(FILE_NAME), "{").unwrap();
        assert!(matches!(
            Origin::read(root.path(), "tj"),
            Err(RecordError::Json(_))
        ));
    }
}
