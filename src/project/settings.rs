//! A repository's `.tjentic/config.toml`, read where a branch can't change what it is held to.

use std::{io, string::FromUtf8Error};

use thiserror::Error;

use crate::{
    config::StrExt as _,
    domain::forge::Oid,
    worktree::{DefaultBranchError, FileError, Worktree},
};

use super::review::FILE;

/// The file's text, empty where the repository has none.
pub(crate) struct File {
    text: String,
    at: String,
}

/// The file can't be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The main branch can't be found.
    #[error("cannot find the repository's main branch to read {FILE}")]
    DefaultBranch(#[source] DefaultBranchError),
    /// The file can't be read at the commit.
    #[error("cannot read {FILE} at {at}")]
    Read {
        /// The branch or commit it was read at.
        at: String,
        /// Why.
        #[source]
        source: FileError,
    },
    /// The checkout's file can't be read, before the repository has a main branch.
    #[error("cannot read {FILE} in the checkout")]
    Checkout(#[source] io::Error),
    /// The file isn't text.
    #[error("{FILE} at {at} is not UTF-8 text")]
    Encoding {
        /// The branch or commit it was read at.
        at: String,
        /// Why.
        #[source]
        source: FromUtf8Error,
    },
}

impl File {
    /// The file on the main branch of `worktree`'s repository, or in the checkout before the
    /// repository has one.
    pub(crate) fn on_main(worktree: &Worktree) -> Result<Self, ReadError> {
        if let Some(branch) = worktree
            .default_branch()
            .map_err(ReadError::DefaultBranch)?
        {
            return Self::at(worktree, branch.commit(), branch.name());
        }
        let text = match std::fs::read_to_string(worktree.root().join(FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(ReadError::Checkout(error)),
        };
        Ok(Self {
            text,
            at: "the checkout".to_owned(),
        })
    }

    /// The file at `commit`, named `name` in messages.
    pub(crate) fn at(worktree: &Worktree, commit: &Oid, name: &str) -> Result<Self, ReadError> {
        let bytes = worktree
            .file_at(commit, FILE)
            .map_err(|source| ReadError::Read {
                at: name.to_owned(),
                source,
            })?
            .unwrap_or_default();
        let text = String::from_utf8(bytes).map_err(|source| ReadError::Encoding {
            at: name.to_owned(),
            source,
        })?;
        Ok(Self {
            text,
            at: name.to_owned(),
        })
    }

    /// Its text, without a leading byte-order mark.
    pub(crate) fn text(&self) -> &str {
        self.text.without_byte_order_mark()
    }

    /// The branch or commit it was read at, as messages name it.
    pub(crate) fn place(&self) -> &str {
        &self.at
    }
}
