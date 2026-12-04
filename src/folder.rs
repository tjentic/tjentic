use std::{fs::DirBuilder, io, path::Path};

use easy_ext::ext;

/// Folders TJ creates for its user alone.
#[ext(PathExt)]
pub(crate) impl Path {
    /// Create this folder and any missing parents, on Unix readable only by their owner, since
    /// TJ's state holds sessions, messages and reports. An existing folder keeps its mode.
    fn create_private(&self) -> io::Result<()> {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(self)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::PathExt;

    #[test]
    fn a_new_folder_and_its_new_parents_are_its_owners_alone() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("state").join("tjentic");
        folder.create_private().unwrap();
        for path in [folder.as_path(), folder.parent().unwrap()] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", path.display());
        }
        folder.create_private().unwrap();
    }
}
