//! A clone's memory notes on disk: one Markdown file each beside the index every agent reads, and
//! the archive of the notes that left. Every session of the clone shares them.

/// Claude's memory notes, its own and TJ's.
pub mod claude;
pub mod session;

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
    escape::StrExt as _,
    folders::{PathExt as _, UnknownError},
    worktree::{GitError, Worktree},
};

/// Where TJ keeps a clone's own files, in its Git folder.
const CLONE: &str = "tjentic";
/// The folder of everything TJ keeps for the notes.
const ROOT: &str = "memory";
/// What names the notes of a folder outside Git, by its path.
const FOLDERS: Uuid = Uuid::from_u128(0x7c1d_52a6_3b0e_4f7a_9d18_60e4_c2b5_7f93);

/// A file or folder of the notes couldn't be read.
#[derive(Debug, Error)]
#[error("cannot read {}", .path.display())]
pub struct ReadError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// A file or folder of the notes couldn't be written or moved.
#[derive(Debug, Error)]
#[error("cannot write {}", .path.display())]
pub struct ChangeError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// Another session's change to the notes couldn't be waited for.
#[derive(Debug, Error)]
#[error("cannot lock the memory notes with {}", .path.display())]
pub struct LockError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// The memory notes an agent keeps itself for a repository, without TJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The agent's product name.
    pub(crate) product: &'static str,
    /// The folder TJ copies its own from, if it has one.
    pub(crate) folder: Option<PathBuf>,
    /// The notes TJ can't copy, for you to copy.
    pub(crate) uncopied: Vec<Uncopied>,
}

/// Notes an agent may keep that TJ doesn't copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Uncopied {
    /// The repository's path is too long to tell its folder in `within` from another's.
    Unknown { within: PathBuf },
    /// The agent's settings name `folder` for them, which may hold more than notes.
    Named { folder: String },
}

/// The notes an agent keeps itself can't be told.
#[derive(Debug, Error)]
pub enum KeptError {
    /// Its profile isn't known.
    #[error(transparent)]
    Profile(#[from] UnknownError),
    /// Its settings, which may name them, couldn't be read.
    #[error("cannot look for the memory notes {product} keeps for this repository")]
    Named {
        /// The agent's product name.
        product: &'static str,
        /// Why.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl ReadError {
    /// What makes the error of reading `path`.
    fn of(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_path_buf();
        |source| Self { path, source }
    }
}

impl ChangeError {
    /// What makes the error of writing `path`.
    fn of(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_path_buf();
        |source| Self { path, source }
    }
}

/// The notes' folder couldn't be made.
#[derive(Debug, Error)]
pub enum PrepareError {
    /// What is there, or what is to be copied, couldn't be read.
    #[error(transparent)]
    Read(ReadError),
    /// The folder or a copy couldn't be written.
    #[error(transparent)]
    Change(ChangeError),
    /// The notes couldn't be held.
    #[error(transparent)]
    Lock(LockError),
    /// A copy doesn't hold what its original does.
    #[error("the copy of {} differs from it", .0.display())]
    Differs(PathBuf),
}

/// A note wasn't saved on disk.
#[derive(Debug, Error)]
pub enum SaveError {
    /// The notes there couldn't be read.
    #[error(transparent)]
    Read(ReadError),
    /// The note, its earlier version or the index couldn't be written.
    #[error(transparent)]
    Change(ChangeError),
    /// The notes couldn't be held.
    #[error(transparent)]
    Lock(LockError),
}

/// A note wasn't moved to the archive.
#[derive(Debug, Error)]
pub enum ArchiveError {
    /// The notes there couldn't be read.
    #[error(transparent)]
    Read(ReadError),
    /// The note or the index couldn't be written.
    #[error(transparent)]
    Change(ChangeError),
    /// The notes couldn't be held.
    #[error(transparent)]
    Lock(LockError),
}

/// What the first start in a clone copied from a client's own notes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    /// How many files.
    pub files: usize,
    /// What wasn't copied: a link, which is never followed, a file that isn't Markdown, and a
    /// folder that holds these notes.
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
    pub fn notes(&self) -> PathBuf {
        self.root.join("notes")
    }

    /// Whether the notes' folder was made. An empty one wasn't: a client given it while TJ
    /// couldn't make it may leave one, which is filled then.
    pub fn made(&self) -> Result<bool, ReadError> {
        let notes = self.notes();
        match fs::read_dir(&notes) {
            Ok(mut entries) => Ok(entries.next().is_some()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(ReadError::of(&notes)(error)),
        }
    }

    /// Make the notes' folder where there is none yet, with a copy of the Markdown files in
    /// `own`, the folder of the notes a client kept for this repository, whose originals stay as
    /// they are, and an index, empty when nothing gives one. The folder appears only once every copy matches its original, so a
    /// start that is cut short copies again. `None` when the folder was made already.
    pub fn prepare(&self, own: Option<&Path>) -> Result<Option<Copied>, PrepareError> {
        // Looked at first, so a folder that is there is used where nothing can be written.
        if self.made().map_err(PrepareError::Read)? {
            return Ok(None);
        }
        self.root
            .create_private()
            .map_err(ChangeError::of(&self.root))
            .map_err(PrepareError::Change)?;
        let _held = self.lock().map_err(PrepareError::Lock)?;
        if self.made().map_err(PrepareError::Read)? {
            return Ok(None);
        }
        let notes = self.notes();
        let staging = tempfile::Builder::new()
            .prefix(".copying-")
            .tempdir_in(&self.root)
            .map_err(ChangeError::of(&self.root))
            .map_err(PrepareError::Change)?;
        let mut copied = Copied::default();
        if let Some(own) = own {
            // A link could lead anywhere, and a folder that holds these notes would be copied
            // into itself.
            if own.is_symlink() || self.is_inside(own) {
                copied.left_out.push(own.to_path_buf());
            } else {
                copy(own, staging.path(), &mut copied)?;
            }
        }
        let index = staging.path().join(INDEX);
        if !index.exists() {
            fs::write(&index, "")
                .map_err(ChangeError::of(&index))
                .map_err(PrepareError::Change)?;
        }
        // An empty folder goes first, as Windows renames over none.
        match fs::remove_dir(&notes) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => fs::rename(staging.path(), &notes),
        }
        .map_err(ChangeError::of(&notes))
        .map_err(PrepareError::Change)?;
        // Moved into place: nothing is left for the guard to remove.
        let _ = staging.keep();
        Ok(Some(copied))
    }

    /// Whether these notes are kept in `folder`, however either path is spelled.
    fn is_inside(&self, folder: &Path) -> bool {
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        real(&self.root).starts_with(real(folder))
    }

    /// What a session is told of these notes, after `checked` was found, without their index.
    pub fn briefing(&self, checked: Checked) -> Briefing {
        Briefing {
            root: self.root.clone(),
            notes: self.notes(),
            index: String::new(),
            checked,
        }
    }

    /// The index, empty when there is none.
    pub fn index(&self) -> Result<String, ReadError> {
        let path = self.notes().join(INDEX);
        match fs::read(&path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(ReadError::of(&path)(error)),
        }
    }

    /// Replace the index with `lines`.
    fn write_index(&self, lines: &[String]) -> Result<(), ChangeError> {
        let mut text = lines.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        replace(&self.notes().join(INDEX), &text)
    }

    /// Hold the notes, waiting for another session's change to them.
    fn lock(&self) -> Result<File, LockError> {
        let path = self.root.join(".lock");
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .and_then(|file| file.lock().map(|()| file))
            .map_err(|source| LockError { path, source })
    }

    /// Each note's file, relative to the notes, in order.
    fn files(&self) -> Result<Vec<PathBuf>, ReadError> {
        let mut files = Vec::new();
        list(&self.notes(), Path::new(""), &mut files)?;
        files.sort();
        Ok(files)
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
    fn place(&self, file: &Path, at: DateTime<Utc>) -> Result<PathBuf, ChangeError> {
        let day = self.root.join("archive").join(at.date_naive().to_string());
        let folder = file.parent().map_or(day.clone(), |parent| day.join(parent));
        folder.create_private().map_err(ChangeError::of(&folder))?;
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
    type ListError = ReadError;
    type SaveError = SaveError;
    type ArchiveError = ArchiveError;

    fn list(&self) -> Result<Vec<Held>, ReadError> {
        Ok(self
            .files()?
            .into_iter()
            .map(|file| self.held(file))
            .collect())
    }

    fn save(&self, note: &Note, at: DateTime<Utc>) -> Result<PathBuf, SaveError> {
        let _held = self.lock().map_err(SaveError::Lock)?;
        let files = self.files().map_err(SaveError::Read)?;
        let named = PathBuf::from(format!("{}.md", note.name().as_str()));
        // A name ignores case, as file names do on Windows and macOS.
        let file = match files
            .iter()
            .find(|file| file.as_os_str().eq_ignore_ascii_case(&named))
        {
            Some(other) if !files.contains(&named) => other.clone(),
            _ => named,
        };
        let path = self.notes().join(&file);
        if path.is_file() {
            // A copy, so the note is never missing from both places.
            let earlier = self.place(&file, at).map_err(SaveError::Change)?;
            fs::copy(&path, &earlier)
                .map_err(ChangeError::of(&earlier))
                .map_err(SaveError::Change)?;
        }
        replace(&path, &render(note, at)).map_err(SaveError::Change)?;
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        // As a session is to read it, with nothing a person couldn't see.
        let line = format!("- [{name}]({name}.md) — {}", note.description().visible());
        let index = self.index().map_err(SaveError::Read)?;
        let mut lines: Vec<String> = index.lines().map(str::to_owned).collect();
        match lines.iter().position(|line| line.lists(&file, &files)) {
            Some(at) => lines[at] = line,
            None => lines.push(line),
        }
        self.write_index(&lines).map_err(SaveError::Change)?;
        Ok(path)
    }

    fn archive(&self, note: &Held, at: DateTime<Utc>) -> Result<Option<PathBuf>, ArchiveError> {
        let _held = self.lock().map_err(ArchiveError::Lock)?;
        // Another session may have moved it, or given it another replacement, since.
        if self.held(note.file.clone()) != *note {
            return Ok(None);
        }
        // The line goes first: a move cut short leaves a note the next check moves again.
        let files = self.files().map_err(ArchiveError::Read)?;
        let index = self.index().map_err(ArchiveError::Read)?;
        let kept: Vec<String> = index
            .lines()
            .filter(|line| !line.lists(&note.file, &files))
            .map(str::to_owned)
            .collect();
        if kept.len() < index.lines().count() {
            self.write_index(&kept).map_err(ArchiveError::Change)?;
        }
        let from = self.notes().join(&note.file);
        let to = self.place(&note.file, at).map_err(ArchiveError::Change)?;
        fs::rename(&from, &to)
            .map_err(ChangeError::of(&to))
            .map_err(ArchiveError::Change)?;
        Ok(Some(to))
    }
}

/// A file that may be one of the notes'.
#[ext(PathExt)]
impl Path {
    /// Whether its name says it is Markdown.
    fn is_markdown(&self) -> bool {
        self.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    }
}

/// Text of the notes' own files.
#[ext(StrExt)]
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

    /// Whether this line of the index is the entry of the note in `file`, one of `notes`: its
    /// own link, the first in it, names that file. Case is ignored, as file names are on
    /// Windows and macOS, unless the link is exactly another note's.
    fn lists(&self, file: &Path, notes: &[PathBuf]) -> bool {
        let Some((_, link)) = self.split_once("](") else {
            return false;
        };
        let link = link.strip_prefix("./").unwrap_or(link);
        let names = |note: &Path, link: &str, fold: fn(&str) -> String| {
            let parts: Vec<_> = note
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            link.starts_with(&fold(&format!("{})", parts.join("/"))))
        };
        names(file, link, str::to_owned)
            || (names(file, &link.to_lowercase(), str::to_lowercase)
                && !notes.iter().any(|note| names(note, link, str::to_owned)))
    }
}

/// `note`'s file, as the clients write theirs, with what replaces it.
fn render(note: &Note, at: DateTime<Utc>) -> String {
    // JSON's strings are YAML's too, so a description can hold any character.
    let description = serde_json::Value::from(note.description().visible());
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
fn replace(path: &Path, text: &str) -> Result<(), ChangeError> {
    let mut file = AtomicWriteFile::open(path).map_err(ChangeError::of(path))?;
    file.write_all(text.as_bytes())
        .map_err(ChangeError::of(path))?;
    file.commit().map_err(ChangeError::of(path))
}

/// Add to `found` each note in `folder` of `notes`, and in the folders in it, but no index.
fn list(notes: &Path, folder: &Path, found: &mut Vec<PathBuf>) -> Result<(), ReadError> {
    let path = notes.join(folder);
    for entry in fs::read_dir(&path).map_err(ReadError::of(&path))? {
        let entry = entry.map_err(ReadError::of(&path))?;
        let file = folder.join(entry.file_name());
        let kind = entry.file_type().map_err(ReadError::of(&entry.path()))?;
        if kind.is_dir() {
            list(notes, &file, found)?;
        } else if file.is_markdown() && file.file_name() != Some(OsStr::new(INDEX)) {
            found.push(file);
        }
    }
    Ok(())
}

/// Copy the Markdown files under `from` into the folder `to`, checking each copy against its
/// original, and count them in `copied`. No link is followed, so nothing outside `from` is read.
fn copy(from: &Path, to: &Path, copied: &mut Copied) -> Result<(), PrepareError> {
    let read = |path: &Path| {
        fs::read(path)
            .map_err(ReadError::of(path))
            .map_err(PrepareError::Read)
    };
    let listed = |error| PrepareError::Read(ReadError::of(from)(error));
    for entry in fs::read_dir(from).map_err(listed)? {
        let entry = entry.map_err(listed)?;
        let original = entry.path();
        let copy_of_it = to.join(entry.file_name());
        let written_to = |error| PrepareError::Change(ChangeError::of(&copy_of_it)(error));
        // The entry's own kind, which for a link is neither a folder nor a file.
        let kind = entry
            .file_type()
            .map_err(ReadError::of(&original))
            .map_err(PrepareError::Read)?;
        if kind.is_dir() {
            fs::create_dir(&copy_of_it).map_err(written_to)?;
            copy(&original, &copy_of_it, copied)?;
        } else if kind.is_file() && original.is_markdown() {
            let bytes = read(&original)?;
            fs::write(&copy_of_it, &bytes).map_err(written_to)?;
            // The original is read again, in case a client was writing it.
            if read(&copy_of_it)? != read(&original)? {
                return Err(PrepareError::Differs(original));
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

    /// The index's lines, and the notes' files.
    fn held(folder: &Folder) -> (Vec<String>, Vec<PathBuf>) {
        let index = fs::read_to_string(folder.notes().join(INDEX)).unwrap();
        let files = folder.list().unwrap();
        (
            index.lines().map(str::to_owned).collect(),
            files.into_iter().map(|note| note.file).collect(),
        )
    }

    /// Write the note `file` as a script would.
    fn written(folder: &Folder, file: &str) {
        let text = format!("---\nreplaced_by: {ISSUE}\n---\n");
        fs::write(folder.notes().join(file), text).unwrap();
    }

    #[test]
    fn a_line_that_links_another_note_is_only_its_own_note_s() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();
        written(&folder, "style.md");
        let style = "- [style](style.md) — Prefer tabs; see [format](tabs.md)";
        fs::write(folder.notes().join(INDEX), format!("{style}\n")).unwrap();

        folder.save(&note("first"), at()).unwrap();

        let tabs = "- [tabs](tabs.md) — Use tabs: \"always\"";
        assert_eq!(held(&folder).0, [style, tabs]);
        let listed = folder.list().unwrap().pop().unwrap();
        folder.archive(&listed, at()).unwrap();
        assert_eq!(held(&folder).0, [style]);
    }

    #[test]
    fn saving_a_name_that_differs_only_in_case_replaces_that_note() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();
        written(&folder, "Tabs.md");
        let line = "- [Tabs](Tabs.md) — as it was";
        fs::write(folder.notes().join(INDEX), format!("{line}\n")).unwrap();

        folder.save(&note("second"), at()).unwrap();

        let (lines, files) = held(&folder);
        assert_eq!(lines, ["- [Tabs](Tabs.md) — Use tabs: \"always\""]);
        assert_eq!(files, [Path::new("Tabs.md")]);
    }

    /// Only a file system that keeps case can hold both, as a script or a copy may leave them.
    #[cfg(target_os = "linux")]
    #[test]
    fn archiving_a_note_keeps_the_line_of_one_whose_name_differs_only_in_case() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();
        written(&folder, "Tabs.md");
        written(&folder, "tabs.md");
        let line = "- [tabs](tabs.md) — the current one";
        fs::write(folder.notes().join(INDEX), format!("{line}\n")).unwrap();
        let listed = folder.list().unwrap().remove(0);

        folder.archive(&listed, at()).unwrap();

        assert_eq!(held(&folder).0, [line]);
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
    fn a_folder_a_client_left_empty_is_still_given_the_client_s_own_notes() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("own");
        fs::create_dir(&own).unwrap();
        fs::write(own.join("old.md"), "old").unwrap();
        let folder = folder(&root);
        fs::create_dir_all(folder.notes()).unwrap();
        assert!(!folder.made().unwrap());

        let copied = folder.prepare(Some(&own)).unwrap().unwrap();

        assert_eq!(copied.files, 1);
        assert_eq!(folder.files().unwrap(), [Path::new("old.md")]);
        assert!(folder.made().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_among_a_client_s_own_notes_is_not_followed() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("secret.md"), "secret").unwrap();
        let own = root.path().join("own");
        fs::create_dir(&own).unwrap();
        symlink(&elsewhere, own.join("folder")).unwrap();
        symlink(elsewhere.join("secret.md"), own.join("file.md")).unwrap();
        let folder = folder(&root);

        let mut copied = folder.prepare(Some(&own)).unwrap().unwrap();

        copied.left_out.sort();
        assert_eq!(copied.left_out, [own.join("file.md"), own.join("folder")]);
        assert_eq!(copied.files, 0);
        assert_eq!(folder.files().unwrap(), Vec::<PathBuf>::new());

        // Nor is the folder itself, where it is one.
        let linked = root.path().join("linked");
        symlink(&elsewhere, &linked).unwrap();
        let other = Folder {
            root: root.path().join("other"),
        };

        let copied = other.prepare(Some(&linked)).unwrap().unwrap();

        assert_eq!((copied.files, copied.left_out), (0, vec![linked]));
    }

    #[test]
    fn only_markdown_files_are_copied_from_a_client_s_own_notes() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("own");
        fs::create_dir(&own).unwrap();
        fs::write(own.join("old.MD"), "old").unwrap();
        fs::write(own.join("key.pem"), "secret").unwrap();
        let folder = folder(&root);

        let copied = folder.prepare(Some(&own)).unwrap().unwrap();

        assert_eq!(
            (copied.files, copied.left_out),
            (1, vec![own.join("key.pem")])
        );
        assert!(!folder.notes().join("key.pem").exists());
    }

    #[test]
    fn a_folder_that_holds_the_notes_is_not_copied_into_itself() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("old.md"), "old").unwrap();
        let folder = folder(&root);

        let copied = folder.prepare(Some(root.path())).unwrap().unwrap();

        assert_eq!(
            (copied.files, copied.left_out),
            (0, vec![root.path().to_path_buf()])
        );
    }

    #[test]
    fn a_saved_description_shows_what_would_hide_or_reorder_it() {
        let root = tempfile::tempdir().unwrap();
        let folder = folder(&root);
        folder.prepare(None).unwrap();
        let note = Note::new(
            Name::parse("tabs").unwrap(),
            Kind::Feedback,
            "Use \u{202e}tabs",
            "text",
            Replacement::parse(ISSUE).unwrap(),
        )
        .unwrap();

        let path = folder.save(&note, at()).unwrap();

        assert_eq!(
            folder.index().unwrap(),
            "- [tabs](tabs.md) — Use \\u{202e}tabs\n"
        );
        let saved = fs::read_to_string(path).unwrap();
        assert!(!saved.contains('\u{202e}'), "{saved}");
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
