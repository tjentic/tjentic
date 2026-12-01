//! Conventions read from plugin revisions' trees on disk.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use tj_listener::{
    domain::{
        plugin::{Name, Pin, Revision},
        standards::Conventions,
    },
    revisions::{Folder, ReadError},
};

use super::SHA;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("it")
        .join("fixtures")
}

/// The fixture plugin at the commit its tree is under.
fn publisher() -> Revision {
    Revision::new(Name::parse("publisher").unwrap(), Pin::parse(SHA).unwrap())
}

/// A scratch folder of trees, for the revision `publisher()`.
struct Trees {
    folder: TempDir,
}

impl Trees {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    /// The publisher's tree.
    fn tree(&self) -> PathBuf {
        self.folder.path().join("publisher").join(SHA)
    }

    /// A path in the publisher's tree, given with `/`, with the platform's separators, as TJ
    /// names it.
    fn path(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .fold(self.tree(), |path, part| path.join(part))
    }

    /// Write a file of the publisher's tree, creating the folders above it.
    fn put(&self, file: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    /// The publisher's conventions, as the text put in front of the model.
    fn text(&self) -> Result<String, ReadError> {
        Folder::new(self.folder.path())
            .conventions(&publisher())
            .map(|conventions| Conventions::new(conventions).to_string())
    }
}

#[test]
fn a_revisions_conventions_are_its_convention_files_in_name_order() {
    let conventions = Folder::new(&fixtures().join("revisions"))
        .conventions(&publisher())
        .unwrap();

    let expected = fs::read_to_string(fixtures().join("expected-conventions.md")).unwrap();
    assert_eq!(Conventions::new(conventions).to_string(), expected);
}

#[test]
fn a_revision_without_a_conventions_folder_has_none() {
    let trees = Trees::new();
    trees.put("skills/tasks/release/SKILL.md", b"Not a convention.");

    assert_eq!(trees.text().unwrap(), "");
}

#[test]
fn only_a_folder_with_a_skill_file_is_a_convention() {
    let trees = Trees::new();
    trees.put("skills/conventions/naming/SKILL.md", b"Name it.");
    trees.put("skills/conventions/README.md", b"A stray file.");
    trees.put("skills/conventions/drafts/notes.md", b"No skill file.");
    trees.put("skills/conventions/errors/carriers/SKILL.md", b"Too deep.");

    assert_eq!(
        trees.text().unwrap(),
        "<convention name=\"publisher:naming\">\nName it.\n</convention>\n"
    );
}

#[test]
fn an_unreadable_convention_is_refused_by_name() {
    let trees = Trees::new();
    let file = trees.path("skills/conventions/naming/SKILL.md");
    fs::create_dir_all(&file).unwrap();

    let error = trees.text().unwrap_err();

    assert!(
        matches!(&error, ReadError::Read { path, .. } if *path == file),
        "{error:?}"
    );
    assert!(
        error.to_string().contains(&file.display().to_string()),
        "{error}"
    );
}

#[test]
fn a_revision_not_on_disk_is_refused_naming_it_and_its_folder() {
    let empty = Trees::new();
    let plugin_file = Trees::new();
    fs::write(plugin_file.folder.path().join("publisher"), "Not a folder.").unwrap();
    let tree_file = Trees::new();
    fs::create_dir(tree_file.folder.path().join("publisher")).unwrap();
    fs::write(tree_file.tree(), "Not a folder.").unwrap();
    for trees in [empty, plugin_file, tree_file] {
        let error = trees.text().unwrap_err();

        assert!(
            matches!(&error, ReadError::Missing { revision, path }
                if *revision == publisher() && *path == trees.tree()),
            "{error:?}"
        );
        let message = error.to_string();
        for part in ["publisher", SHA, &trees.tree().display().to_string()] {
            assert!(message.contains(part), "{part}: {message}");
        }
    }
}

#[test]
fn a_convention_that_is_not_utf8_is_refused_by_name() {
    let trees = Trees::new();
    let file = trees.put("skills/conventions/naming/SKILL.md", b"caf\xe9");

    let error = trees.text().unwrap_err();

    assert!(
        matches!(&error, ReadError::NotUtf8 { path } if *path == file),
        "{error:?}"
    );
    assert!(
        error.to_string().contains(&file.display().to_string()),
        "{error}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_convention_folder_whose_name_is_not_utf8_is_refused_by_name() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let trees = Trees::new();
    let folder = trees
        .path("skills/conventions")
        .join(OsStr::from_bytes(b"caf\xe9"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"), "Name it.").unwrap();

    let error = trees.text().unwrap_err();

    assert!(
        matches!(&error, ReadError::NotUtf8 { path } if *path == folder),
        "{error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_inside_the_tree_is_refused_naming_it() {
    use std::os::unix::fs::symlink;

    const SKILL: &str = "skills/conventions/naming/SKILL.md";
    for linked in [
        "skills",
        "skills/conventions",
        "skills/conventions/naming",
        SKILL,
    ] {
        let trees = Trees::new();
        // What the link leads to holds a convention, so following it would read one.
        let outside = trees.folder.path().join("outside");
        let file = SKILL[linked.len()..]
            .split('/')
            .filter(|part| !part.is_empty())
            .fold(outside.clone(), |path, part| path.join(part));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "A file outside the tree.").unwrap();
        let link = trees.path(linked);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();

        let error = trees.text().unwrap_err();

        assert!(
            matches!(&error, ReadError::Linked { path } if *path == link),
            "{linked}: {error:?}"
        );
        assert!(
            error.to_string().contains(&link.display().to_string()),
            "{error}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_folder_of_trees_reached_through_a_link_is_read() {
    let trees = Trees::new();
    trees.put("skills/conventions/naming/SKILL.md", b"Name it.");
    let link = tempfile::tempdir().unwrap();
    let linked = link.path().join("trees");
    std::os::unix::fs::symlink(trees.folder.path(), &linked).unwrap();

    let conventions = Folder::new(&linked).conventions(&publisher()).unwrap();

    assert_eq!(
        Conventions::new(conventions).to_string(),
        "<convention name=\"publisher:naming\">\nName it.\n</convention>\n"
    );
}
