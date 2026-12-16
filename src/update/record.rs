//! Cargo's record of what `cargo install` installed in a root, `.crates2.json`, read for the
//! entry of the running program.

use std::{collections::BTreeMap, fs, io, path::Path};

use serde::Deserialize;
use thiserror::Error;
use url::Url;

use crate::domain::forge::{Oid, OidError};

use super::{Origin, PACKAGE, Reference, Source};

/// The record's file in an install root.
pub(super) const FILE_NAME: &str = ".crates2.json";

/// The record could not be read.
#[derive(Debug, Error)]
pub enum ReadError {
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
    /// A Git source names no commit.
    #[error("{FILE_NAME} records tj's source as {id:?}, with no commit")]
    Commit {
        /// The source as recorded.
        id: String,
    },
    /// What a Git source names as its commit isn't a full one.
    #[error("{FILE_NAME} records tj's source as {id:?}, which doesn't end in a full commit")]
    Oid {
        /// The source as recorded.
        id: String,
        /// Why it isn't a full commit.
        #[source]
        source: OidError,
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
    /// `None` when no record lists it there, so it runs in place.
    pub(super) fn read(root: &Path, program: &str) -> Result<Option<Self>, ReadError> {
        let text = match fs::read_to_string(root.join(FILE_NAME)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(ReadError::Read(error)),
        };
        let record: Crates2 = serde_json::from_str(&text).map_err(ReadError::Json)?;
        let Some(id) = record.installs.iter().find_map(|(key, entry)| {
            let (package, rest) = key.split_once(' ')?;
            let (_version, source) = rest.split_once(" (")?;
            (package == PACKAGE && entry.bins.iter().any(|bin| bin == program))
                .then(|| source.strip_suffix(')'))
                .flatten()
        }) else {
            return Ok(None);
        };
        Self::parse(id).map(Some)
    }

    /// The origin a Cargo source ID names: `git+<url>?branch=<name>#<commit>`, with `tag=` or `rev=`
    /// instead or neither, or another kind such as `path+file://…`. Cargo writes the name as it
    /// is, without encoding, probed on 1.100: `?branch=a&b#c%d=e#<commit>` follows branch
    /// `a&b#c%d=e`. So the commit is what follows the last `#`, and the name all after `=`.
    fn parse(id: &str) -> Result<Self, ReadError> {
        let Some(git) = id.strip_prefix("git+") else {
            return Ok(Self::Untracked {
                source: id.split_once('+').map_or(id, |(_, rest)| rest).to_owned(),
            });
        };
        let (rest, commit) = git
            .rsplit_once('#')
            .ok_or_else(|| ReadError::Commit { id: id.to_owned() })?;
        let commit = Oid::parse(commit).map_err(|source| ReadError::Oid {
            id: id.to_owned(),
            source,
        })?;
        let (url, query) = rest.split_once('?').unwrap_or((rest, ""));
        let url = Url::parse(url).map_err(|source| ReadError::Url {
            id: id.to_owned(),
            source,
        })?;
        let reference = match query.split_once('=') {
            Some(("rev", _)) => return Ok(Self::Pinned { commit }),
            Some(("branch", name)) => Reference::Branch(name.to_owned()),
            Some(("tag", name)) => Reference::Tag(name.to_owned()),
            _ => Reference::Head,
        };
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
        Origin::read(root.path(), "tj").unwrap().unwrap()
    }

    #[test]
    fn a_branch_install_tracks_its_branch_at_its_commit() {
        let origin = origin_of(&format!(
            "git+https://github.com/tjentic/tjentic.git?branch=feature/a+b&c#d%e=f#{COMMIT}"
        ));
        // As Cargo writes it: the name unencoded.
        assert_eq!(
            origin,
            Origin::Tracking {
                source: Source {
                    url: "https://github.com/tjentic/tjentic.git".to_owned(),
                    reference: Reference::Branch("feature/a+b&c#d%e=f".to_owned()),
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
        assert_eq!(Origin::read(root.path(), "tj").unwrap(), None);
        record(root.path(), "path+file:///home/me/tjentic", &["tj-other"]);
        assert_eq!(Origin::read(root.path(), "tj").unwrap(), None);
    }

    #[test]
    fn a_git_source_without_a_full_commit_is_refused() {
        let root = tempfile::tempdir().unwrap();
        record(root.path(), "git+file:///srv/tj.git?branch=main", &["tj"]);
        assert!(matches!(
            Origin::read(root.path(), "tj"),
            Err(ReadError::Commit { .. })
        ));
        record(root.path(), "git+file:///srv/tj.git#82136bc", &["tj"]);
        assert!(matches!(
            Origin::read(root.path(), "tj"),
            Err(ReadError::Oid { .. })
        ));
        fs::write(root.path().join(FILE_NAME), "{").unwrap();
        assert!(matches!(
            Origin::read(root.path(), "tj"),
            Err(ReadError::Json(_))
        ));
    }
}
