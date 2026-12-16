//! Each plugin revision's tree on disk, at `<plugin>/<commit>/` in one folder or wherever a
//! client installed it, and the skills read from it: its conventions and task skills, which a
//! review applies, and its always-on skills, whose text every session starts with, and how much of
//! Claude's skill list they take.

/// The copies of pinned revisions the runtime writes, and what each holds.
pub mod copies;
mod tree;

use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsStr,
    fs, io, iter,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use serde::{Deserialize, Deserializer, de::IgnoredAny};
use serde_with::{OneOrMany, serde_as};
use thiserror::Error;

use crate::domain::{
    plugin::Revision,
    standards::{self, SkillNameError, TagName},
};

/// The folder holding each revision's tree, at `<plugin>/<commit>/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folder(PathBuf);

/// Why a plugin's tree, or a skill in it, cannot be read.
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
    #[error("cannot name a skill after {}", .path.display())]
    Name {
        /// The folder.
        path: PathBuf,
        /// Why.
        #[source]
        source: SkillNameError,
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

/// Why a plugin's skills can't be read for a session.
#[derive(Debug, Error)]
pub enum SkillsError {
    /// The tree, or a skill in it, can't be read.
    #[error(transparent)]
    Read(ReadError),
    /// A skill's frontmatter has an `always-on` key and is not YAML a mapping can be read from.
    #[error("cannot read the frontmatter of {}", .path.display())]
    Frontmatter {
        /// The skill's file.
        path: PathBuf,
        /// Why.
        #[source]
        source: Box<serde_saphyr::Error>,
    },
    /// A skill's frontmatter sets `always-on` to something other than true or false, or at its
    /// top level instead of under `metadata`.
    #[error("{}: always-on takes true or false, under metadata", .path.display())]
    AlwaysOn {
        /// The skill's file.
        path: PathBuf,
    },
    /// Two always-on skills of one plugin are in folders of one name, which would name both
    /// alike.
    #[error(
        "{} and {} are both always-on skills named {name}: the plugin's publisher must rename one \
of them",
        .first.display(),
        .second.display()
    )]
    SameName {
        /// The folders' name.
        name: String,
        /// One of the folders.
        first: PathBuf,
        /// The other.
        second: PathBuf,
    },
}

/// A plugin's skills as a session takes them: the text of the always-on ones, and how much of
/// Claude's skill list all of them take.
#[derive(Debug, Default)]
pub struct Skills {
    /// The always-on skills, each named by its folder, in no order.
    pub always_on: Vec<standards::Skill>,
    /// At most how many characters Claude's skill list spends on the skills: an entry each, of
    /// the skill's name and its frontmatter, the most of a description Claude lists.
    pub listing: usize,
}

/// The most of a skill's description Claude lists, by default.
const DESCRIPTION_LIMIT: usize = 1536;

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
    /// Whether it has a description, which Claude lists.
    description: Option<IgnoredAny>,
    metadata: Option<Metadata>,
    /// An `always-on` at the top level instead of under `metadata`, which TJ refuses, since its
    /// author meant a mark.
    #[serde(rename = "always-on", default, deserialize_with = "present")]
    misplaced: Option<IgnoredAny>,
}

/// The key, under a skill's `metadata`, that makes every session start with its text.
const ALWAYS_ON: &str = "always-on";

/// The frontmatter's `metadata` map, which both clients leave to its authors.
#[derive(Deserialize)]
struct Metadata {
    #[serde(rename = "always-on", default, deserialize_with = "present")]
    always_on: Option<Flag>,
}

/// A key's value, `Some` even when it is empty, so that a key written without a value is told
/// apart from one left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

/// A yes or no as YAML may write it: a boolean, or the string the Agent Skills specification
/// keeps metadata values as. Anything else is `Other`, which TJ refuses.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Boolean(bool),
    Text(String),
    Other(IgnoredAny),
}

impl Frontmatter {
    /// Whether it sets `metadata.always-on` to true. `file` names it in an error.
    fn always_on(&self, file: &Path) -> Result<bool, SkillsError> {
        let refused = || SkillsError::AlwaysOn {
            path: file.to_owned(),
        };
        if self.misplaced.is_some() {
            return Err(refused());
        }
        match self
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.always_on.as_ref())
        {
            None | Some(Flag::Boolean(false)) => Ok(false),
            Some(Flag::Boolean(true)) => Ok(true),
            Some(Flag::Text(text)) => match text.as_str() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(refused()),
            },
            Some(Flag::Other(_)) => Err(refused()),
        }
    }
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

    /// Its frontmatter, read as YAML; `None` when it has none. Frontmatter that isn't YAML, as a
    /// description with an unquoted `: ` makes, which the clients read anyway, is `None` too,
    /// unless a line of it opens with an `always-on` key: then it is refused, naming `file`,
    /// since it may mean a mark TJ can't read. The word in a description marks nothing.
    fn frontmatter(&self, file: &Path) -> Result<Option<Frontmatter>, SkillsError> {
        let Some(yaml) = self.parts().0 else {
            return Ok(None);
        };
        match serde_saphyr::from_str(yaml) {
            Ok(frontmatter) => Ok(Some(frontmatter)),
            Err(_) if !Self::has_always_on_key(yaml) => Ok(None),
            Err(source) => Err(SkillsError::Frontmatter {
                path: file.to_owned(),
                source: Box::new(source),
            }),
        }
    }

    /// Whether a line of `yaml` opens, after any indentation, with the key `always-on`, bare or
    /// in quotes, and a colon.
    fn has_always_on_key(yaml: &str) -> bool {
        yaml.lines().any(|line| {
            let key = line.trim_start_matches([' ', '\t']);
            let key = key.strip_prefix(['"', '\'']).unwrap_or(key);
            key.strip_prefix(ALWAYS_ON).is_some_and(|rest| {
                rest.trim_start_matches(['"', '\'', ' ', '\t'])
                    .starts_with(':')
            })
        })
    }

    /// At most how many characters Claude's skill list spends on this skill of `plugin`, in the
    /// folder `name`, with its `frontmatter` as read. A description is at most the frontmatter
    /// that holds it; without one, the text after it is counted too, in case Claude lists that.
    fn listed(&self, plugin: &TagName, name: &str, frontmatter: Option<&Frontmatter>) -> usize {
        let (yaml, text) = self.parts();
        let about = match (yaml, frontmatter.and_then(|read| read.description.as_ref())) {
            (Some(yaml), Some(_)) => yaml.len(),
            (yaml, _) => yaml.map_or(0, str::len) + text.len(),
        };
        // `- <plugin>:<name>: <about>` and its line's end.
        plugin.to_string().len() + name.len() + about.min(DESCRIPTION_LIMIT) + 6
    }
}

impl Folder {
    /// The trees under `folder`.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_path_buf())
    }

    /// The conventions of `revision`, read from its tree at `<plugin>/<commit>/`, as
    /// [`Tree::conventions`] reads them.
    pub fn conventions(&self, revision: &Revision) -> Result<Vec<standards::Skill>, ReadError> {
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
    pub fn conventions(&self) -> Result<Vec<standards::Skill>, ReadError> {
        self.folder()?
            .conventions_of(&TagName::from(self.revision.plugin().clone()))
    }

    /// The skills, as [`PathExt::skills_of`] reads them.
    pub fn skills(&self) -> Result<Skills, SkillsError> {
        self.folder()
            .map_err(SkillsError::Read)?
            .skills_of(&TagName::from(self.revision.plugin().clone()))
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

    /// The skills, as [`PathExt::skills_of`] reads them.
    pub fn skills(&self) -> Result<Skills, SkillsError> {
        if !self.path.is_dir() {
            return Err(SkillsError::Read(ReadError::Uninstalled {
                plugin: self.plugin.clone(),
                path: self.path.clone(),
            }));
        }
        self.path.skills_of(&self.plugin)
    }
}

#[ext(PathExt)]
impl Path {
    /// The conventions of `plugin`'s tree here: one for each `skills/conventions/<name>/SKILL.md`,
    /// in no order. Nothing else is read: not its tasks, nothing outside `skills/` and nothing
    /// deeper, where Claude finds no skill. An entry without a `SKILL.md` isn't a convention, and
    /// a tree without `skills/conventions/` has none.
    fn conventions_of(&self, plugin: &TagName) -> Result<Vec<standards::Skill>, ReadError> {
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
            let convention = standards::Skill::new(plugin.clone(), name, skill.text().to_owned())
                .map_err(|source| ReadError::Name {
                path: entry.path(),
                source,
            })?;
            conventions.push(convention);
        }
        Ok(conventions)
    }

    /// The skills of `plugin`'s tree here, as [`Skills::read`] reads them: one for each folder
    /// directly in `skills/`, or in a folder that the tree's `.claude-plugin/plugin.json` names
    /// under `skills`, such as `skills/conventions/`, as Claude lists them. Nothing deeper is
    /// read, where Claude lists no skill, and a manifest TJ can't read names no folder.
    fn skills_of(&self, plugin: &TagName) -> Result<Skills, SkillsError> {
        let manifest: Manifest = fs::read(self.join(".claude-plugin").join("plugin.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let roots: BTreeSet<PathBuf> = iter::once(self.join("skills"))
            .chain(manifest.skills.iter().map(|folder| self.join(folder)))
            .collect();
        let folders = roots
            .iter()
            .filter_map(|root| fs::read_dir(root).ok())
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path());
        Skills::read(plugin, folders)
    }
}

/// What a plugin's manifest for Claude says of its skills.
#[serde_as]
#[derive(Default, Deserialize)]
struct Manifest {
    /// The folders, besides `skills/`, each holding skills' folders, from the plugin's folder.
    #[serde_as(as = "OneOrMany<_>")]
    #[serde(default)]
    skills: Vec<PathBuf>,
}

impl Skills {
    /// The skills of `plugin` in `folders`, each a skill's folder as a client lists it: the text
    /// of those whose frontmatter sets `metadata.always-on`, each named by its folder, and the
    /// most Claude's skill list spends on them all. A folder without a `SKILL.md` TJ can read
    /// holds no skill, as no client can list one there either. A skill that doesn't mark itself
    /// is read only for its size, so its file needn't be UTF-8.
    pub fn read(
        plugin: &TagName,
        folders: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Self, SkillsError> {
        let mut skills = Self::default();
        let mut named = HashMap::new();
        for folder in folders {
            let file = folder.join("SKILL.md");
            let Ok(bytes) = fs::read(&file) else {
                continue;
            };
            let skill = Skill::new(&String::from_utf8_lossy(&bytes));
            let frontmatter = skill.frontmatter(&file)?;
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            skills.listing += skill.listed(plugin, &name, frontmatter.as_ref());
            let always_on = match &frontmatter {
                Some(read) => read.always_on(&file)?,
                None => false,
            };
            if !always_on {
                continue;
            }
            if std::str::from_utf8(&bytes).is_err() {
                return Err(SkillsError::Read(ReadError::NotUtf8 { path: file }));
            }
            let Some(name) = folder.file_name().and_then(OsStr::to_str) else {
                return Err(SkillsError::Read(ReadError::NotUtf8 { path: folder }));
            };
            if let Some(first) = named.insert(name.to_owned(), folder.clone()) {
                return Err(SkillsError::SameName {
                    name: name.to_owned(),
                    first,
                    second: folder,
                });
            }
            let convention =
                standards::Skill::new(plugin.clone(), name.to_owned(), skill.text().to_owned())
                    .map_err(|source| {
                        SkillsError::Read(ReadError::Name {
                            path: folder.clone(),
                            source,
                        })
                    })?;
            skills.always_on.push(convention);
        }
        Ok(skills)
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
        Ok(Some(Self::new(&text)))
    }

    /// The skill whose file holds `text`. A checkout may add carriage returns the published file
    /// lacks, as one Git makes on Windows does, so they are taken out.
    fn new(text: &str) -> Self {
        Self(text.replace("\r\n", "\n"))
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
    /// `skills/`, and a manifest naming `skills/conventions/` and `skills/tasks/`, as the
    /// publishers' do.
    fn installed(skills: &[(&str, &[u8])]) -> (tempfile::TempDir, Install) {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join(".claude-plugin")).unwrap();
        fs::write(
            folder.path().join(".claude-plugin/plugin.json"),
            r#"{"name": "notes", "skills": ["./skills/conventions/", "./skills/tasks/"]}"#,
        )
        .unwrap();
        for (relative, bytes) in skills {
            let path = folder.path().join("skills").join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let install = Install::new(TagName::parse("notes").unwrap(), folder.path());
        (folder, install)
    }

    fn convention(name: &str, text: &str) -> standards::Skill {
        standards::Skill::new(
            TagName::parse("notes").unwrap(),
            name.to_owned(),
            text.to_owned(),
        )
        .unwrap()
    }

    /// A skill file that `metadata.always-on` marks, with `P` after its frontmatter.
    const ON: &[u8] = b"---\nname: pace\nmetadata:\n  always-on: true\n---\nP";

    fn always_on(install: &Install) -> Vec<standards::Skill> {
        let mut found = install.skills().unwrap().always_on;
        found.sort_by_key(|convention| format!("{convention:?}"));
        found
    }

    #[test]
    fn an_install_s_always_on_skills_are_those_its_frontmatter_marks() {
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
            // Not UTF-8, which only a skill that marks itself must be.
            ("tasks/latin/SKILL.md", b"---\ndescription: caf\xe9\n---\nL"),
            // Deeper than Claude lists a skill.
            ("pace/examples/inner/SKILL.md", ON),
            ("conventions/README.md", b"a file, not a folder"),
        ]);

        assert_eq!(
            always_on(&install),
            [convention("pace", "P"), convention("voice", "V")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_reached_through_a_link_is_read() {
        let (folder, install) = installed(&[]);
        let shared = folder.path().join("shared");
        fs::create_dir_all(shared.join("voice")).unwrap();
        fs::write(shared.join("voice/SKILL.md"), ON).unwrap();
        fs::create_dir_all(folder.path().join("skills")).unwrap();
        std::os::unix::fs::symlink(&shared, folder.path().join("skills/conventions")).unwrap();

        assert_eq!(always_on(&install), [convention("voice", "P")]);
    }

    #[test]
    fn the_listing_counts_every_skill_s_name_and_frontmatter_up_to_claude_s_limit() {
        let long = format!("---\ndescription: {}\n---\nL", "x".repeat(5000));
        let (_folder, install) = installed(&[
            (
                "tasks/quiz/SKILL.md",
                b"---\nname: quiz\ndescription: Quizzes.\n---\nQ",
            ),
            ("tasks/plain/SKILL.md", b"Plain."),
            ("tasks/long/SKILL.md", long.as_bytes()),
        ]);

        // `- notes:<name>: <frontmatter or text>` and a line's end, each.
        let quiz = "notes".len() + "quiz".len() + "name: quiz\ndescription: Quizzes.\n".len() + 6;
        let plain = "notes".len() + "plain".len() + "Plain.".len() + 6;
        let long = "notes".len() + "long".len() + DESCRIPTION_LIMIT + 6;
        assert_eq!(install.skills().unwrap().listing, quiz + plain + long);
    }

    #[test]
    fn a_skill_whose_frontmatter_has_no_description_counts_its_text_too() {
        let text = "y".repeat(400);
        let file = format!("---\nname: quiz\n---\n{text}");
        let (_folder, install) = installed(&[("quiz/SKILL.md", file.as_bytes())]);

        let quiz = "notes".len() + "quiz".len() + "name: quiz\n".len() + text.len() + 6;
        assert_eq!(install.skills().unwrap().listing, quiz);
    }

    #[test]
    fn only_the_folders_claude_lists_hold_skills() {
        let (folder, install) = installed(&[
            ("pace/SKILL.md", ON),
            // Named by the manifest below.
            ("conventions/voice/SKILL.md", ON),
            // In a folder the manifest doesn't name, and deeper than Claude looks.
            ("tasks/quiz/SKILL.md", ON),
            ("conventions/errors/carriers/SKILL.md", ON),
        ]);
        fs::create_dir_all(folder.path().join(".claude-plugin")).unwrap();
        fs::write(
            folder.path().join(".claude-plugin/plugin.json"),
            r#"{"name": "notes", "skills": ["./skills/conventions/"]}"#,
        )
        .unwrap();

        assert_eq!(
            always_on(&install),
            [convention("pace", "P"), convention("voice", "P")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_folder_no_client_can_read_marks_nothing() {
        let (folder, install) = installed(&[("pace/SKILL.md", ON)]);
        let skills = folder.path().join("skills");
        std::os::unix::fs::symlink(folder.path().join("gone"), skills.join("dangling")).unwrap();
        std::os::unix::fs::symlink(&skills, skills.join("loop")).unwrap();

        assert_eq!(always_on(&install), [convention("pace", "P")]);
    }

    #[test]
    fn a_misplaced_always_on_is_found_in_the_parsed_frontmatter() {
        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\ndescription: >\n  Rules for services that are\n  always-on: uptime and alerts.\n---\nP",
        )]);
        assert_eq!(always_on(&install), []);

        for frontmatter in [
            "\"always-on\": true",
            "{\"always-on\": true}",
            "always-on: true\nmetadata:\n  always-on: true",
        ] {
            let file = format!("---\n{frontmatter}\n---\nP");
            let (_folder, install) = installed(&[("pace/SKILL.md", file.as_bytes())]);
            let refused = install.skills();
            assert!(
                matches!(&refused, Err(SkillsError::AlwaysOn { .. })),
                "{frontmatter:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_crlf_checkout_of_a_skill_reads_as_published() {
        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\r\nmetadata:\r\n  always-on: true\r\n---\r\nOne\r\nTwo\r\n",
        )]);

        assert_eq!(always_on(&install), [convention("pace", "One\nTwo\n")]);
    }

    #[test]
    fn an_install_without_skills_has_none() {
        let (folder, install) = installed(&[]);
        fs::write(folder.path().join("README.md"), "no skills").unwrap();

        let skills = install.skills().unwrap();
        assert_eq!((skills.always_on, skills.listing), (vec![], 0));
    }

    #[test]
    fn an_always_on_skill_that_can_t_be_read_or_named_is_refused() {
        let (_folder, install) = installed(&[(
            "pace/SKILL.md",
            b"---\nmetadata:\n  always-on: true\n---\n\xff",
        )]);
        assert!(matches!(
            install.skills(),
            Err(SkillsError::Read(ReadError::NotUtf8 { path })) if path.ends_with("pace/SKILL.md")
        ));

        let (_folder, install) = installed(&[("bad name/SKILL.md", ON)]);
        assert!(matches!(
            install.skills(),
            Err(SkillsError::Read(ReadError::Name { path, .. })) if path.ends_with("bad name")
        ));
    }

    #[test]
    fn two_always_on_skills_in_folders_of_one_name_are_refused() {
        let (_folder, install) = installed(&[
            ("conventions/review/SKILL.md", ON),
            ("tasks/review/SKILL.md", ON),
        ]);

        let refused = install.skills().unwrap_err();
        assert!(
            matches!(&refused, SkillsError::SameName { name, .. } if name == "review"),
            "{refused:?}"
        );
    }

    #[test]
    fn unreadable_frontmatter_is_refused_only_with_an_always_on_key_line() {
        for (frontmatter, refused) in [
            ("name: [pace\nmetadata:\n  always-on: true", true),
            ("name: [pace\nalways-on: true", true),
            ("name: [pace\n\t\"always-on\" : true", true),
            ("name: [pace\n  'always-on': true", true),
            (
                "name: [pace\ndescription: Use when: marking a skill always-on",
                false,
            ),
            (
                "name: [pace\ndescription: marks nothing, though it says always-on: here",
                false,
            ),
            ("name: [pace\n# always-on: true", false),
            ("name: [pace\nmetadata:\n  not-always-on: true", false),
        ] {
            let file = format!("---\n{frontmatter}\n---\nP");
            let (_folder, install) = installed(&[("pace/SKILL.md", file.as_bytes())]);
            let read = install.skills();
            if refused {
                assert!(
                    matches!(&read, Err(SkillsError::Frontmatter { path, .. }) if path.ends_with("pace/SKILL.md")),
                    "{frontmatter:?}: {read:?}"
                );
            } else {
                let skills = read.unwrap_or_else(|error| panic!("{frontmatter:?}: {error:?}"));
                assert!(skills.always_on.is_empty(), "{frontmatter:?}");
            }
        }
    }

    #[test]
    fn an_always_on_that_isn_t_a_yes_or_no_is_refused() {
        for frontmatter in [
            "metadata:\n  always-on: yes please",
            "metadata:\n  always-on: 1",
            "metadata:\n  always-on: [true]",
            "metadata:\n  always-on:",
            "metadata:\n  always-on: ~",
            "always-on: true",
        ] {
            let file = format!("---\n{frontmatter}\n---\nP");
            let (_folder, install) = installed(&[("pace/SKILL.md", file.as_bytes())]);
            let refused = install.skills().unwrap_err();
            assert!(
                matches!(&refused, SkillsError::AlwaysOn { path } if path.ends_with("pace/SKILL.md")),
                "{frontmatter:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_convention_a_tag_can_t_name_is_refused_for_a_review() {
        let (folder, _install) = installed(&[("conventions/bad name/SKILL.md", b"B")]);

        assert!(matches!(
            folder.path().conventions_of(&TagName::parse("notes").unwrap()),
            Err(ReadError::Name { path, .. }) if path.ends_with("bad name")
        ));
    }

    #[test]
    fn an_install_gone_from_disk_is_refused() {
        let (folder, install) = installed(&[]);
        drop(folder);

        assert!(matches!(
            install.skills(),
            Err(SkillsError::Read(ReadError::Uninstalled { .. }))
        ));
    }
}
