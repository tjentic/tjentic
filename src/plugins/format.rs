//! What in a folder's plugins breaks the format a skill says when it loads in, which
//! `docs/skill-format/README.md` gives to a publisher. A session reads the same skills through the
//! same code, [`revisions`](super::revisions).

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use display_full_error::DisplayFullErrorExt as _;
use serde::Deserialize;
use thiserror::Error;

use super::revisions::{self, Install, Loads, Skills, SkillsError, keys::KeyError};
use crate::domain::standards::{SkillNameError, TagName, proof::Mismatch};

/// The folders of a plugin's own that hold skills, by what each skill in them is.
const KINDS: [&str; 2] = ["conventions", "tasks"];

/// The manifests that make a folder a plugin, as each client reads them.
const MANIFESTS: [&str; 2] = [".claude-plugin/plugin.json", ".codex-plugin/plugin.json"];

/// A folder's plugins can't be checked.
#[derive(Debug, Error)]
pub enum CheckError {
    /// It holds none.
    #[error(
        "{} holds no plugin: none of its folders has a .claude-plugin/plugin.json or a \
         .codex-plugin/plugin.json",
        .0.display()
    )]
    NoPlugin(PathBuf),
    /// Something in it can't be read.
    #[error("cannot look for plugins in {}", .folder.display())]
    Folder {
        /// The folder searched.
        folder: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

/// One thing a skill or a plugin has wrong.
#[derive(Debug, Error)]
#[error("{}: {why}", .file.display())]
pub struct Fault {
    /// The skill's file, or the plugin's manifest, from the folder checked.
    pub file: PathBuf,
    /// What is wrong.
    #[source]
    pub why: Flaw,
}

/// How a skill breaks the format.
#[derive(Debug, Error)]
pub enum Flaw {
    /// Its file can't be read.
    #[error("cannot read it: {0}")]
    Read(#[source] io::Error),
    /// It is in a folder that doesn't say what it is.
    #[error(
        "a skill is skills/conventions/NAME/SKILL.md, which a review holds a change to, or \
         skills/tasks/NAME/SKILL.md, a procedure"
    )]
    Folder,
    /// It is in a folder that a session doesn't look in.
    #[error(
        "no session reads this skill: list ./skills/conventions/ and ./skills/tasks/ under skills \
         in the plugin's .claude-plugin/plugin.json"
    )]
    Unlisted,
    /// It doesn't say when it loads.
    #[error(
        "say when this skill loads, with always-on, covers-files, covers-new-files, covers-text, \
         covers-commands, covers-tools, covers-moments or covers-phrases"
    )]
    Silent,
    /// It doesn't prove what it says.
    #[error(
        "prove when this skill loads: give a step that must bring it as loads-on, and one that \
         must not as not-on"
    )]
    Unproved,
    /// Its proof comes out wrong.
    #[error(transparent)]
    Proof(Mismatch),
    /// One of its keys can't be used.
    #[error(transparent)]
    Keys(Box<KeyError>),
    /// A session would refuse its plugin.
    #[error("{}", .0.display_full())]
    Refused(Box<SkillsError>),
    /// Its plugin's manifest can't be read as one, such as when it gives no name.
    #[error("it isn't a plugin's manifest: {0}")]
    Manifest(#[source] serde_json::Error),
    /// Its plugin has a name no tag can hold.
    #[error(transparent)]
    Name(SkillNameError),
}

/// What a check found.
#[derive(Debug, Default)]
pub struct Checked {
    /// How many plugins it read.
    pub plugins: usize,
    /// How many skills they hold.
    pub skills: usize,
    /// How many of those are always on.
    pub always_on: usize,
    /// What they have wrong, by file.
    pub faults: Vec<Fault>,
}

/// What a folder holds, in order.
#[derive(Default)]
struct Found {
    /// The plugins' folders.
    plugins: BTreeSet<PathBuf>,
    /// The skills' files.
    skills: BTreeSet<PathBuf>,
}

/// A plugin's manifest, as far as the check reads it.
#[derive(Deserialize)]
struct Manifest {
    name: String,
}

/// Check each skill of every plugin in `folder`, which may be one plugin's.
pub fn check(folder: &Path) -> Result<Checked, CheckError> {
    let mut checked = Checked::default();
    let mut found = Found::default();
    found.search(folder)?;
    let Found { plugins, skills } = found;
    if plugins.is_empty() {
        return Err(CheckError::NoPlugin(folder.to_owned()));
    }
    for root in &plugins {
        checked.plugins += 1;
        let before = checked.faults.len();
        let listed = listed(root);
        // A manifest that can't be read lists nothing, whatever its author wrote.
        let read = listed.is_ok().then(|| Skills::folders(root));
        let names = listed.and_then(|()| names(root));
        for file in &skills {
            // One inside another plugin's folder is that one's.
            let owner = file.ancestors().find(|folder| plugins.contains(*folder));
            if owner != Some(root) {
                continue;
            }
            checked.skills += 1;
            let within = file.strip_prefix(root).unwrap_or(file);
            let is_read = read
                .as_ref()
                .is_none_or(|read| read.iter().any(|read| Some(&**read) == file.parent()));
            match test(file, within, is_read) {
                Ok(loads) => checked.always_on += usize::from(loads.always_on),
                Err(why) => checked.fault(folder, file, why),
            }
        }
        let refused = match names {
            Ok(names) if checked.faults.len() == before => starts(root, names),
            Ok(_) => None,
            Err(refused) => Some(refused),
        };
        if let Some((file, why)) = refused {
            checked.fault(folder, &file, why);
        }
    }
    Ok(checked)
}

impl Checked {
    /// How many skills have something wrong, and how many plugins have in their manifest.
    pub fn failing(&self) -> (usize, usize) {
        let files: BTreeSet<&Path> = self.faults.iter().map(|fault| &*fault.file).collect();
        let (skills, manifests): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| file.ends_with("SKILL.md"));
        (skills.len(), manifests.len())
    }

    fn fault(&mut self, folder: &Path, file: &Path, why: Flaw) {
        let file = file.strip_prefix(folder).unwrap_or(file).to_owned();
        self.faults.push(Fault { file, why });
    }
}

impl Found {
    /// Add what `folder` holds, apart from what is in a hidden folder or an installed package.
    fn search(&mut self, folder: &Path) -> Result<(), CheckError> {
        let unread = |source| CheckError::Folder {
            folder: folder.to_owned(),
            source,
        };
        if MANIFESTS
            .iter()
            .any(|manifest| folder.join(manifest).is_file())
        {
            self.plugins.insert(folder.to_owned());
        }
        for entry in fs::read_dir(folder).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let name = entry.file_name();
            let is_own = !name.to_string_lossy().starts_with('.') && name != "node_modules";
            // A link's own type is neither a file nor a folder, so none leads out of this one.
            let kind = entry.file_type().map_err(unread)?;
            if kind.is_dir() && is_own {
                self.search(&entry.path())?;
            } else if kind.is_file() && name == "SKILL.md" {
                self.skills.insert(entry.path());
            }
        }
        Ok(())
    }
}

/// What the skill in `file` says of when it loads, which its proof bears out. Its plugin's own path
/// for it is `within`, and `is_read` is whether a session reads it.
fn test(file: &Path, within: &Path, is_read: bool) -> Result<Loads, Flaw> {
    let parts: Vec<_> = within.iter().collect();
    let placed = matches!(*parts, [skills, kind, _, _]
        if skills == "skills" && KINDS.iter().any(|name| kind == *name));
    if !placed {
        return Err(Flaw::Folder);
    }
    if !is_read {
        return Err(Flaw::Unlisted);
    }
    let bytes = fs::read(file).map_err(Flaw::Read)?;
    let loads = revisions::loads(file, &bytes).map_err(|error| match error {
        SkillsError::Keys { source, .. } => Flaw::Keys(source),
        error => Flaw::Refused(Box::new(error)),
    })?;
    if loads.always_on {
        return Ok(loads);
    }
    if loads.coverage.is_empty() {
        return Err(Flaw::Silent);
    }
    let proof = loads.proof.as_ref().ok_or(Flaw::Unproved)?;
    proof.test(&loads.coverage).map_err(Flaw::Proof)?;
    Ok(loads)
}

/// Whether the manifest for Claude of the plugin in `root`, which lists its skills' folders, can be
/// read, or what is wrong with it.
fn listed(root: &Path) -> Result<(), (PathBuf, Flaw)> {
    let manifest = root.join(MANIFESTS[0]);
    if !manifest.exists() {
        return Ok(());
    }
    let read = fs::read(&manifest).map_err(Flaw::Read).and_then(|bytes| {
        serde_json::from_slice::<revisions::Manifest>(&bytes).map_err(Flaw::Manifest)
    });
    read.map(drop).map_err(|why| (manifest, why))
}

/// The name each manifest of the plugin in `root` gives it, or what is wrong with one.
fn names(root: &Path) -> Result<Vec<(PathBuf, TagName)>, (PathBuf, Flaw)> {
    let name = |manifest: &Path| {
        let bytes = fs::read(manifest).map_err(Flaw::Read)?;
        let Manifest { name } = serde_json::from_slice(&bytes).map_err(Flaw::Manifest)?;
        TagName::parse(&name).map_err(Flaw::Name)
    };
    let manifests = MANIFESTS.iter().map(|manifest| root.join(manifest));
    manifests
        .filter(|manifest| manifest.exists())
        .map(|manifest| match name(&manifest) {
            Ok(name) => Ok((manifest, name)),
            Err(why) => Err((manifest, why)),
        })
        .collect()
}

/// What stops a session from starting with the plugin in `root`, which each manifest in `names`
/// gives a name, and the manifest it is under.
fn starts(root: &Path, names: Vec<(PathBuf, TagName)>) -> Option<(PathBuf, Flaw)> {
    names.into_iter().find_map(|(manifest, name)| {
        let skills = Install::new(name, root).skills();
        let why = skills.err().map(Box::new).map(Flaw::Refused)?;
        Some((manifest, why))
    })
}

#[cfg(test)]
mod tests;
