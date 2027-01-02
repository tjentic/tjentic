//! What the agents that shipped a file held when they did: a small file for each content, under
//! `skills-checked/` in TJ's state folder.

use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use thiserror::Error;
use uuid::Uuid;

use crate::domain::standards::content::Content;

/// How long a record stays once nobody ships its content.
const KEPT: Duration = Duration::from_hours(90 * 24);

/// How often the records nobody ships any more are looked for.
const SWEPT: Duration = Duration::from_hours(24);

/// Each time an agent shipped a content, the skills it held.
#[derive(Debug, Clone)]
pub struct Records {
    folder: PathBuf,
}

/// A record can't be kept or read.
#[derive(Debug, Error)]
pub enum RecordError {
    /// It can't be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// Its file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// It can't be written.
    #[error("cannot write {}", .path.display())]
    Write {
        /// Its file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl Records {
    /// Those in TJ's `state` folder.
    pub fn of(state: &Path) -> Self {
        Self {
            folder: state.join("skills-checked"),
        }
    }

    /// Record that an agent holding `skills` shipped each of `contents`, once for the same skills.
    pub fn add(&self, contents: &[Content], skills: &BTreeSet<String>) -> Result<(), RecordError> {
        if contents.is_empty() {
            return Ok(());
        }
        // No skill's name has a space in it.
        let names: Vec<&str> = skills.iter().map(String::as_str).collect();
        let shipment = names.join(" ") + "\n";
        for content in contents {
            let shipments = self.shipments(content).unwrap_or_default();
            if shipments.contains(skills) {
                continue;
            }
            let path = self.file(content);
            // In one write, so that two agents' shipments stay two lines.
            let written = fs::create_dir_all(path.parent().unwrap_or(&self.folder))
                .and_then(|()| OpenOptions::new().create(true).append(true).open(&path))
                .and_then(|mut file| file.write_all(shipment.as_bytes()));
            written.map_err(|source| RecordError::Write { path, source })?;
        }
        self.sweep();
        Ok(())
    }

    /// The skills each agent that shipped `content` held, a set for each shipment.
    pub fn shipments(&self, content: &Content) -> Result<Vec<BTreeSet<String>>, RecordError> {
        let path = self.file(content);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(source) => return Err(RecordError::Read { path, source }),
        };
        let skills = |line: &str| line.split_whitespace().map(str::to_owned).collect();
        Ok(text.lines().map(skills).collect())
    }

    fn file(&self, content: &Content) -> PathBuf {
        let key = format!("{}\n{}", content.blob().as_str(), content.path());
        let name = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()).to_string();
        self.folder.join(&name[..2]).join(name)
    }

    /// Remove each record untouched for [`KEPT`], at most once in [`SWEPT`]. One that stays
    /// behind costs nothing, so a failure is nobody's.
    fn sweep(&self) {
        let now = SystemTime::now();
        let age = |file: &Path| {
            let changed = fs::metadata(file).and_then(|file| file.modified()).ok()?;
            now.duration_since(changed).ok()
        };
        let swept = self.folder.join("swept");
        if swept.exists() && age(&swept).is_none_or(|age| age < SWEPT) {
            return;
        }
        let _ = File::create(&swept);
        let entries = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten();
        for folder in entries(&self.folder) {
            for record in entries(&folder.path()) {
                if age(&record.path()).is_some_and(|age| age > KEPT) {
                    let _ = fs::remove_file(record.path());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
