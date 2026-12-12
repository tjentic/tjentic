//! Each plugin revision's tree on disk, at `<plugin>/<commit>/` in one folder or wherever a
//! client installed it, and the skills read from it: its conventions and task skills, which a
//! review applies, and its always-on skills, whose text every session starts with.

/// The copies of pinned revisions the runtime writes, and what each holds.
pub mod copies;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use serde::Deserialize;
use thiserror::Error;
use walkdir::WalkDir;

use crate::domain::{
    plugin::Revision,
    standards::{Convention, ConventionNameError, TagName},
};

/// The folder holding each revision's tree, at `<plugin>/<commit>/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folder(PathBuf);

/// Why a revision's conventions cannot be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// No tree of the revision is on disk.
    #[error("{revision} is not on disk: there is no folder {}", .path.display())]
    Missing {
        /// The revision.
        revision: Revision,
        /// Where its tree belongs.
        path: PathBuf,
    },
    /// A folder or file of the tree cannot be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The folder or file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A skill's file, or its folder's name, is not UTF-8.
    #[error("{} is not UTF-8", .path.display())]
    NotUtf8 {
        /// The file or folder.
        path: PathBuf,
    },
    /// A skill's folder has a name its tag can't hold.
    #[error("cannot name a convention after {}", .path.display())]
    Name {
        /// The folder.
        path: PathBuf,
        /// Why.
        #[source]
        source: ConventionNameError,
    },
    /// A skill's frontmatter is not YAML a mapping can be read from.
    #[error("cannot read the frontmatter of {}", .path.display())]
    Frontmatter {
        /// The skill's file.
        path: PathBuf,
        /// Why.
        #[source]
        source: Box<serde_saphyr::Error>,
    },
    /// A skill's `metadata.always-on` is neither true nor false.
    #[error(
        "{}: metadata.always-on is {value}, and it takes true or false",
        .path.display()
    )]
    AlwaysOn {
        /// The skill's file.
        path: PathBuf,
        /// The value it holds.
        value: String,
    },
    /// A client's install of a plugin is gone from where the client recorded it.
    #[error("{plugin}'s install is not on disk: there is no folder {}", .path.display())]
    Uninstalled {
        /// The plugin.
        plugin: TagName,
        /// Where the client recorded it.
        path: PathBuf,
    },
}

#[ext(ErrorExt)]
impl io::Error {
    /// Nothing is at the path: it is missing, or a file stands where a folder above it belongs.
    fn is_absent(&self) -> bool {
        matches!(
            self.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    }
}

/// A skill's `SKILL.md`: frontmatter for the clients, then the text a session sees.
struct Skill(String);

/// A skill's frontmatter, as far as TJ reads it.
#[derive(Deserialize)]
struct Frontmatter {
    metadata: Option<Metadata>,
}

/// The key, under a skill's `metadata`, that makes every session start with its text.
const ALWAYS_ON: &str = "always-on";

/// The frontmatter's `metadata` map, which both clients leave to its authors.
#[derive(Deserialize)]
struct Metadata {
    #[serde(rename = "always-on")]
    always_on: Option<Flag>,
}

/// A yes or no as YAML may write it: a boolean, or the string the Agent Skills specification
/// keeps metadata values as.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Boolean(bool),
    Text(String),
}

impl Skill {
    /// The frontmatter and the text after it, which neither client shows the model. Frontmatter
    /// opens with a first line of `---` and closes at the next such line; a file without a
    /// closing line has none.
    fn parts(&self) -> (Option<&str>, &str) {
        if let Some(rest) = self.0.strip_prefix("---\n") {
            let mut end = 0;
            for line in rest.split_inclusive('\n') {
                if line.strip_suffix('\n').unwrap_or(line) == "---" {
                    return (Some(&rest[..end]), &rest[end + line.len()..]);
                }
                end += line.len();
            }
        }
        (None, &self.0)
    }

    /// The text after the frontmatter.
    fn text(&self) -> &str {
        self.parts().1
    }

    /// Whether its frontmatter sets `metadata.always-on` to true. `file` names it in an error.
    /// Frontmatter that isn't YAML, as a description with an unquoted `: ` makes, which the
    /// clients read anyway, is refused only when it mentions `always-on`: otherwise it can't
    /// mark the skill.
    fn always_on(&self, file: &Path) -> Result<bool, ReadError> {
        let Some(frontmatter) = self.parts().0.filter(|yaml| yaml.contains(ALWAYS_ON)) else {
            return Ok(false);
        };
        let read: Frontmatter =
            serde_saphyr::from_str(frontmatter).map_err(|source| ReadError::Frontmatter {
                path: file.to_owned(),
                source: Box::new(source),
            })?;
        match read.metadata.and_then(|metadata| metadata.always_on) {
            None | Some(Flag::Boolean(false)) => Ok(false),
            Some(Flag::Boolean(true)) => Ok(true),
            Some(Flag::Text(text)) => match text.as_str() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(ReadError::AlwaysOn {
                    path: file.to_owned(),
                    value: format!("{text:?}"),
                }),
            },
        }
    }
}

impl Folder {
    /// The trees under `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_path_buf())
    }

    /// The conventions of `revision`, read from its tree at `<plugin>/<commit>/`, as
    /// [`Tree::conventions`] reads them.
    pub fn conventions(&self, revision: &Revision) -> Result<Vec<Convention>, ReadError> {
        let path = self
            .0
            .join(revision.plugin().as_str())
            .join(revision.pin().commit().as_str());
        Tree::new(revision.clone(), &path).conventions()
    }
}

/// One revision's tree, wherever it is on disk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tree {
    revision: Revision,
    path: PathBuf,
}

/// The tree holds no one task skill of the name.
#[derive(Debug, Error)]
pub enum TaskError {
    /// The tree can't be read.
    #[error("cannot read {revision}")]
    Read {
        /// The revision.
        revision: Revision,
        /// Why, boxed because a Windows path makes it large.
        #[source]
        source: Box<ReadError>,
    },
    /// The tree holds no skill of the name, or more than one.
    #[error("{revision} holds {found} skills named {name}, not exactly one")]
    Count {
        /// The revision.
        revision: Revision,
        /// The skill's name.
        name: String,
        /// How many it holds.
        found: usize,
    },
}

impl Tree {
    /// `revision`'s files at `path`.
    pub fn new(revision: Revision, path: &Path) -> Self {
        Self {
            revision,
            path: path.to_path_buf(),
        }
    }

    /// The revision it holds.
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// The folder it was named at.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The tree's folder, or why it isn't there.
    fn folder(&self) -> Result<&Path, ReadError> {
        if self.path.is_dir() {
            Ok(&self.path)
        } else {
            Err(ReadError::Missing {
                revision: self.revision.clone(),
                path: self.path.clone(),
            })
        }
    }

    /// The conventions, as [`PathExt::conventions_of`] reads them.
    pub fn conventions(&self) -> Result<Vec<Convention>, ReadError> {
        self.folder()?
            .conventions_of(&TagName::from(self.revision.plugin().clone()))
    }

    /// The always-on skills, as [`PathExt::always_on_of`] reads them.
    pub fn always_on(&self) -> Result<Vec<Convention>, ReadError> {
        self.folder()?
            .always_on_of(&TagName::from(self.revision.plugin().clone()))
    }

    /// The text of the skill `name`, which must be `skills/<group>/<name>/SKILL.md` in exactly
    /// one group, such as `skills/tasks/review/`.
    pub fn task(&self, name: &str) -> Result<String, TaskError> {
        let unread = |source| TaskError::Read {
            revision: self.revision.clone(),
            source: Box::new(source),
        };
        let skills = self.folder().map_err(unread)?.join("skills");
        let groups = match fs::read_dir(&skills) {
            Ok(groups) => groups,
            Err(error) if error.is_absent() => {
                return Err(TaskError::Count {
                    revision: self.revision.clone(),
                    name: name.to_owned(),
                    found: 0,
                });
            }
            Err(source) => {
                return Err(unread(ReadError::Read {
                    path: skills,
                    source,
                }));
            }
        };
        let mut found = Vec::new();
        for group in groups {
            let group = group
                .map_err(|source| {
                    unread(ReadError::Read {
                        path: skills.clone(),
                        source,
                    })
                })?
                .path();
            if let Some(skill) = Skill::read(&group.join(name).join("SKILL.md")).map_err(unread)? {
                found.push(skill.text().to_owned());
            }
        }
        match <[String; 1]>::try_from(found) {
            Ok([text]) => Ok(text),
            Err(found) => Err(TaskError::Count {
                revision: self.revision.clone(),
                name: name.to_owned(),
                found: found.len(),
            }),
        }
    }
}

/// A plugin's files where a client installed it from a marketplace TJ doesn't pin, as Claude
/// keeps a plugin of the clone's personal layer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Install {
    plugin: TagName,
    path: PathBuf,
}

impl Install {
    /// `plugin`'s files at `path`, where its client recorded them.
    pub fn new(plugin: TagName, path: &Path) -> Self {
        Self {
            plugin,
            path: path.to_path_buf(),
        }
    }

    /// The always-on skills, as [`PathExt::always_on_of`] reads them.
    pub fn always_on(&self) -> Result<Vec<Convention>, ReadError> {
        if !self.path.is_dir() {
            return Err(ReadError::Uninstalled {
                plugin: self.plugin.clone(),
                path: self.path.clone(),
            });
        }
        self.path.always_on_of(&self.plugin)
    }
}

#[ext(PathExt)]
impl Path {
    /// The conventions of `plugin`'s tree here: one for each `skills/conventions/<name>/SKILL.md`,
    /// in no order. Nothing else is read: not its tasks, nothing outside `skills/` and nothing
    /// deeper, where Claude finds no skill. An entry without a `SKILL.md` isn't a convention, and
    /// a tree without `skills/conventions/` has none.
    fn conventions_of(&self, plugin: &TagName) -> Result<Vec<Convention>, ReadError> {
        let folder = self.join("skills").join("conventions");
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.is_absent() => return Ok(Vec::new()),
            Err(source) => {
                return Err(ReadError::Read {
                    path: folder,
                    source,
                });
            }
        };
        let mut conventions = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| ReadError::Read {
                path: folder.clone(),
                source,
            })?;
            let Some(skill) = Skill::read(&entry.path().join("SKILL.md"))? else {
                continue;
            };
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ReadError::NotUtf8 { path: entry.path() })?;
            let convention = Convention::new(plugin.clone(), name, skill.text().to_owned())
                .map_err(|source| ReadError::Name {
                    path: entry.path(),
                    source,
                })?;
            conventions.push(convention);
        }
        Ok(conventions)
    }

    /// The skills of `plugin`'s tree here whose frontmatter sets `metadata.always-on`, each
    /// named by its folder, in no order. A skill is a folder under `skills/`, at any depth, that
    /// holds a `SKILL.md`; the folders inside a skill are its own files, not skills. A tree
    /// without `skills/` has none.
    fn always_on_of(&self, plugin: &TagName) -> Result<Vec<Convention>, ReadError> {
        let root = self.join("skills");
        if !root.is_dir() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        let mut walk = WalkDir::new(&root).min_depth(1).into_iter();
        while let Some(entry) = walk.next() {
            let entry = entry.map_err(|error| ReadError::Read {
                path: error.path().unwrap_or(&root).to_owned(),
                source: error.into(),
            })?;
            if !entry.file_type().is_dir() {
                continue;
            }
            let file = entry.path().join("SKILL.md");
            let Some(skill) = Skill::read(&file)? else {
                continue;
            };
            walk.skip_current_dir();
            if !skill.always_on(&file)? {
                continue;
            }
            let name = entry
                .file_name()
                .to_str()
                .ok_or_else(|| ReadError::NotUtf8 {
                    path: entry.path().to_owned(),
                })?
                .to_owned();
            let convention = Convention::new(plugin.clone(), name, skill.text().to_owned())
                .map_err(|source| ReadError::Name {
                    path: entry.path().to_owned(),
                    source,
                })?;
            found.push(convention);
        }
        Ok(found)
    }
}

impl Skill {
    /// The `SKILL.md` at `file`, or `None` when there is no file.
    fn read(file: &Path) -> Result<Option<Self>, ReadError> {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.is_absent() => return Ok(None),
            Err(source) => {
                return Err(ReadError::Read {
                    path: file.to_owned(),
                    source,
                });
            }
        };
        let text = String::from_utf8(bytes).map_err(|_| ReadError::NotUtf8 {
            path: file.to_owned(),
        })?;
        // A checkout may add carriage returns the published file lacks, as one Git makes on
        // Windows does.
        Ok(Some(Self(text.replace("\r\n", "\n"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(file: &str) -> String {
        Skill(file.to_owned()).text().to_owned()
    }

    #[test]
    fn the_frontmatter_is_left_out() {
        assert_eq!(
            text("---\nname: naming\ndescription: Use when.\n---\n\n# Naming\n"),
            "\n# Naming\n"
        );
    }

    #[test]
    fn text_without_frontmatter_is_kept_whole() {
        for file in [
            "# Naming\n---\nA rule.\n",
            "---\nname: naming\n# Naming, with no closing line\n",
            "--- \nname: naming\n---\n",
        ] {
            assert_eq!(text(file), file);
        }
    }

    #[test]
    fn frontmatter_closes_at_a_line_of_exactly_three_dashes() {
        for (file, after) in [
            ("---\nname: naming\n--- \n---\nA rule.", "A rule."),
            ("---\n---", ""),
        ] {
            assert_eq!(text(file), after, "{file:?}");
        }
    }

    /// A plugin `notes` installed in a new folder with `skills`, each `(path, bytes)` under
    /// `skills/`.
    fn installed(skills: &[(&str, &[u8])]) -> (tempfile::TempDir, Install) {
        let folder = tempfile::tempdir().unwrap();
        for (relative, bytes) in skills {
            let path = folder.path().join("skills").join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let install = Install::new(TagName::parse("notes").unwrap(), folder.path());
        (folder, install)
    }

    fn convention(name: &str, text: &str) -> Convention {
        Convention::new(
            TagName::parse("notes").unwrap(),
            name.to_owned(),
            text.to_owned(),
        )
        .unwrap()
    }

    /// A skill file that `metadata.always-on` marks, with `text` after its frontmatter.
    const ON: &[u8] = b"---\nname: pace\nmetadata:\n  always-on: true\n---\nP";

    #[test]
    fn an_install_s_always_on_skills_are_those_its_frontmatter_marks_at_any_depth() {
        let (_folder, install) = installed(&[
            ("pace/SKILL.md", ON),
            (
                "conventions/voice/SKILL.md",
                b"---\nmetadata:\n  always-on: \"true\"\n---\nV",
            ),
            ("conventions/naming/SKILL.md", b"---\nname: naming\n---\nN"),
            (
                "tasks/quiz/SKILL.md",
                b"---\nmetadata:\n  always-on: false\n---\nQ",
            ),
            ("tasks/review/SKILL.md", b"No frontmatter.\n"),
            // Not YAML, which the clients read anyway, and it marks nothing.
            (
                "tasks/colon/SKILL.md",
                b"---\ndescription: Use when: pacing\n---\nC",
            ),
            // A skill's own files hold no skill.
            ("pace/examples/inner/SKILL.md", ON),
            ("conventions/README.md", b"a file, not a folder"),
        ]);

        let mut found = install.always_on().unwrap();
        found.sort_by_key(|convention| format!("{convention:?}"));

        assert_eq!(found, [convention("pace", "P"), convention("voice", "V")]);
    }

    #[test]
    fn a_crlf_checkout_of_a_skill_reads_as_published() {
        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\r\nmetadata:\r\n  always-on: true\r\n---\r\nOne\r\nTwo\r\n",
        )]);

        assert_eq!(
            install.always_on().unwrap(),
            [convention("pace", "One\nTwo\n")]
        );
    }

    #[test]
    fn an_install_without_skills_has_none_always_on() {
        let (folder, install) = installed(&[]);
        fs::write(folder.path().join("README.md"), "no skills").unwrap();

        assert_eq!(install.always_on().unwrap(), []);
    }

    #[test]
    fn a_skill_that_can_t_be_read_or_named_is_refused() {
        let (_folder, install) = installed(&[("pace/SKILL.md", b"\xff")]);
        assert!(matches!(
            install.always_on(),
            Err(ReadError::NotUtf8 { path }) if path.ends_with("pace/SKILL.md")
        ));

        let (_folder, install) = installed(&[("bad name/SKILL.md", ON)]);
        assert!(matches!(
            install.always_on(),
            Err(ReadError::Name { path, .. }) if path.ends_with("bad name")
        ));
    }

    #[test]
    fn unreadable_frontmatter_that_mentions_always_on_or_an_always_on_that_isn_t_a_yes_or_no_is_refused()
     {
        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\nname: [pace\nmetadata:\n  always-on: true\n---\nP",
        )]);
        assert!(matches!(
            install.always_on(),
            Err(ReadError::Frontmatter { path, .. }) if path.ends_with("pace/SKILL.md")
        ));

        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\nmetadata:\n  always-on: yes please\n---\nP",
        )]);
        let refused = install.always_on().unwrap_err();
        assert!(
            matches!(&refused, ReadError::AlwaysOn { path, .. } if path.ends_with("pace/SKILL.md")),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("\"yes please\""), "{refused}");
    }

    #[test]
    fn an_install_gone_from_disk_is_refused() {
        let (folder, install) = installed(&[]);
        drop(folder);

        assert!(matches!(
            install.always_on(),
            Err(ReadError::Uninstalled { .. })
        ));
    }
}
