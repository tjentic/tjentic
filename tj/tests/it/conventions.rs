//! Conventions read from plugin revisions' trees on disk.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use tj_listener::{
    domain::{
        plugin::{Name, Pin, Revision},
        standards::{Convention, Conventions},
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

/// `relative`, given with `/`, under `folder`, with the platform's separators.
fn join(folder: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(folder.to_path_buf(), |path, part| path.join(part))
}

/// The text put in front of the model for `revisions`.
fn text(revisions: impl IntoIterator<Item = (Revision, Vec<Convention>)>) -> String {
    Conventions::new(revisions).unwrap().to_string()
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

    /// A path in the publisher's tree, given with `/`, as TJ names it.
    fn path(&self, relative: &str) -> PathBuf {
        join(&self.tree(), relative)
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
            .map(|conventions| text([(publisher(), conventions)]))
    }
}

#[test]
fn a_revisions_conventions_are_its_convention_files_in_name_order() {
    let conventions = Folder::new(&fixtures().join("revisions"))
        .conventions(&publisher())
        .unwrap();

    let expected = fs::read_to_string(fixtures().join("expected-conventions.md")).unwrap();
    assert_eq!(text([(publisher(), conventions)]), expected);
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

#[test]
fn a_convention_with_no_text_is_refused_as_empty() {
    for bytes in [
        &b"---\nname: naming\ndescription: Use when.\n---\n \n\t\n"[..],
        b"",
    ] {
        let trees = Trees::new();
        let file = trees.put("skills/conventions/naming/SKILL.md", bytes);

        let error = trees.text().unwrap_err();

        assert!(
            matches!(&error, ReadError::Empty { path } if *path == file),
            "{bytes:?}: {error:?}"
        );
        assert!(
            error.to_string().contains(&file.display().to_string()),
            "{error}"
        );
    }
}

#[test]
fn a_nul_byte_after_the_frontmatter_is_refused() {
    let trees = Trees::new();
    let file = trees.put("skills/conventions/naming/SKILL.md", b"# Naming\n\0\n");

    let error = trees.text().unwrap_err();

    assert!(
        matches!(&error, ReadError::NulByte { path } if *path == file),
        "{error:?}"
    );
    assert!(
        error.to_string().contains(&file.display().to_string()),
        "{error}"
    );
}

#[test]
fn a_nul_byte_in_the_frontmatter_is_left_out_with_it() {
    let trees = Trees::new();
    trees.put(
        "skills/conventions/naming/SKILL.md",
        b"---\nname: na\0ming\n---\nName it.\n",
    );

    assert_eq!(
        trees.text().unwrap(),
        "<convention name=\"publisher:naming\">\nName it.\n</convention>\n"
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
fn a_link_a_convention_would_be_read_through_is_refused_naming_it() {
    use std::os::unix::fs::symlink;

    let skill = format!("publisher/{SHA}/skills/conventions/naming/SKILL.md");
    for linked in [
        "publisher".to_owned(),
        format!("publisher/{SHA}"),
        format!("publisher/{SHA}/skills"),
        format!("publisher/{SHA}/skills/conventions"),
        format!("publisher/{SHA}/skills/conventions/naming"),
        skill.clone(),
    ] {
        let trees = Trees::new();
        // What the link leads to holds a convention, so following it would read one.
        let outside = trees.folder.path().join("outside");
        let file = join(&outside, &skill[linked.len()..]);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "A file outside the tree.").unwrap();
        let link = join(trees.folder.path(), &linked);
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
fn a_skill_file_that_is_a_broken_link_is_refused() {
    let trees = Trees::new();
    let file = trees.path("skills/conventions/naming/SKILL.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(trees.path("gone"), &file).unwrap();

    let error = trees.text().unwrap_err();

    assert!(
        matches!(&error, ReadError::Linked { path } if *path == file),
        "{error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_the_conventions_folder_to_something_else_is_passed_over() {
    use std::os::unix::fs::symlink;

    let trees = Trees::new();
    trees.put("skills/conventions/naming/SKILL.md", b"Name it.");
    let readme = trees.put("README.md", b"Not a convention.");
    symlink(&readme, trees.path("skills/conventions/README.md")).unwrap();
    let notes = trees.put("notes/drafts.md", b"No skill file.");
    symlink(
        notes.parent().unwrap(),
        trees.path("skills/conventions/notes"),
    )
    .unwrap();
    symlink(trees.path("gone"), trees.path("skills/conventions/gone")).unwrap();

    assert_eq!(
        trees.text().unwrap(),
        "<convention name=\"publisher:naming\">\nName it.\n</convention>\n"
    );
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
        text([(publisher(), conventions)]),
        "<convention name=\"publisher:naming\">\nName it.\n</convention>\n"
    );
}
