use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

use thiserror::Error;

use super::Revision;
use crate::domain::{agent::Agent, forge::Oid};

/// The number of a copy of a revision, which the store counts up for each copy it records and
/// never gives twice: a positive number below 10¹⁰, so its ten digits sort as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Generation(u64);

/// The number is no generation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GenerationError {
    /// The store counts from 1.
    #[error("a generation is counted from 1, not 0")]
    Zero,
    /// It has more than ten digits.
    #[error("{0} is too large for a generation, which has at most ten digits")]
    TooLarge(u64),
}

impl Generation {
    const LIMIT: u64 = 10_000_000_000;

    /// The generation numbered `number`.
    pub fn new(number: u64) -> Result<Self, GenerationError> {
        match number {
            0 => Err(GenerationError::Zero),
            Self::LIMIT.. => Err(GenerationError::TooLarge(number)),
            _ => Ok(Self(number)),
        }
    }

    /// Its number.
    pub fn get(self) -> u64 {
        self.0
    }

    /// Its name for a folder holding `commit`: ten digits, then the commit's first seven, such
    /// as `0000000012-71f9b6e`.
    pub fn folder(self, commit: &Oid) -> String {
        format!("{self}-{}", commit.short())
    }
}

impl fmt::Display for Generation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:010}", self.0)
    }
}

/// Where a copy is, which decides which agent can load it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// TJ's own folder of revisions, for an agent that loads a plugin from any folder and for
    /// `tj review`.
    Own,
    /// The plugin cache in an agent's own profile, for an agent that loads plugins only from
    /// there.
    Profile {
        /// The agent.
        agent: Agent,
        /// The profile's folder.
        folder: PathBuf,
    },
}

impl Place {
    /// The agent and its profile whose cache this is, or `None` for TJ's own folder.
    pub fn profile(&self) -> Option<(&Agent, &Path)> {
        match self {
            Self::Own => None,
            Self::Profile { agent, folder } => Some((agent, folder)),
        }
    }
}

/// A file's SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Digest([u8; 32]);

impl Digest {
    /// The digest whose bytes these are.
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The SHA-256 of `contents`.
    pub fn of(contents: &[u8]) -> Self {
        Self(Sha256::digest(contents).into())
    }

    /// The 32 bytes TJ's store keeps it as.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// One file of a copy: what it holds, and whether it may be run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct File {
    digest: Digest,
    executable: bool,
}

impl File {
    /// A file holding what `digest` names, executable or not.
    pub fn new(digest: Digest, executable: bool) -> Self {
        Self { digest, executable }
    }

    /// What it holds.
    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    /// Whether it may be run.
    pub fn executable(&self) -> bool {
        self.executable
    }
}

/// What one copy holds: each regular file by its path inside the copy, its parts joined with
/// `/`. Anything else on disk, such as a link, counts as a file nothing can match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Contents(BTreeMap<String, Entry>);

/// What is at one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Entry {
    File(File),
    /// Something that isn't a regular file or a folder.
    Other,
}

impl Contents {
    /// Add the file at `path`.
    pub fn insert(&mut self, path: String, file: File) {
        self.0.insert(path, Entry::File(file));
    }

    /// Note something at `path` that isn't a regular file or a folder.
    pub fn insert_other(&mut self, path: String) {
        self.0.insert(path, Entry::Other);
    }

    /// Each regular file, by its path.
    pub fn files(&self) -> impl Iterator<Item = (&str, &File)> {
        self.0.iter().filter_map(|(path, entry)| match entry {
            Entry::File(file) => Some((path.as_str(), file)),
            Entry::Other => None,
        })
    }

    /// How `found`, read from disk, differs from these contents, the ones recorded, or `None`
    /// when it holds exactly them.
    pub fn difference(&self, found: &Self) -> Option<Difference> {
        let (mut changed, mut missing) = (Vec::new(), Vec::new());
        for (path, recorded) in &self.0 {
            match found.0.get(path) {
                None => missing.push(path.clone()),
                Some(entry) if entry != recorded || *entry == Entry::Other => {
                    changed.push(path.clone());
                }
                Some(_) => {}
            }
        }
        let added = found
            .0
            .keys()
            .filter(|path| !self.0.contains_key(*path))
            .cloned()
            .collect();
        Changes::new(changed, missing, added).map(Difference::Files)
    }
}

/// How a copy on disk differs from what it should hold.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Difference {
    /// Its folder is gone, and every file with it.
    Gone,
    /// Its folder is there and holds something else.
    Files(Changes),
}

/// The paths in a copy that aren't as they should be, at least one, each list in name order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Changes {
    changed: Vec<String>,
    missing: Vec<String>,
    added: Vec<String>,
}

impl Changes {
    /// The paths that changed, went missing and were added, or `None` when there are none.
    pub fn new(changed: Vec<String>, missing: Vec<String>, added: Vec<String>) -> Option<Self> {
        let none = changed.is_empty() && missing.is_empty() && added.is_empty();
        (!none).then_some(Self {
            changed,
            missing,
            added,
        })
    }

    /// The paths whose files changed.
    pub fn changed(&self) -> &[String] {
        &self.changed
    }

    /// The paths whose files are missing.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// The paths that were added.
    pub fn added(&self) -> &[String] {
        &self.added
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => f.write_str("its folder is gone"),
            Self::Files(changes) => changes.fmt(f),
        }
    }
}

impl fmt::Display for Changes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (paths, what) in [
            (&self.changed, "changed"),
            (&self.missing, "missing"),
            (&self.added, "added"),
        ] {
            if paths.is_empty() {
                continue;
            }
            if !first {
                f.write_str("; ")?;
            }
            first = false;
            write!(f, "{what}: {}", paths.join(", "))?;
        }
        Ok(())
    }
}

/// One copy of a revision on disk: a folder that holds exactly the revision's files, written
/// once and never changed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Replica {
    generation: Generation,
    revision: Revision,
    place: Place,
    folder: PathBuf,
    marketplace: Option<String>,
}

impl Replica {
    /// The copy numbered `generation` of `revision`, in `folder` at `place`. `marketplace` is
    /// the name Codex knows a copy in its cache by, and `None` in TJ's own folder.
    pub fn new(
        generation: Generation,
        revision: Revision,
        place: Place,
        folder: PathBuf,
        marketplace: Option<String>,
    ) -> Self {
        Self {
            generation,
            revision,
            place,
            folder,
            marketplace,
        }
    }

    /// Its number.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// The revision it holds.
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// Where it is.
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// The plugin's folder, the one a client loads.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The marketplace Codex knows it by, so Codex enables it as `<plugin>@<marketplace>`;
    /// `None` in TJ's own folder.
    pub fn marketplace(&self) -> Option<&str> {
        self.marketplace.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(byte: u8) -> File {
        File::new(Digest::new([byte; 32]), false)
    }

    fn contents(files: &[(&str, File)]) -> Contents {
        let mut contents = Contents::default();
        for (path, file) in files {
            contents.insert((*path).to_owned(), *file);
        }
        contents
    }

    #[test]
    fn a_generation_names_its_folder_in_ten_digits_and_seven_of_the_commit() {
        let commit = Oid::parse("71f9b6e0000000000000000000000000000000aa").unwrap();
        let twelve = Generation::new(12).unwrap();

        assert_eq!(twelve.folder(&commit), "0000000012-71f9b6e");
        assert_eq!(Generation::new(0), Err(GenerationError::Zero));
        assert_eq!(
            Generation::new(10_000_000_000),
            Err(GenerationError::TooLarge(10_000_000_000))
        );
        assert!(Generation::new(9_999_999_999).is_ok());
    }

    #[test]
    fn newer_generations_sort_last_as_text() {
        let commit = Oid::parse(&"f".repeat(40)).unwrap();
        let older = Generation::new(9).unwrap().folder(&commit);
        let newer = Generation::new(10).unwrap().folder(&commit);

        assert!(older < newer);
    }

    #[test]
    fn the_same_files_hold_no_difference() {
        let recorded = contents(&[("a.md", file(1)), ("skills/b/SKILL.md", file(2))]);

        assert_eq!(recorded.difference(&recorded.clone()), None);
    }

    #[test]
    fn a_changed_missing_or_added_file_is_named() {
        let recorded = contents(&[("a.md", file(1)), ("b.md", file(2)), ("c.md", file(3))]);
        let mut found = contents(&[("a.md", file(9)), ("c.md", file(3)), ("d.md", file(4))]);
        found.insert_other("e".to_owned());

        let difference = recorded.difference(&found).unwrap();

        assert_eq!(
            difference.to_string(),
            "changed: a.md; missing: b.md; added: d.md, e"
        );
    }

    #[test]
    fn a_file_that_lost_its_executable_mark_has_changed() {
        let recorded = contents(&[("hook.sh", File::new(Digest::new([1; 32]), true))]);
        let found = contents(&[("hook.sh", File::new(Digest::new([1; 32]), false))]);

        assert_eq!(
            recorded.difference(&found).unwrap().to_string(),
            "changed: hook.sh"
        );
    }

    #[test]
    fn a_link_where_a_file_was_is_a_change() {
        let recorded = contents(&[("a.md", file(1))]);
        let mut found = Contents::default();
        found.insert_other("a.md".to_owned());

        assert_eq!(
            recorded.difference(&found).unwrap().to_string(),
            "changed: a.md"
        );
    }
}
