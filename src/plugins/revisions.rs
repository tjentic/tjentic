//! Each plugin revision's tree on disk, in a copy TJ wrote or wherever a client installed it, and
//! the skills read from it: its conventions and task skills, which a review applies, and its
//! always-on skills, whose text every session starts with, the skills that cover some of its
//! steps, and how much of Claude's skill list they all take.

/// The copies of pinned revisions the runtime writes, and what each holds.
pub mod copies;
/// The keys a skill says what it covers with, and the proof of them.
pub mod keys;

use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsStr,
    fs, io, iter,
    path::{Path, PathBuf},
};

use display_full_error::DisplayFullErrorExt as _;
use easy_ext::ext;
use serde::{Deserialize, de::IgnoredAny};
use serde_with::{OneOrMany, serde_as};
use thiserror::Error;

use self::keys::{Covers, KEYS, KeyError};
use crate::{
    config::ErrorExt as _,
    domain::{
        plugin::Revision,
        standards::{
            self, SkillNameError, TagName,
            coverage::{Coverage, Listed},
            proof::Proof,
        },
    },
};

/// No tree of a revision is on disk where it should be.
#[derive(Debug, Error)]
#[error("{revision} is not on disk: there is no folder {}", .path.display())]
pub struct MissingError {
    /// The revision looked for.
    pub revision: Revision,
    /// Where its tree belongs.
    pub path: PathBuf,
}

/// Why a skill's file, or a folder skills are in, can't be read.
#[derive(Debug, Error)]
pub enum SkillFileError {
    /// The system refused the file or folder.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file or folder refused.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: io::Error,
    },
    /// A skill's file, or its folder's name, is not UTF-8.
    #[error("{} is not UTF-8", .path.display())]
    NotUtf8 {
        /// The file, or the folder when its name is at fault.
        path: PathBuf,
    },
}

/// Why a tree gives no conventions.
#[derive(Debug, Error)]
pub enum ConventionsError {
    /// There is no tree to read.
    #[error(transparent)]
    Missing(MissingError),
    /// A convention can't be read.
    #[error(transparent)]
    File(SkillFileError),
    /// A convention's folder has a name its tag can't hold.
    #[error("cannot name a skill after {}", .path.display())]
    Name {
        /// The convention's folder.
        path: PathBuf,
        /// What a tag refuses in the name.
        #[source]
        source: SkillNameError,
    },
}

/// Why a tree gives no skills for a session.
#[derive(Debug, Error)]
pub enum TreeSkillsError {
    /// There is no tree to read.
    #[error(transparent)]
    Missing(MissingError),
    /// One of its skills is refused.
    #[error(transparent)]
    Skills(SkillsError),
}

/// Why a plugin's skills can't be read for a session.
#[derive(Debug, Error)]
pub enum SkillsError {
    /// A client's install of a plugin is gone from where the client recorded it.
    #[error("{plugin}'s install is not on disk: there is no folder {}", .path.display())]
    Uninstalled {
        /// The plugin the client lists.
        plugin: TagName,
        /// Where the client recorded it.
        path: PathBuf,
    },
    /// The file, or its folder's name, of a skill whose text a session is given is not UTF-8.
    #[error("{} is not UTF-8", .path.display())]
    NotUtf8 {
        /// The file, or the folder when its name is at fault.
        path: PathBuf,
    },
    /// The folder of a skill whose text a session is given has a name its tag can't hold.
    #[error("cannot name a skill after {}", .path.display())]
    Name {
        /// The skill's folder.
        path: PathBuf,
        /// What a tag refuses in the name.
        #[source]
        source: SkillNameError,
    },
    /// A skill's frontmatter has a key TJ reads and is not YAML a mapping can be read from.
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
    /// What a skill's keys say it covers can't be used.
    #[error("cannot use the keys of {}", .path.display())]
    Keys {
        /// The skill's file.
        path: PathBuf,
        /// Why.
        #[source]
        source: Box<KeyError>,
    },
    /// Two skills of one plugin whose text a session is given are in folders of one name, which
    /// would name both alike.
    #[error(
        "{} and {} are both skills named {name} that are always on or cover something: the \
         plugin's publisher must rename one of them",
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

/// A plugin's skills as a session takes them: the text of the always-on ones, the others, and how
/// much of Claude's skill list all of them take.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Skills {
    /// The always-on skills, each named by its folder, in no order.
    pub always_on: Vec<standards::Skill>,
    /// The other skills, in no order, each with what it says it covers, if anything.
    pub listed: Vec<Listed>,
    /// At most how many characters Claude's skill list spends on the skills: an entry each, of
    /// the skill's name and its frontmatter, the most of a description Claude lists.
    pub listing: usize,
    /// The skills whose keys TJ can't use, so an agent has each only by opening it.
    pub unusable: Vec<Unusable>,
}

/// A skill whose keys TJ can't use, and why.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
#[error("what {skill} covers brings it to no agent: {why}")]
pub struct Unusable {
    skill: String,
    why: String,
}

impl Unusable {
    /// The skill, as `<plugin>:<name>`.
    pub fn skill(&self) -> &str {
        &self.skill
    }
}

/// What a skill's `SKILL.md` says of when it loads.
#[derive(Debug)]
pub(crate) struct Loads {
    /// Whether every session starts with its text.
    pub(crate) always_on: bool,
    /// What it covers.
    pub(crate) coverage: Coverage,
    /// The proof of that, where it gives both examples.
    pub(crate) proof: Option<Proof>,
}

/// What the skill in `file`, whose bytes are `bytes`, says of when it loads.
pub(crate) fn loads(file: &Path, bytes: &[u8]) -> Result<Loads, SkillsError> {
    let text = std::str::from_utf8(bytes).map_err(|_| SkillsError::NotUtf8 {
        path: file.to_owned(),
    })?;
    let Some(read) = Skill::new(text).frontmatter(file)? else {
        return Ok(Loads {
            always_on: false,
            coverage: Coverage::default(),
            proof: None,
        });
    };
    Ok(Loads {
        always_on: read.always_on(file)?,
        coverage: read.coverage(file)?,
        proof: read.proof(file)?,
    })
}

/// The most of a skill's description Claude lists, by default.
const DESCRIPTION_LIMIT: usize = 1536;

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
    #[serde(rename = "always-on", default)]
    misplaced: Flag,
    /// The coverage keys at the top level, which TJ refuses alike.
    #[serde(flatten)]
    misplaced_covers: Covers,
}

/// The key, under a skill's `metadata`, that makes every session start with its text.
const ALWAYS_ON: &str = "always-on";

/// The frontmatter's `metadata` map, which both clients leave to its authors.
#[derive(Deserialize)]
struct Metadata {
    #[serde(rename = "always-on", default)]
    always_on: Flag,
    #[serde(flatten)]
    covers: Covers,
}

/// A yes or no as YAML may write it: a boolean, or the string the Agent Skills specification
/// keeps metadata values as. Anything else, such as a key written without a value, is `Other`,
/// which TJ refuses.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Flag {
    /// The key isn't there.
    #[default]
    #[serde(skip)]
    Absent,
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
        if !matches!(self.misplaced, Flag::Absent) {
            return Err(refused());
        }
        let Some(metadata) = &self.metadata else {
            return Ok(false);
        };
        match &metadata.always_on {
            Flag::Absent | Flag::Boolean(false) => Ok(false),
            Flag::Boolean(true) => Ok(true),
            Flag::Text(text) => match text.as_str() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(refused()),
            },
            Flag::Other(_) => Err(refused()),
        }
    }

    /// What its `metadata` says it covers. `file` names it in an error.
    fn coverage(&self, file: &Path) -> Result<Coverage, SkillsError> {
        self.misplaced_covers
            .refuse_misplaced()
            .and_then(|()| match &self.metadata {
                Some(metadata) => metadata.covers.coverage(),
                None => Ok(Coverage::default()),
            })
            .map_err(|source| SkillsError::Keys {
                path: file.to_owned(),
                source: Box::new(source),
            })
    }

    /// The proof of what it covers. `file` names it in an error.
    fn proof(&self, file: &Path) -> Result<Option<Proof>, SkillsError> {
        let Some(metadata) = &self.metadata else {
            return Ok(None);
        };
        metadata.covers.proof().map_err(|source| SkillsError::Keys {
            path: file.to_owned(),
            source: Box::new(source),
        })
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
    /// unless a line of it opens with a key TJ reads: then it is refused, naming `file`, since it
    /// may mean a mark TJ can't read. The word in a description marks nothing.
    fn frontmatter(&self, file: &Path) -> Result<Option<Frontmatter>, SkillsError> {
        let Some(yaml) = self.parts().0 else {
            return Ok(None);
        };
        match serde_saphyr::from_str(yaml) {
            Ok(frontmatter) => Ok(Some(frontmatter)),
            Err(_) if !Self::has_own_key(yaml) => Ok(None),
            Err(source) => Err(SkillsError::Frontmatter {
                path: file.to_owned(),
                source: Box::new(source),
            }),
        }
    }

    /// Whether a line of `yaml` opens, after any indentation, with a key TJ reads, bare or in
    /// quotes, and a colon.
    fn has_own_key(yaml: &str) -> bool {
        iter::once(&ALWAYS_ON)
            .chain(&KEYS)
            .any(|key| yaml.opens_line(key))
    }

    /// Whether its frontmatter has a line that opens with [`ALWAYS_ON`].
    fn names_always_on(&self) -> bool {
        self.parts()
            .0
            .is_some_and(|yaml| yaml.opens_line(ALWAYS_ON))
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

/// YAML TJ may not be able to read.
#[ext(StrExt)]
impl str {
    /// Whether a line of it opens with `key`, bare or in quotes, and a colon.
    fn opens_line(&self, key: &str) -> bool {
        self.lines().any(|line| {
            let line = line.trim_start_matches([' ', '\t']);
            let line = line.strip_prefix(['"', '\'']).unwrap_or(line);
            line.strip_prefix(key).is_some_and(|rest| {
                rest.trim_start_matches(['"', '\'', ' ', '\t'])
                    .starts_with(':')
            })
        })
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
    /// There is no tree to read.
    #[error(transparent)]
    Missing(MissingError),
    /// The tree, or a skill of the name in it, can't be read.
    #[error("cannot read {revision}")]
    Read {
        /// The revision the tree holds.
        revision: Revision,
        /// What in the tree can't be read, boxed because a Windows path makes it large.
        #[source]
        source: Box<SkillFileError>,
    },
    /// The tree holds no skill of the name, or more than one.
    #[error("{revision} holds {found} skills named {name}, not exactly one")]
    Count {
        /// The revision the tree holds.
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
    fn folder(&self) -> Result<&Path, MissingError> {
        if self.path.is_dir() {
            Ok(&self.path)
        } else {
            Err(MissingError {
                revision: self.revision.clone(),
                path: self.path.clone(),
            })
        }
    }

    /// The conventions: one for each `skills/conventions/<name>/SKILL.md`, in no order. Nothing
    /// else is read: not its tasks, nothing outside `skills/` and nothing deeper, where Claude
    /// finds no skill. An entry without a `SKILL.md` isn't a convention, and a tree without
    /// `skills/conventions/` has none.
    pub fn conventions(&self) -> Result<Vec<standards::Skill>, ConventionsError> {
        let root = self.folder().map_err(ConventionsError::Missing)?;
        let folder = root.join("skills").join("conventions");
        let unread = |source| {
            ConventionsError::File(SkillFileError::Read {
                path: folder.clone(),
                source,
            })
        };
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.is_absent() => return Ok(Vec::new()),
            Err(source) => return Err(unread(source)),
        };
        let mut conventions = Vec::new();
        for entry in entries {
            let entry = entry.map_err(unread)?;
            let Some(skill) =
                Skill::read(&entry.path().join("SKILL.md")).map_err(ConventionsError::File)?
            else {
                continue;
            };
            let name = entry.file_name().into_string().map_err(|_| {
                ConventionsError::File(SkillFileError::NotUtf8 { path: entry.path() })
            })?;
            let convention = standards::Skill::new(
                self.revision.plugin().clone(),
                name,
                skill.text().to_owned(),
            )
            .map_err(|source| ConventionsError::Name {
                path: entry.path(),
                source,
            })?;
            conventions.push(convention);
        }
        Ok(conventions)
    }

    /// The skills, as [`Skills::installed`] reads them.
    pub fn skills(&self) -> Result<Skills, TreeSkillsError> {
        let root = self.folder().map_err(TreeSkillsError::Missing)?;
        Skills::installed(&TagName::from(self.revision.plugin().clone()), root)
            .map_err(TreeSkillsError::Skills)
    }

    /// The text of the skill `name`, which must be `skills/<group>/<name>/SKILL.md` in exactly
    /// one group, such as `skills/tasks/review/`.
    pub fn task(&self, name: &str) -> Result<String, TaskError> {
        let unread = |source| TaskError::Read {
            revision: self.revision.clone(),
            source: Box::new(source),
        };
        let skills = self.folder().map_err(TaskError::Missing)?.join("skills");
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
                return Err(unread(SkillFileError::Read {
                    path: skills,
                    source,
                }));
            }
        };
        let mut found = Vec::new();
        for group in groups {
            let group = group
                .map_err(|source| {
                    unread(SkillFileError::Read {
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

    /// The skills, as [`Skills::installed`] reads them.
    pub fn skills(&self) -> Result<Skills, SkillsError> {
        if !self.path.is_dir() {
            return Err(SkillsError::Uninstalled {
                plugin: self.plugin.clone(),
                path: self.path.clone(),
            });
        }
        Skills::installed(&self.plugin, &self.path)
    }
}

/// What a plugin's manifest for Claude says of its skills.
#[serde_as]
#[derive(Default, Deserialize)]
pub(super) struct Manifest {
    /// The folders, besides `skills/`, each holding skills' folders, from the plugin's folder.
    #[serde_as(as = "OneOrMany<_>")]
    #[serde(default)]
    skills: Vec<PathBuf>,
}

impl Skills {
    /// The skills of `plugin`, whose files are in `root`, as [`Self::read`] reads them: one for
    /// each folder directly in `skills/`, or in a folder that `.claude-plugin/plugin.json` names
    /// under `skills`, such as `skills/conventions/`, as Claude lists them. Nothing deeper is
    /// read, where Claude lists no skill, and a manifest TJ can't read names no folder. They are in
    /// the order of their folders' paths.
    fn installed(plugin: &TagName, root: &Path) -> Result<Self, SkillsError> {
        Self::read(plugin, Self::folders(root))
    }

    /// The folders of the skills [`Self::installed`] reads, in order.
    pub(super) fn folders(root: &Path) -> Vec<PathBuf> {
        let manifest: Manifest = fs::read(root.join(".claude-plugin").join("plugin.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let roots: BTreeSet<PathBuf> = iter::once(root.join("skills"))
            .chain(manifest.skills.iter().map(|folder| root.join(folder)))
            .collect();
        let mut folders: Vec<PathBuf> = roots
            .iter()
            .filter_map(|root| fs::read_dir(root).ok())
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        // Each system lists a folder in an order of its own.
        folders.sort();
        folders
    }

    /// The skills of `plugin` in `folders`, each a skill's folder as a client lists it: the text
    /// of those whose frontmatter sets `metadata.always-on`, what the others say they cover, each
    /// named by its folder, and the most Claude's skill list spends on them all. A folder without
    /// a `SKILL.md` TJ can read holds no skill, as no client can list one there either. A skill
    /// whose keys TJ can't use covers nothing, so that the session starts all the same. A skill
    /// that says neither is left out where TJ can't name it or its file isn't UTF-8, and counts
    /// only for its size.
    pub fn read(
        plugin: &TagName,
        folders: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Self, SkillsError> {
        let mut skills = Self::default();
        let mut named = HashMap::new();
        let mut plain = Vec::new();
        for folder in folders {
            let file = folder.join("SKILL.md");
            let Ok(bytes) = fs::read(&file) else {
                continue;
            };
            let skill = Skill::new(&String::from_utf8_lossy(&bytes));
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            let mut unusable = |why: &SkillsError| {
                skills.unusable.push(Unusable {
                    skill: format!("{plugin}:{name}"),
                    why: why.display_full().to_string(),
                });
            };
            let frontmatter = match skill.frontmatter(&file) {
                Err(why @ SkillsError::Frontmatter { .. }) if !skill.names_always_on() => {
                    unusable(&why);
                    None
                }
                read => read?,
            };
            let always_on = match &frontmatter {
                Some(read) => read.always_on(&file)?,
                None => false,
            };
            let coverage = frontmatter.as_ref().map(|read| read.coverage(&file));
            let coverage = coverage.transpose().unwrap_or_else(|why| {
                unusable(&why);
                None
            });
            let coverage = coverage.unwrap_or_default();
            skills.listing += skill.listed(plugin, &name, frontmatter.as_ref());
            if !always_on && coverage.is_empty() {
                plain.push((folder, file, bytes));
                continue;
            }
            if std::str::from_utf8(&bytes).is_err() {
                return Err(SkillsError::NotUtf8 { path: file });
            }
            let Some(name) = folder.file_name().and_then(OsStr::to_str) else {
                return Err(SkillsError::NotUtf8 { path: folder });
            };
            if let Some(first) = named.insert(name.to_owned(), folder.clone()) {
                return Err(SkillsError::SameName {
                    name: name.to_owned(),
                    first,
                    second: folder,
                });
            }
            let unnamed = |source| SkillsError::Name {
                path: folder.clone(),
                source,
            };
            let name = name.to_owned();
            if always_on {
                let text = skill.text().to_owned();
                let skill = standards::Skill::new(plugin.clone(), name, text).map_err(unnamed)?;
                skills.always_on.push(skill);
            } else {
                let skill = Listed::new(plugin.clone(), name, file, coverage).map_err(unnamed)?;
                skills.listed.push(skill);
            }
        }
        for (folder, file, bytes) in plain {
            if let Some(name) = folder.file_name().and_then(OsStr::to_str)
                && std::str::from_utf8(&bytes).is_ok()
                && !named.contains_key(name)
                && let Ok(skill) =
                    Listed::new(plugin.clone(), name.to_owned(), file, Coverage::default())
            {
                named.insert(name.to_owned(), folder.clone());
                skills.listed.push(skill);
            }
        }
        Ok(skills)
    }
}

/// Why the text of a skill that covers a step can't be given.
#[derive(Debug, Error)]
pub enum TextError {
    /// Its file can't be read.
    #[error(transparent)]
    File(SkillFileError),
    /// Its file is gone since the session started.
    #[error("{} is gone", .0.display())]
    Gone(PathBuf),
    /// Its name can't go in a tag.
    #[error(transparent)]
    Name(SkillNameError),
}

/// The text of `skill`, read from its file, as an always-on skill's is given.
pub fn text(skill: &Listed) -> Result<standards::Skill, TextError> {
    let read = Skill::read(skill.file())
        .map_err(TextError::File)?
        .ok_or_else(|| TextError::Gone(skill.file().to_owned()))?;
    standards::Skill::new(
        skill.plugin().clone(),
        skill.name().to_owned(),
        read.text().to_owned(),
    )
    .map_err(TextError::Name)
}

impl Skill {
    /// The `SKILL.md` at `file`, or `None` when there is no file.
    fn read(file: &Path) -> Result<Option<Self>, SkillFileError> {
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.is_absent() => return Ok(None),
            Err(source) => {
                return Err(SkillFileError::Read {
                    path: file.to_owned(),
                    source,
                });
            }
        };
        let text = String::from_utf8(bytes).map_err(|_| SkillFileError::NotUtf8 {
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
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::{
        plugin::{Name, Pin},
        standards::coverage::Keys,
    };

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

    /// The tree of `notes` at `folder`, as a review reads it.
    fn tree(folder: &Path) -> Tree {
        let pin = Pin::parse(&"a".repeat(40)).unwrap();
        Tree::new(Revision::new(Name::parse("notes").unwrap(), pin), folder)
    }

    #[test]
    fn a_convention_is_its_file_s_text_after_the_frontmatter() {
        for (file, text) in [
            (
                "---\nname: naming\ndescription: Use when.\n---\n\n# Naming\n",
                "\n# Naming\n",
            ),
            // Frontmatter closes at a line of exactly three dashes.
            ("---\nname: naming\n--- \n---\nA rule.", "A rule."),
            ("---\n---", ""),
            // None of these has frontmatter.
            ("# Naming\n---\nA rule.\n", "# Naming\n---\nA rule.\n"),
            (
                "---\nname: naming\n# Naming, with no closing line\n",
                "---\nname: naming\n# Naming, with no closing line\n",
            ),
            ("--- \nname: naming\n---\n", "--- \nname: naming\n---\n"),
        ] {
            let (folder, _install) = installed(&[("conventions/naming/SKILL.md", file.as_bytes())]);

            assert_eq!(
                tree(folder.path()).conventions().unwrap(),
                [convention("naming", text)],
                "{file:?}"
            );
        }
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
            Err(SkillsError::NotUtf8 { path }) if path.ends_with("pace/SKILL.md")
        ));

        let (_folder, install) = installed(&[("bad name/SKILL.md", ON)]);
        assert!(matches!(
            install.skills(),
            Err(SkillsError::Name { path, .. }) if path.ends_with("bad name")
        ));
    }

    #[test]
    fn two_skills_a_session_is_given_in_folders_of_one_name_are_refused() {
        let (_folder, install) = installed(&[
            ("conventions/review/SKILL.md", ON),
            (
                "tasks/review/SKILL.md",
                b"---\nmetadata:\n  covers-files: \"**\"\n---\nR",
            ),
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
    fn every_skill_but_the_always_on_ones_is_listed_with_what_it_says_it_covers() {
        let (folder, install) = installed(&[
            (
                "pages/SKILL.md",
                b"---\nmetadata:\n  covers-files: [\"docs/**/*.md\", AGENTS.md]\n---\nP",
            ),
            (
                "commits/SKILL.md",
                b"---\nmetadata:\n  covers-commands: git commit\n---\nC",
            ),
            (
                "voice/SKILL.md",
                b"---\nmetadata:\n  always-on: true\n  covers-files: \"**\"\n---\nV",
            ),
            ("plain/SKILL.md", b"---\nname: plain\n---\nN"),
        ]);

        let mut listed = install.skills().unwrap().listed;

        listed.sort_by_key(ToString::to_string);
        let skill = |name: &str, files: &[&str], commands: &[&str]| {
            let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
            let coverage = Coverage::parse(Keys {
                files: owned(files),
                commands: owned(commands),
                ..Keys::default()
            });
            let file = folder.path().join("skills").join(name).join("SKILL.md");
            let plugin = TagName::parse("notes").unwrap();
            Listed::new(plugin, name.to_owned(), file, coverage.unwrap()).unwrap()
        };
        assert_eq!(
            listed,
            [
                skill("commits", &[], &["git commit"]),
                skill("pages", &["docs/**/*.md", "AGENTS.md"], &[]),
                skill("plain", &[], &[]),
            ]
        );
        assert_eq!(text(&listed[0]).unwrap(), convention("commits", "C"));
    }

    #[test]
    fn a_skill_whose_keys_tj_can_t_use_covers_nothing_and_says_why() {
        for (frontmatter, why) in [
            ("metadata:\n  covers-files:", "covers-files takes a pattern"),
            ("metadata:\n  covers-commands: [\"--force\"]", "--force"),
            (
                "metadata:\n  covers-dreams: x",
                "there is no key covers-dreams",
            ),
            ("covers-files: \"docs/**\"", "under metadata"),
            (
                "name: [pace\nmetadata:\n  covers-files: \"docs/**\"",
                "SKILL.md",
            ),
        ] {
            let file = format!("---\n{frontmatter}\n---\nP");
            let (_folder, install) = installed(&[
                ("pace/SKILL.md", file.as_bytes()),
                (
                    "pages/SKILL.md",
                    b"---\nmetadata:\n  covers-files: \"docs/**\"\n---\nP",
                ),
            ]);

            let skills = install.skills().unwrap();

            let [unusable] = &skills.unusable[..] else {
                panic!("{frontmatter:?}: {:?}", skills.unusable);
            };
            assert_eq!(unusable.skill(), "notes:pace");
            assert!(unusable.to_string().contains(why), "{unusable}");
            let covers: BTreeMap<_, _> = skills
                .listed
                .iter()
                .map(|skill| (skill.name(), !skill.coverage().is_empty()))
                .collect();
            assert_eq!(covers, [("pace", false), ("pages", true)].into());
        }
    }

    #[test]
    fn what_a_skill_s_other_keys_hold_keeps_none_of_its_own_from_counting() {
        let numbered =
            "ports:\n  1: Leith\nmetadata:\n  tides:\n    1: [high]\n  covers-files: \"docs/**\"";
        let file = format!("---\n{numbered}\n---\nP");
        let (_folder, install) = installed(&[("pages/SKILL.md", file.as_bytes())]);

        let skills = install.skills().unwrap();

        assert!(skills.unusable.is_empty(), "{:?}", skills.unusable);
        assert!(!skills.listed[0].coverage().is_empty());
    }

    #[test]
    fn an_always_on_skill_stays_so_whatever_else_it_says_it_covers() {
        let (_folder, install) = installed(&[(
            "voice/SKILL.md",
            b"---\nmetadata:\n  always-on: true\n  covers-commands: \"\"\n---\nV",
        )]);

        let skills = install.skills().unwrap();

        assert_eq!(skills.always_on, [convention("voice", "V")]);
        assert_eq!(skills.unusable.len(), 1);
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
            tree(folder.path()).conventions(),
            Err(ConventionsError::Name { path, .. }) if path.ends_with("bad name")
        ));
    }

    #[test]
    fn an_install_gone_from_disk_is_refused() {
        let (folder, install) = installed(&[]);
        drop(folder);

        assert!(matches!(
            install.skills(),
            Err(SkillsError::Uninstalled { .. })
        ));
    }
}
