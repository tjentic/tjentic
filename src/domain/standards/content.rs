//! One file of a commit, as the skills that apply to it are checked against.

use super::step::Written;
use crate::domain::forge::Oid;

/// What a change leaves of one file: the change to it, and Git's ID of the bytes it has after, so
/// that the same file with other bytes is another content.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Content {
    written: Written,
    blob: Oid,
}

impl Content {
    /// The file that `written` changes, whose bytes after it Git names `blob`.
    pub fn new(written: Written, blob: Oid) -> Self {
        Self { written, blob }
    }

    /// Its path from the repository's root, with `/` between its folders.
    pub fn path(&self) -> &str {
        self.written.path()
    }

    /// The change to it.
    pub fn written(&self) -> &Written {
        &self.written
    }

    /// Git's ID of its bytes.
    pub fn blob(&self) -> &Oid {
        &self.blob
    }
}
