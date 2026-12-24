//! A clone's memory notes on disk: one Markdown file each beside the index both clients read, and
//! the archive of the notes that left. Every session of the clone shares them.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use atomic_write_file::AtomicWriteFile;
use chrono::{DateTime, SecondsFormat, Utc};
use easy_ext::ext;
use thiserror::Error;
use uuid::Uuid;

use crate::{
    domain::note::{
        Briefing, Checked, Held, INDEX, Note, REPLACED_BY, Replacement, UnnamedError, ports,
    },
    folders::PathExt as _,
    worktree::{GitError, Worktree},
};

/// Where TJ keeps a clone's own files, in its Git folder.
const CLONE: &str = "tjentic";
/// The folder of everything TJ keeps for the notes.
const ROOT: &str = "memory";
/// What names the notes of a folder outside Git, by its path.
const FOLDERS: Uuid = Uuid::from_u128(0x7c1d_52a6_3b0e_4f7a_9d18_60e4_c2b5_7f93);

/// The notes couldn't be read or changed.
#[derive(Debug, Error)]
pub enum FileError {
    /// Another session's change couldn't be waited for.
    #[error("cannot lock the memory notes with {}", .path.display())]
    Lock {
        /// The lock's file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A file or folder couldn't be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A file or folder couldn't be written or moved.
    #[error("cannot write {}", .path.display())]
    Write {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A copy doesn't hold what its original does.
    #[error("the copy of {} differs from it", .0.display())]
    Differs(PathBuf),
}

impl FileError {
    /// What makes a [`FileError::Read`] of `path`.
    fn read(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_path_buf();
        |source| Self::Read { path, source }
    }

    /// What makes a [`FileError::Write`] of `path`.
    fn write(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_path_buf();
        |source| Self::Write { path, source }
    }
}

/// What the first start in a clone copied from a client's own notes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    /// How many files.
    pub files: usize,
    /// What wasn't copied, since it is no file of the notes' own: a link to a folder, say.
    pub left_out: Vec<PathBuf>,
}

/// A clone's notes, their index and their archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    root: PathBuf,
}

impl Folder {
    /// The notes of `worktree`'s clone, which its worktrees share, or, outside Git, those of
    /// `directory`, under TJ's `state` folder.
    pub fn of(
        worktree: Option<&Worktree>,
        directory: &Path,
        state: &Path,
    ) -> Result<Self, GitError> {
        let root = if let Some(worktree) = worktree {
            worktree.common_dir()?.join(CLONE).join(ROOT)
        } else {
            let directory =
                dunce::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
            let key = Uuid::new_v5(&FOLDERS, directory.to_string_lossy().as_bytes());
            state.join(ROOT).join(key.simple().to_string())
        };
        Ok(Self { root })
    }

    /// The folder of the notes and their index.
    fn notes(&self) -> PathBuf {
        self.root.join("notes")
    }

    /// Make the notes' folder where there is none yet, with a copy of `own`, the notes a client
    /// kept for this repository, whose originals stay as they are. The folder appears only once
    /// every copy matches its original, so a start that is cut short copies again. `None` when
    /// the folder was there already.
    pub fn prepare(&self, own: Option<&Path>) -> Result<Option<Copied>, FileError> {
        self.root
            .create_private()
            .map_err(FileError::write(&self.root))?;
        let _held = self.lock()?;
        let notes = self.notes();
        if notes.is_dir() {
            return Ok(None);
        }
        let staging = tempfile::Builder::new()
            .prefix(".copying-")
            .tempdir_in(&self.root)
            .map_err(FileError::write(&self.root))?;
        let mut copied = Copied::default();
        if let Some(own) = own {
            copy(own, staging.path(), &mut copied)?;
        }
        fs::rename(staging.path(), &notes).map_err(FileError::write(&notes))?;
        // Moved into place: nothing is left for the guard to remove.
        let _ = staging.keep();
        Ok(Some(copied))
    }

    /// What a session is told of these notes, after `checked` was found.
    pub fn briefing(&self, checked: Checked) -> Result<Briefing, FileError> {
        Ok(Briefing {
            root: self.root.clone(),
            notes: self.notes(),
            index: self.index()?,
            checked,
        })
    }

    /// The index, empty when there is none.
    fn index(&self) -> Result<String, FileError> {
        let path = self.notes().join(INDEX);
        match fs::read(&path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(FileError::read(&path)(error)),
        }
    }

    /// Replace the index with `lines`.
    fn write_index(&self, lines: &[String]) -> Result<(), FileError> {
        let mut text = lines.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        replace(&self.notes().join(INDEX), &text)
    }

    /// Hold the notes, waiting for another session's change to them.
    fn lock(&self) -> Result<File, FileError> {
        let path = self.root.join(".lock");
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .and_then(|file| file.lock().map(|()| file))
            .map_err(|source| FileError::Lock { path, source })
    }

    /// The note in `file`, relative to the notes.
    fn held(&self, file: PathBuf) -> Held {
        let replacement = fs::read(self.notes().join(&file))
            .map_err(|error| UnnamedError::Unreadable(error.to_string()))
            .and_then(|bytes| {
                String::from_utf8(bytes)
                    .map_err(|_| UnnamedError::Unreadable("it isn't UTF-8".to_owned()))
            })
            .and_then(|text| text.replacement());
        Held { file, replacement }
    }

    /// Where the archive keeps `file` when it leaves on the day of `at`: under its own name, or
    /// a numbered one when that day already has one.
    fn place(&self, file: &Path, at: DateTime<Utc>) -> Result<PathBuf, FileError> {
        let day = self.root.join("archive").join(at.date_naive().to_string());
        let folder = file.parent().map_or(day.clone(), |parent| day.join(parent));
        folder.create_private().map_err(FileError::write(&folder))?;
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let mut place = folder.join(format!("{stem}.md"));
        let mut number = 2;
        // The lock is held, so nothing takes the name between this look and the move.
        while place.symlink_metadata().is_ok() {
            place = folder.join(format!("{stem}-{number}.md"));
            number += 1;
        }
        Ok(place)
    }
}

impl ports::Notes for Folder {
    type Error = FileError;

    fn list(&self) -> Result<Vec<Held>, FileError> {
        let notes = self.notes();
        let mut files = Vec::new();
        list(&notes, Path::new(""), &mut files)?;
        files.sort();
        Ok(files.into_iter().map(|file| self.held(file)).collect())
    }

    fn save(&self, note: &Note, at: DateTime<Utc>) -> Result<PathBuf, FileError> {
        let _held = self.lock()?;
        let file = PathBuf::from(format!("{}.md", note.name().as_str()));
        let path = self.notes().join(&file);
        if path.is_file() {
            // A copy, so the note is never missing from both places.
            let earlier = self.place(&file, at)?;
            fs::copy(&path, &earlier).map_err(FileError::write(&earlier))?;
        }
        replace(&path, &render(note, at))?;
        let line = format!(
            "- [{name}]({name}.md) — {}",
            note.description(),
            name = note.name().as_str()
        );
        let mut lines: Vec<String> = self.index()?.lines().map(str::to_owned).collect();
        match lines.iter().position(|line| line.lists(&file)) {
            Some(at) => lines[at] = line,
            None => lines.push(line),
        }
        self.write_index(&lines)?;
        Ok(path)
    }

    fn archive(&self, note: &Held, at: DateTime<Utc>) -> Result<Option<PathBuf>, FileError> {
        let _held = self.lock()?;
        // Another session may have moved it, or given it another replacement, since.
        if self.held(note.file.clone()) != *note {
            return Ok(None);
        }
        // The line goes first: a move cut short leaves a note the next check moves again.
        let index = self.index()?;
        let kept: Vec<String> = index
            .lines()
            .filter(|line| !line.lists(&note.file))
            .map(str::to_owned)
            .collect();
        if kept.len() < index.lines().count() {
            self.write_index(&kept)?;
        }
        let from = self.notes().join(&note.file);
        let to = self.place(&note.file, at)?;
        fs::rename(&from, &to).map_err(FileError::write(&to))?;
        Ok(Some(to))
    }
}

/// Text of the notes' own files.
#[ext(NoteText)]
impl str {
    /// What replaces the note this is. Its frontmatter is searched by line, not read as YAML:
    /// the clients write descriptions YAML refuses, such as one with an unquoted `: `.
    fn replacement(&self) -> Result<Replacement, UnnamedError> {
        let mut lines = self.trim_start_matches('\u{feff}').lines();
        if lines.next() != Some("---") {
            return Err(UnnamedError::Missing);
        }
        let named = lines
            .take_while(|line| *line != "---")
            .find_map(|line| {
                line.trim()
                    .strip_prefix(REPLACED_BY)?
                    .trim_start()
                    .strip_prefix(':')
            })
            .map(|value| value.trim().trim_matches(['"', '\'']))
            .filter(|value| !value.is_empty())
            .ok_or(UnnamedError::Missing)?;
        Replacement::parse(named).map_err(UnnamedError::Invalid)
    }

    /// Whether this line of the index links to the note in `file`.
    fn lists(&self, file: &Path) -> bool {
        let link = file
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        // Without case, as file names are on Windows and macOS.
        let line = self.to_lowercase();
        let link = link.to_lowercase();
        line.contains(&format!("]({link})")) || line.contains(&format!("](./{link})"))
    }
}

/// `note`'s file, as the clients write theirs, with what replaces it.
fn render(note: &Note, at: DateTime<Utc>) -> String {
    // JSON's strings are YAML's too, so a description can hold any character.
    let description = serde_json::Value::from(note.description());
    format!(
        "---\nname: {}\ndescription: {description}\nmetadata:\n  type: {}\n  {REPLACED_BY}: \
         {}\n  modified: {}\n---\n\n{}\n",
        note.name().as_str(),
        note.kind().as_str(),
        note.replacement(),
        at.to_rfc3339_opts(SecondsFormat::Secs, true),
        note.text()
    )
}

/// Put `text` in the file `path` whole, or leave it as it was.
fn replace(path: &Path, text: &str) -> Result<(), FileError> {
    let mut file = AtomicWriteFile::open(path).map_err(FileError::write(path))?;
    file.write_all(text.as_bytes())
        .map_err(FileError::write(path))?;
    file.commit().map_err(FileError::write(path))
}

/// Add to `found` each note in `folder` of `notes`, and in the folders in it, but no index.
fn list(notes: &Path, folder: &Path, found: &mut Vec<PathBuf>) -> Result<(), FileError> {
    let path = notes.join(folder);
    for entry in fs::read_dir(&path).map_err(FileError::read(&path))? {
        let entry = entry.map_err(FileError::read(&path))?;
        let file = folder.join(entry.file_name());
        let kind = entry.file_type().map_err(FileError::read(&entry.path()))?;
        if kind.is_dir() {
            list(notes, &file, found)?;
        } else if file
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
            && file.file_name() != Some(OsStr::new(INDEX))
        {
            found.push(file);
        }
    }
    Ok(())
}

/// Copy what `from` holds into the folder `to`, checking each copy against its original, and
/// count it in `copied`. A link to a file is copied as the file.
fn copy(from: &Path, to: &Path, copied: &mut Copied) -> Result<(), FileError> {
    for entry in fs::read_dir(from).map_err(FileError::read(from))? {
        let entry = entry.map_err(FileError::read(from))?;
        let original = entry.path();
        let copy_of_it = to.join(entry.file_name());
        let kind = entry.file_type().map_err(FileError::read(&original))?;
        if kind.is_dir() {
            fs::create_dir(&copy_of_it).map_err(FileError::write(&copy_of_it))?;
            copy(&original, &copy_of_it, copied)?;
        } else if original.is_file() {
            let bytes = fs::read(&original).map_err(FileError::read(&original))?;
            fs::write(&copy_of_it, &bytes).map_err(FileError::write(&copy_of_it))?;
            let written = fs::read(&copy_of_it).map_err(FileError::read(&copy_of_it))?;
            // The original is read again, in case a client was writing it.
            if written != fs::read(&original).map_err(FileError::read(&original))? {
                return Err(FileError::Differs(original));
            }
            copied.files += 1;
        } else {
            copied.left_out.push(original);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::note::{Kind, Name, ports::Notes as _};

    const ISSUE: &str = "https://github.com/paper/widget/issues/7";

    fn folder(root: &tempfile::TempDir) -> Folder {
        Folder {
            root: root.path().join("memory"),
        }
    }

    fn note(text: &str) -> Note {
        Note::new(
            Name::parse("tabs").unwrap(),
            Kind::Feedback,
            "Use tabs: \"always\"",
            text,
            Replacement::parse(ISSUE).unwrap(),
        )
        .unwrap()
    }

    fn at() -> DateTime<Utc> {
        "2026-12-24T09:00:00Z".parse().unwrap()
    }

    #[test]
    fn a_replacement_is_read_whatever_else_the_frontmatter_holds() {
        for text in [
            format!("---\nname: a\nreplaced_by: {ISSUE}\n---\nbody"),
            format!(
                "---\r\ndescription: one: two: [\r\nmetadata:\r\n  replaced_by: \"{ISSUE}\"\r\n---\r\n"
            ),
        ] {
            assert_eq!(text.replacement(), Ok(Replacement::parse(ISSUE).unwrap()));
        }
        for text in [
            String::new(),
            format!("replaced_by: {ISSUE}\n"),
            format!("---\nname: a\n---\nreplaced_by: {ISSUE}\n"),
            "---\nreplaced_by:\n---\n".to_owned(),
        ] {
            assert_eq!(text.replacement(), Err(UnnamedError::Missing), "{text}");
        }
        assert!(matches!(
            "---\nreplaced_by: the naming skill\n---\n".replacement(),
            Err(UnnamedError::Invalid(_))
        ));
    }

    #[test]
    fn saving_a_note_again_keeps_the_earlier_one_and_one_line_in_the_index() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();

        folder.save(&note("first"), at()).unwrap();
        folder.save(&note("second"), at()).unwrap();
        let path = folder.save(&note("third"), at()).unwrap();

        assert!(fs::read_to_string(path).unwrap().ends_with("\n\nthird\n"));
        assert_eq!(
            folder.index().unwrap(),
            "- [tabs](tabs.md) — Use tabs: \"always\"\n"
        );
        let day = root.path().join("memory/archive/2026-12-24");
        for (file, text) in [("tabs.md", "first"), ("tabs-2.md", "second")] {
            let earlier = fs::read_to_string(day.join(file)).unwrap();
            assert!(earlier.contains(text), "{earlier}");
        }
        assert_eq!(
            folder.list().unwrap(),
            [Held {
                file: PathBuf::from("tabs.md"),
                replacement: Ok(Replacement::parse(ISSUE).unwrap()),
            }]
        );
    }

    #[test]
    fn a_note_changed_since_it_was_listed_is_not_archived() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();
        folder.save(&note("first"), at()).unwrap();
        let mut listed = folder.list().unwrap().remove(0);
        listed.replacement =
            Ok(Replacement::parse("https://github.com/paper/widget/pull/1").unwrap());

        assert_eq!(folder.archive(&listed, at()).unwrap(), None);

        assert_eq!(folder.list().unwrap().len(), 1);
        assert!(folder.index().unwrap().contains("tabs.md"));
    }

    #[test]
    fn a_client_s_own_notes_are_copied_once_and_left_as_they_were() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("own");
        fs::create_dir_all(own.join("team")).unwrap();
        fs::write(own.join(INDEX), "- [Old](old.md) — old\n").unwrap();
        fs::write(own.join("old.md"), "old").unwrap();
        fs::write(own.join("team/shared.md"), "shared").unwrap();
        let folder = folder(&root);

        let copied = folder.prepare(Some(&own)).unwrap().unwrap();

        assert_eq!((copied.files, copied.left_out.len()), (3, 0));
        assert_eq!(folder.index().unwrap(), "- [Old](old.md) — old\n");
        let files: Vec<PathBuf> = folder
            .list()
            .unwrap()
            .into_iter()
            .map(|note| note.file)
            .collect();
        assert_eq!(files, [Path::new("old.md"), Path::new("team/shared.md")]);
        assert_eq!(fs::read_to_string(own.join("old.md")).unwrap(), "old");
        fs::write(own.join("later.md"), "later").unwrap();
        assert_eq!(folder.prepare(Some(&own)).unwrap(), None);
        assert_eq!(folder.list().unwrap().len(), 2);
    }
}
