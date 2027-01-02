//! What the hook keeps of a launch's agents beside what they have read: the files they saved, and
//! those each answers for. A file beside the launch's own holds each, a line for a name.

use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use easy_ext::ext;
use thiserror::Error;
use uuid::Uuid;

use crate::skills::held::Agent;

/// The most bytes of a script an agent saved that are read.
const SCRIPT: u64 = 1024 * 1024;

/// What the hook keeps can't be read or added to.
#[derive(Debug, Error)]
pub(super) enum KeptError {
    #[error("TJ can't read which files its session's agents saved or wrote from {}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("TJ can't record which files its session's agents saved or wrote in {}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// A file of names, which is only added to.
struct Record(PathBuf);

impl Record {
    /// The names in the order they were added.
    fn names(&self) -> Result<Vec<String>, KeptError> {
        match fs::read_to_string(&self.0) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(source) => Err(KeptError::Read {
                path: self.0.clone(),
                source,
            }),
        }
    }

    /// Add `names` in one write, since a launch's calls can run together.
    fn add(&self, names: impl IntoIterator<Item = String>) -> Result<(), KeptError> {
        let lines: String = names.into_iter().map(|name| name + "\n").collect();
        if lines.is_empty() {
            return Ok(());
        }
        let mut options = OpenOptions::new();
        let file = options.create(true).append(true).open(&self.0);
        file.and_then(|mut file| file.write_all(lines.as_bytes()))
            .map_err(|source| KeptError::Write {
                path: self.0.clone(),
                source,
            })
    }
}

/// The files the launch's agents saved, whose text TJ reads where a command runs one by name.
pub(super) struct Saved {
    record: Record,
    files: HashSet<String>,
}

impl Saved {
    /// Those of the launch whose folder is `scratch`.
    pub(super) fn read(scratch: &Path) -> Result<Self, KeptError> {
        let record = Record(scratch.join("saved"));
        let files = record.names()?.into_iter().collect();
        Ok(Self { record, files })
    }

    /// The text of `script`, if it is one of them, however its folders are spelled, and no longer
    /// than [`SCRIPT`].
    pub(super) fn text(&self, script: &Path) -> Option<String> {
        let real = dunce::canonicalize(script).ok()?;
        let named = |file: &String| {
            let file = Path::new(file);
            file == script
                || file.file_name() == script.file_name()
                    && dunce::canonicalize(file).is_ok_and(|file| file == real)
        };
        let size = fs::metadata(&real).ok()?.len();
        if size > SCRIPT || !self.files.iter().any(named) {
            return None;
        }
        fs::read_to_string(&real).ok()
    }

    /// Add those of `files` that aren't among them.
    pub(super) fn add(&self, files: &[PathBuf]) -> Result<(), KeptError> {
        let named = files.iter().filter_map(|file| file.to_str());
        let new = named.filter(|file| !self.files.contains(*file) && !file.contains('\n'));
        self.record.add(new.map(str::to_owned))
    }
}

/// The files one agent answers for: each it wrote, committed or was asked to check, or one version
/// of it that it shipped without a skill, until it ships that.
pub(super) struct Answered {
    record: Record,
    files: HashSet<String>,
}

impl Answered {
    /// Those of `agent` in the launch whose folder is `scratch`.
    pub(super) fn read(scratch: &Path, agent: Agent<'_>) -> Result<Self, KeptError> {
        let record = Record(scratch.join(format!("written-{}", agent.id())));
        let mut files = HashSet::new();
        for line in record.names()? {
            match line.split_at_checked(1) {
                Some(("+", file)) => files.insert(file.to_owned()),
                Some((_, file)) => files.remove(file),
                None => false,
            };
        }
        Ok(Self { record, files })
    }

    /// Whether `file` is one of them.
    pub(super) fn holds(&self, file: &Path) -> bool {
        self.files.contains(&file.key())
    }

    /// Add `files`.
    pub(super) fn add(&self, files: &[PathBuf]) -> Result<(), KeptError> {
        self.change(files, &[])
    }

    /// Take `gone` out of them and add `files`, the ones it still answers for.
    pub(super) fn change(&self, files: &[PathBuf], gone: &[PathBuf]) -> Result<(), KeptError> {
        let gone = gone.iter().map(|file| format!("-{}", file.key()));
        let files = files.iter().map(|file| format!("+{}", file.key()));
        self.record.add(gone.chain(files))
    }
}

/// A file's path.
#[ext(PathExt)]
pub(super) impl Path {
    /// A name for it that holds no line break, whatever its own does.
    fn key(&self) -> String {
        // Git writes `/` between folders, where Windows writes `\`.
        let path: PathBuf = self.components().collect();
        let path = path.to_string_lossy();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, path.as_bytes()).to_string()
    }
}
