//! Cargo's record of what `cargo install` installed in a root, `.crates2.json`, read for the
//! entry of the running program.

use std::{collections::BTreeMap, fs, io, path::Path};

use serde::Deserialize;
use thiserror::Error;

use crate::{
    domain::forge::{Oid, OidError},
    excerpt::StrExt,
};

use super::{
    Origin, PACKAGE, Reference, Source,
    remote::{ParseError, Url},
};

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
    #[error("{FILE_NAME} records tj's source as {id}, which isn't a URL")]
    Url {
        /// The source as recorded, quoted, unless it may hold a credential.
        id: String,
        /// Why it isn't a URL.
        #[source]
        source: ParseError,
    },
    /// The followed source's URL holds a credential, which `cargo` would print.
    #[error(
        "the source's URL holds a credential. Install tj again from the URL without it, and keep \
         the login in a Git credential helper"
    )]
    Credential,
    /// A Git source names no commit.
    #[error("{FILE_NAME} records tj's source as {id}, with no commit")]
    Commit {
        /// As in [`Self::Url`].
        id: String,
    },
    /// What a Git source names as its commit isn't a full one.
    #[error("{FILE_NAME} records tj's source as {id}, without a full commit")]
    Oid {
        /// As in [`Self::Url`].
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
    /// [`Origin::InPlace`] when no record lists it there.
    pub(super) fn read(root: &Path, program: &str) -> Result<Self, ReadError> {
        let text = match fs::read_to_string(root.join(FILE_NAME)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::InPlace),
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
            return Ok(Self::InPlace);
        };
        Self::parse(id)
    }

    /// The origin a Cargo source ID names: `git+<url>?branch=<name>#<commit>`, with `tag=` or `rev=`
    /// instead or neither, or another kind such as `path+file://…`. Cargo writes the name as it
    /// is, without encoding, probed on 1.100: `?branch=a&b#c%d=e#<commit>` follows branch
    /// `a&b#c%d=e`. So the commit is what follows the last `#`, and the name all after `=`.
    fn parse(id: &str) -> Result<Self, ReadError> {
        let Some(git) = id.strip_prefix("git+") else {
            let source = id.split_once('+').map_or(id, |(_, rest)| rest);
            return Ok(Self::Untracked {
                source: source.without_userinfo(),
            });
        };
        let shown = || {
            if id.contains('@') {
                "text that may hold a credential".to_owned()
            } else {
                format!("{id:?}")
            }
        };
        let (rest, commit) = git
            .rsplit_once('#')
            .ok_or_else(|| ReadError::Commit { id: shown() })?;
        let commit = Oid::parse(commit).map_err(|source| ReadError::Oid {
            id: shown(),
            source,
        })?;
        let (url, query) = rest.split_once('?').unwrap_or((rest, ""));
        let reference = match query.split_once('=') {
            Some(("rev", _)) => return Ok(Self::Pinned { commit }),
            Some(("branch", name)) => Reference::Branch(name.to_owned()),
            Some(("tag", name)) => Reference::Tag(name.to_owned()),
            _ => Reference::Head,
        };
        let url = Url::parse(url).map_err(|source| match source {
            ParseError::Credential => ReadError::Credential,
            source => ReadError::Url {
                id: shown(),
                source,
            },
        })?;
        Ok(Self::Tracking {
            source: Source { url, reference },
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
            "git+https://github.com/tjentic/tjentic.git?branch=feature/a+b&c#d%e=f#{COMMIT}"
        ));
        // As Cargo writes it: the name unencoded.
        assert_eq!(
            origin,
            Origin::Tracking {
                source: Source {
                    url: Url::parse("https://github.com/tjentic/tjentic.git").unwrap(),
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
                if url.to_string() == "file:///srv/tj.git"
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
