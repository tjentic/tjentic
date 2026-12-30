//! The file in TJ's state that keeps a pull request's finished review until GitHub has it.

use std::{
    fs, io,
    io::Write as _,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use atomic_write_file::AtomicWriteFile;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::domain::{
    forge::{Oid, OidError, Repository},
    review::{
        Base, Status,
        ports::{Keep, KeepError},
        record::{Decisions, FindingId, FindingIdError},
        unposted::{Unposted, Written},
    },
};

/// The version of the file this `tj` writes, and the only one it reads.
const VERSION: u32 = 1;

/// Where one pull request's unposted review is kept. The caller holds that pull request's turn
/// to be reviewed on this machine, so no two runs use the file at once.
#[derive(Debug)]
pub struct File {
    path: PathBuf,
}

/// A kept review can't be used, so the pull request is reviewed again.
#[derive(Debug, Error)]
pub enum ReadError {
    /// Its file couldn't be read.
    #[error("could not read {}", .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file isn't in the form this `tj` writes.
    #[error("the kept review is not in the expected form")]
    Json(#[source] serde_json::Error),
    /// Another version of `tj` wrote it.
    #[error("the kept review is version {0}, which this tj doesn't read")]
    Version(u32),
    /// It names a commit that isn't a full object ID.
    #[error("the kept review names an unusable commit")]
    Commit(#[source] OidError),
    /// A ticked box names no finding.
    #[error("the kept review names an unusable finding")]
    Finding(#[source] FindingIdError),
}

impl File {
    /// The file in TJ's `state` folder for pull request `number` of `repository`.
    pub fn new(state: &Path, repository: &Repository, number: NonZeroU32) -> Self {
        Self {
            path: state.join(format!(
                "review-{}+{}-{number}.json",
                repository.owner(),
                repository.name()
            )),
        }
    }

    /// The review kept here, if one is.
    pub fn read(&self) -> Result<Option<Unposted>, ReadError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ReadError::File {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        let Versioned { version } = serde_json::from_str(&text).map_err(ReadError::Json)?;
        if version != VERSION {
            return Err(ReadError::Version(version));
        }
        serde_json::from_str::<Saved>(&text)
            .map_err(ReadError::Json)?
            .try_into()
            .map(Some)
    }
}

impl Keep for File {
    fn keep(&self, unposted: &Unposted) -> Result<(), KeepError> {
        let text = serde_json::to_string(&Saved::from(unposted)).expect("a review serializes");
        let write = || {
            #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets a mode"))]
            let mut options = AtomicWriteFile::options();
            // A review can quote a private repository and describe an unfixed weakness.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&self.path)?;
            file.write_all(text.as_bytes())?;
            file.commit()
        };
        write().map_err(|source: io::Error| KeepError(source.into()))
    }

    fn discard(&self) {
        // One that can't be removed is checked again before it is posted: once its comment is
        // up, GitHub's newest record is no longer the one it built on.
        let _ = fs::remove_file(&self.path);
    }
}

/// Just the file's version, read before the rest.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// A kept review as the file holds it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    head: String,
    base: String,
    base_tip: String,
    read: Option<u64>,
    another_round: bool,
    waive: Vec<String>,
    file: Vec<String>,
    passed: bool,
    verdict: String,
    parts: Vec<String>,
}

impl From<&Unposted> for Saved {
    fn from(unposted: &Unposted) -> Self {
        let ids = |ids: &[FindingId]| ids.iter().map(ToString::to_string).collect();
        let (ticked, written) = (unposted.ticked(), unposted.written());
        Self {
            version: VERSION,
            head: unposted.head().as_str().to_owned(),
            base: unposted.base().name().to_owned(),
            base_tip: unposted.base().tip().as_str().to_owned(),
            read: unposted.read(),
            another_round: ticked.another_round(),
            waive: ids(ticked.waive()),
            file: ids(ticked.file()),
            passed: written.status() == Status::Success,
            verdict: written.verdict().to_owned(),
            parts: written.parts().to_vec(),
        }
    }
}

impl TryFrom<Saved> for Unposted {
    type Error = ReadError;

    fn try_from(saved: Saved) -> Result<Self, ReadError> {
        let commit = |text: &str| Oid::parse(text).map_err(ReadError::Commit);
        let ids = |texts: &[String]| {
            texts
                .iter()
                .map(|text| FindingId::parse(text))
                .collect::<Result<Vec<_>, _>>()
                .map_err(ReadError::Finding)
        };
        let status = if saved.passed {
            Status::Success
        } else {
            Status::Failure
        };
        Ok(Self::new(
            commit(&saved.head)?,
            Base::new(saved.base, commit(&saved.base_tip)?),
            saved.read,
            Decisions::new(saved.another_round, ids(&saved.waive)?, ids(&saved.file)?),
            Written::new(status, saved.verdict, saved.parts),
        ))
    }
}
