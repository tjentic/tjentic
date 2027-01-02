//! One file of a commit, as the skills that apply to it are checked against.

use crate::domain::forge::Oid;

/// A file's path from the repository's root, with `/` between its folders, and Git's ID of its
/// bytes, so that the same file with other bytes is another content.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Content {
    path: String,
    blob: Oid,
}

impl Content {
    /// The file at `path`, whose bytes Git names `blob`.
    pub fn new(path: String, blob: Oid) -> Self {
        Self { path, blob }
    }

    /// Its path from the repository's root.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Git's ID of its bytes.
    pub fn blob(&self) -> &Oid {
        &self.blob
    }
}
