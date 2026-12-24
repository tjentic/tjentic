use std::path::Path;

use super::Repository;

/// The repositories on this machine.
pub trait Repositories {
    /// The repository that holds `path`, whether or not the path exists, or `None` when none
    /// does or it can't be told.
    fn holding(&mut self, path: &Path) -> Option<Repository>;
}
