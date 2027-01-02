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
    /// One that can't be recorded leaves the rest recorded, and the first such is the error.
    pub fn add(&self, contents: &[Content], skills: &BTreeSet<String>) -> Result<(), RecordError> {
        if contents.is_empty() {
            return Ok(());
        }
        // No skill's name has a space in it.
        let names: Vec<&str> = skills.iter().map(String::as_str).collect();
        let shipment = names.join(" ") + "\n";
        let mut failure = None;
        for content in contents {
            let shipments = self.shipments(content).unwrap_or_default();
            let path = self.file(content);
            let written = fs::create_dir_all(path.parent().unwrap_or(&self.folder))
                .and_then(|()| OpenOptions::new().create(true).append(true).open(&path))
                .and_then(|mut file| {
                    if shipments.contains(skills) {
                        return file.set_modified(SystemTime::now());
                    }
                    // In one write, so that two agents' shipments stay two lines.
                    file.write_all(shipment.as_bytes())
                });
            if let Err(source) = written {
                failure.get_or_insert(RecordError::Write { path, source });
            }
        }
        self.sweep();
        failure.map_or(Ok(()), Err)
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
mod tests {
    use super::*;
    use crate::domain::forge::Oid;

    fn content(path: &str, blob: char) -> Content {
        let blob = Oid::parse(&blob.to_string().repeat(40)).unwrap();
        Content::new(path.to_owned(), blob)
    }

    fn skills(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn each_shipment_of_one_content_is_read_back_and_no_other_content_s() {
        let state = tempfile::tempdir().unwrap();
        let records = Records::of(state.path());
        let report = content("src/report.rs", 'a');

        assert_eq!(records.shipments(&report).unwrap(), Vec::new());
        records
            .add(
                &[report.clone(), content("README.md", 'b')],
                &skills(&["rust:naming", "dev:comments"]),
            )
            .unwrap();
        records
            .add(std::slice::from_ref(&report), &skills(&[]))
            .unwrap();

        assert_eq!(
            Records::of(state.path()).shipments(&report).unwrap(),
            [skills(&["dev:comments", "rust:naming"]), skills(&[])]
        );
        for other in [content("src/report.rs", 'b'), content("src/other.rs", 'a')] {
            assert_eq!(records.shipments(&other).unwrap(), Vec::new(), "{other:?}");
        }
    }

    #[test]
    fn a_content_that_can_t_be_recorded_leaves_the_rest_recorded() {
        let state = tempfile::tempdir().unwrap();
        let records = Records::of(state.path());
        let (bad, good) = (content("bad.rs", 'a'), content("good.rs", 'b'));
        fs::create_dir_all(records.file(&bad)).unwrap();

        let added = records.add(&[bad.clone(), good.clone()], &skills(&["a:b"]));

        let Err(RecordError::Write { path, .. }) = added else {
            panic!("the first can't be written: {added:?}");
        };
        assert_eq!(path, records.file(&bad));
        assert_eq!(records.shipments(&good).unwrap(), [skills(&["a:b"])]);
    }

    #[test]
    fn a_record_untouched_for_ninety_days_goes_once_a_day() {
        let state = tempfile::tempdir().unwrap();
        let records = Records::of(state.path());
        let (old, new) = (content("old.rs", 'a'), content("new.rs", 'b'));
        let again = content("again.rs", 'c');
        let date = |file: &Path, age| {
            let file = File::options().append(true).open(file).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
        };
        let day = Duration::from_hours(24);
        records
            .add(
                &[old.clone(), new.clone(), again.clone()],
                &skills(&["a:b"]),
            )
            .unwrap();
        date(&records.file(&old), 91 * day);
        date(&records.file(&again), 91 * day);

        records
            .add(std::slice::from_ref(&new), &skills(&[]))
            .unwrap();
        assert_eq!(records.shipments(&old).unwrap().len(), 1, "swept today");

        records
            .add(std::slice::from_ref(&again), &skills(&["a:b"]))
            .unwrap();
        date(&records.folder.join("swept"), 2 * day);
        records
            .add(std::slice::from_ref(&new), &skills(&[]))
            .unwrap();
        assert_eq!(records.shipments(&old).unwrap(), Vec::new());
        assert_eq!(records.shipments(&new).unwrap().len(), 2);
        assert_eq!(records.shipments(&again).unwrap(), [skills(&["a:b"])]);
    }
}
