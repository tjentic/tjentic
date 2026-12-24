//! Whether a work item's design is on the repository's main branch, where only an accepted
//! design is, so a design still in a pull request can't be recorded.

use thiserror::Error;

use crate::{
    domain::item::description::Design,
    worktree::{DefaultBranchError, FileError, Worktree},
};

/// A design can't be recorded.
#[derive(Debug, Error)]
pub enum CommittedError {
    /// The main branch can't be found.
    #[error("cannot find the repository's main branch to look for {0}")]
    DefaultBranch(String, #[source] DefaultBranchError),
    /// Git couldn't say whether the file is there.
    #[error("cannot read {path} on {branch}")]
    Read {
        /// The design's path.
        path: String,
        /// The main branch.
        branch: String,
        /// Why.
        #[source]
        source: FileError,
    },
    /// The file isn't on the main branch.
    #[error("{path} is not on {branch}: a work item records a design once its pull request merges")]
    Missing {
        /// The design's path.
        path: String,
        /// The main branch.
        branch: String,
    },
}

/// Refuse `design` unless it names a file on `worktree`'s main branch, or in the checkout before
/// the repository has one.
pub fn committed(worktree: &Worktree, design: &Design) -> Result<(), CommittedError> {
    let path = design.as_str();
    let Some(branch) = worktree
        .default_branch()
        .map_err(|source| CommittedError::DefaultBranch(path.to_owned(), source))?
    else {
        return if worktree.root().join(path).is_file() {
            Ok(())
        } else {
            Err(CommittedError::Missing {
                path: path.to_owned(),
                branch: "the checkout".to_owned(),
            })
        };
    };
    match worktree.file_at(branch.commit(), path) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(CommittedError::Missing {
            path: path.to_owned(),
            branch: branch.name().to_owned(),
        }),
        Err(source) => Err(CommittedError::Read {
            path: path.to_owned(),
            branch: branch.name().to_owned(),
            source,
        }),
    }
}
