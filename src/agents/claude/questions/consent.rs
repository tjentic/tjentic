//! Claude's own trust question, which it asks in a terminal for each repository, answered with
//! your yes to TJ.
//!
//! WORKAROUND(Claude Code 2.1.358, <https://code.claude.com/docs/en/permissions.md#what-runs-before-you-trust-a-folder>):
//! only its own file can say a folder is trusted. Remove when an argument or a setting can say it
//! for one session.
//!
//! Claude's sessions all write that file, and it holds the user's sign-in. To save, Claude makes
//! the folder `<file>.lock`, reads the file again, renames a new one over it and removes the
//! folder. It takes over a lock folder more than 10 seconds old. While another program holds the
//! lock, Claude 2.1.332 and 2.1.358 still make some saves without it, so holding it isn't enough.

use std::{
    collections::HashMap,
    fs,
    io::{self, Write as _},
    ops::Range,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};

use atomic_write_file::AtomicWriteFile;
use backon::{BlockingRetryable as _, ConstantBuilder};
use icu_properties::{CodePointMapData, props::CanonicalCombiningClass};
use serde_json::{json, value::RawValue};
use thiserror::Error;

use super::{TRUSTED, root, without_links};
use crate::{
    agents::trust::{CheckError, Trust},
    config::ErrorExt as _,
    folders::{NotUnicodeError, PathExt as _},
    worktree::Worktree,
};

/// How often a lock another program holds is tried again.
const POLL: Duration = Duration::from_millis(20);

/// How many times, about a second in all. Claude holds it for a few milliseconds.
const TRIES: usize = 50;

/// Claude wasn't told, and asks the user itself.
#[derive(Debug, Error)]
pub enum PassError {
    /// Where Claude keeps the answer couldn't be told.
    #[error(transparent)]
    Root(#[from] super::Error),
    /// Whether the user said yes to TJ couldn't be told.
    #[error(transparent)]
    Trust(#[from] CheckError),
    /// Claude's file holds paths as text.
    #[error(transparent)]
    Text(#[from] NotUnicodeError),
    /// Claude composes a letter and its accent into one character, and TJ can't.
    #[error("cannot tell how Claude writes {}", .0.display())]
    Decomposed(PathBuf),
    /// Claude's file isn't in the form TJ knows.
    #[error("{} isn't as Claude writes it", .path.display())]
    Form {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Claude's file couldn't be read or written, or its lock taken.
    #[error("cannot change {}", .path.display())]
    File {
        /// The file, or its lock.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Other programs kept writing the file, or took the lock over.
    #[error("{} kept changing", .0.display())]
    Busy(PathBuf),
}

/// Your yes to TJ, to pass on to Claude.
#[derive(Debug, Clone)]
pub struct Consent {
    /// The file where Claude records the user's answers.
    record: PathBuf,
    trust: Trust,
}

impl Consent {
    /// What `trust` holds, for the Claude whose record is the file `record`.
    pub fn new(record: &Path, trust: Trust) -> Self {
        Self {
            record: record.to_path_buf(),
            trust,
        }
    }

    /// Answer Claude's trust question for `folder`, where TJ may start an agent, when you said yes
    /// to the repository or folder Claude would ask about. Nothing is written where Claude has the
    /// answer or has no file yet.
    pub fn pass_on(&self, folder: &Path) -> Result<(), PassError> {
        let folder = without_links(folder)?;
        let worktree = Worktree::discover_if_in_git(&folder).map_err(super::Error::from)?;
        let root = root(&folder, worktree.as_ref())?;
        if !self.trust.agreed(&folder, &root)? {
            return Ok(());
        }
        let key = key(&root)?;
        if self.unanswered(&key)?.is_none() {
            return Ok(());
        }
        let lock = Lock::take(&self.record)?;
        for _ in 0..TRIES {
            let Some(change) = self.unanswered(&key)? else {
                return Ok(());
            };
            if self.make(&change, &lock)? {
                return Ok(());
            }
        }
        Err(PassError::Busy(self.record.clone()))
    }

    /// The change that answers for `key`, unless Claude has the answer or no file.
    fn unanswered(&self, key: &str) -> Result<Option<Change>, PassError> {
        let before = match fs::read_to_string(&self.record) {
            Ok(text) => text,
            Err(error) if error.is_absent() => return Ok(None),
            Err(source) => return Err(self.failed(source)),
        };
        Change::answering(before, key).map_err(|source| PassError::Form {
            path: self.record.clone(),
            source,
        })
    }

    /// Put `change` in place of the text it was made from, under `lock`. `false` when another
    /// program wrote the file meanwhile, and nothing was changed.
    fn make(&self, change: &Change, lock: &Lock) -> Result<bool, PassError> {
        let failed = |source| self.failed(source);
        // The user may keep the file elsewhere, behind a link that has to stay.
        let file = dunce::canonicalize(&self.record).map_err(failed)?;
        let mut new = AtomicWriteFile::open(&file).map_err(failed)?;
        new.write_all(change.after.as_bytes()).map_err(failed)?;
        // Slow, so it comes before the last look at the file.
        new.sync_all().map_err(failed)?;
        if !lock.is_held() {
            return Err(PassError::Busy(self.record.clone()));
        }
        if fs::read(&file).map_err(failed)? != change.before.as_bytes() {
            return Ok(false);
        }
        new.commit().map_err(failed)?;
        Ok(true)
    }

    fn failed(&self, source: io::Error) -> PassError {
        PassError::File {
            path: self.record.clone(),
            source,
        }
    }
}

/// How Claude names `root` in its file: with `/` on every platform, and in composed characters.
fn key(root: &Path) -> Result<String, PassError> {
    let text = root.text()?;
    let class = CodePointMapData::<CanonicalCombiningClass>::new();
    let jamo = '\u{1100}'..='\u{11ff}';
    if text.chars().any(|letter| {
        class.get(letter) != CanonicalCombiningClass::NotReordered || jamo.contains(&letter)
    }) {
        return Err(PassError::Decomposed(root.to_path_buf()));
    }
    Ok(if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    })
}

/// A new text for Claude's file, and the one it was made from.
#[derive(Debug, PartialEq, Eq)]
struct Change {
    before: String,
    after: String,
}

impl Change {
    /// Set `projects[key]`'s trust in `before`, and leave every other byte as it is. `None` when it
    /// is set already.
    fn answering(before: String, key: &str) -> serde_json::Result<Option<Self>> {
        let names = ["projects", key, TRUSTED];
        let mut value = before.trim_start_matches('\u{feff}').trim();
        for (depth, name) in names.into_iter().enumerate() {
            let fields: HashMap<String, &RawValue> = serde_json::from_str(value)?;
            if let Some(found) = fields.get(name) {
                value = found.get();
                continue;
            }
            let mut field = "true".to_owned();
            for (inner, name) in names[depth..].iter().enumerate().rev() {
                field = format!("{}: {field}", json!(name));
                if inner > 0 {
                    field = format!("{{{field}}}");
                }
            }
            if !fields.is_empty() {
                field.push(',');
            }
            let first = place(&before, value).start + 1;
            return Ok(Some(Self::replacing(before, first..first, &field)));
        }
        if value == "true" {
            return Ok(None);
        }
        let place = place(&before, value);
        Ok(Some(Self::replacing(before, place, "true")))
    }

    fn replacing(before: String, place: Range<usize>, with: &str) -> Self {
        let mut after = before.clone();
        after.replace_range(place, with);
        Self { before, after }
    }
}

/// Where in `text` its part `part` is.
fn place(text: &str, part: &str) -> Range<usize> {
    let start = part.as_ptr().addr() - text.as_ptr().addr();
    start..start + part.len()
}

/// Claude's lock on its file, which this process holds until it is dropped.
#[derive(Debug)]
struct Lock {
    folder: PathBuf,
    /// Its time of change, by which Claude too tells a lock from one that took its place.
    taken: SystemTime,
}

impl Lock {
    fn take(record: &Path) -> Result<Self, PassError> {
        let mut folder = record.as_os_str().to_owned();
        folder.push(".lock");
        let folder = PathBuf::from(folder);
        let failed = |source| PassError::File {
            path: folder.clone(),
            source,
        };
        (|| fs::create_dir(&folder))
            .retry(
                ConstantBuilder::new()
                    .with_delay(POLL)
                    .with_max_times(TRIES),
            )
            .sleep(thread::sleep)
            .when(|error| error.kind() == io::ErrorKind::AlreadyExists)
            .call()
            .map_err(failed)?;
        let taken = changed(&folder).map_err(failed)?;
        Ok(Self { folder, taken })
    }

    /// Whether no other program took it over, as Claude does when this process was suspended.
    fn is_held(&self) -> bool {
        changed(&self.folder).is_ok_and(|changed| changed == self.taken)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if self.is_held() {
            // Claude takes over one that stays.
            let _ = fs::remove_dir(&self.folder);
        }
    }
}

fn changed(folder: &Path) -> io::Result<SystemTime> {
    fs::metadata(folder)?.modified()
}

#[cfg(test)]
mod tests {
    use std::{process::Command, sync::mpsc};

    use serde_json::Value;

    use super::*;
    use crate::agents::claude::questions::Session;

    /// What Claude's file holds besides its projects, with a field no TJ knows.
    const OTHER: &str =
        "\"oauthAccount\": {\"b\": 1,   \"a\": 1e2},\n  \"later\": [\"\\u00e9\", 1.0]";

    /// A scratch user, whose Claude has a file without projects, and whose TJ is trusted nowhere.
    struct User {
        _root: tempfile::TempDir,
        root: PathBuf,
        record: PathBuf,
        trust: Trust,
    }

    impl User {
        fn new() -> Self {
            let scratch = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(scratch.path()).unwrap();
            let home = root.join("home");
            fs::create_dir(&home).unwrap();
            let record = root.join(".claude.json");
            fs::write(&record, format!("{{\n  {OTHER}\n}}\n")).unwrap();
            Self {
                _root: scratch,
                trust: Trust::new(&root.join("state"), Some(&home), ["CLAUDE.md"]),
                root,
                record,
            }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.root.join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn repository(&self, name: &str) -> PathBuf {
            let folder = self.folder(name);
            git(&folder, &["init", "-q"]);
            git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
            folder
        }

        /// Say yes to each question a start in `folder` asks, as `tj claude` does.
        fn say_yes(&self, folder: &Path) {
            for subject in self.trust.outstanding(folder).unwrap() {
                self.trust.record(&subject).unwrap();
            }
        }

        fn pass_on(&self, folder: &Path) -> Result<(), PassError> {
            Consent::new(&self.record, self.trust.clone()).pass_on(folder)
        }

        fn text(&self) -> String {
            fs::read_to_string(&self.record).unwrap()
        }

        /// The folders Claude's file says are trusted.
        fn trusted(&self) -> Vec<String> {
            let record: Value =
                serde_json::from_str(self.text().trim_start_matches('\u{feff}')).unwrap();
            let projects = record["projects"].as_object().cloned().unwrap_or_default();
            projects
                .into_iter()
                .filter(|(_, project)| project[TRUSTED] == true)
                .map(|(path, _)| path)
                .collect()
        }

        fn lock(&self) -> PathBuf {
            self.root.join(".claude.json.lock")
        }
    }

    fn git(folder: &Path, arguments: &[&str]) {
        let settings = [
            "user.name=t",
            "user.email=t@example.invalid",
            "protocol.file.allow=always",
        ];
        let status = Command::new("git")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .arg("-C")
            .arg(folder)
            .args(settings.iter().flat_map(|setting| ["-c", setting]))
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success(), "{arguments:?}");
    }

    /// `path` as Claude writes it.
    fn written(path: &Path) -> String {
        path.to_str().unwrap().replace('\\', "/")
    }

    /// The paths are those Claude Code 2.1.332 and 2.1.358 wrote themselves for these folders.
    #[test]
    fn claude_gets_the_answer_for_the_path_it_looks_up() {
        let user = User::new();
        let main = user.repository("main");
        let from = main.to_str().unwrap();
        git(&main, &["worktree", "add", "-q", "../linked"]);
        git(&user.root, &["clone", "-q", "--bare", from, "app.git"]);
        let bare = user.root.join("app.git");
        git(&bare, &["worktree", "add", "-q", "-b", "f", "../of-bare"]);
        let outer = user.repository("outer");
        git(&outer, &["submodule", "--quiet", "add", from, "module"]);
        let nested = user.repository("main/nested");
        let plain = user.folder("plain");
        fs::write(plain.join("CLAUDE.md"), "").unwrap();
        for (folder, asked) in [
            (&user.folder("main/src"), &main),
            (&user.root.join("linked"), &main),
            (&user.root.join("of-bare"), &bare),
            (&outer.join("module"), &outer.join("module")),
            (&nested, &nested),
            (&plain, &plain),
        ] {
            fs::write(&user.record, "{}").unwrap();
            user.say_yes(folder);

            user.pass_on(folder).unwrap();

            assert_eq!(user.trusted(), [written(asked)], "{}", folder.display());
            let stop = Session {
                profile: &user.root,
                record: &user.record,
                folder,
                permission_mode: None,
            };
            assert!(stop.stop([]).unwrap().is_none(), "{}", folder.display());
        }
    }

    #[test]
    fn claude_gets_no_answer_you_did_not_give() {
        let user = User::new();
        let home = user.root.join("home");
        // Nothing is asked about a folder that holds no agent's files, so it has no yes.
        let (project, plain) = (user.repository("project"), user.folder("plain"));
        // A `.git` that names someone else's repository, which Git and so Claude follow.
        let borrowed = user.folder("borrowed");
        let link = format!("gitdir: {}\n", project.join(".git").display());
        fs::write(borrowed.join(".git"), link).unwrap();
        user.say_yes(&borrowed);
        let before = user.text();

        for folder in [&project, &plain, &home] {
            user.pass_on(folder).unwrap();

            assert_eq!(user.text(), before, "{}", folder.display());
        }
        user.pass_on(&borrowed).unwrap();
        assert!(!user.trusted().contains(&written(&project)));

        user.trust
            .record(&crate::agents::trust::Subject::computer())
            .unwrap();
        for folder in [&home, &project, &plain] {
            user.pass_on(folder).unwrap();
        }
        let trusted = user.trusted();
        assert!(!trusted.contains(&written(&home)), "{trusted:?}");
        for folder in [&project, &plain] {
            assert!(trusted.contains(&written(folder)), "{trusted:?}");
        }
    }

    #[test]
    fn only_the_answer_changes_in_claude_s_file() {
        let user = User::new();
        let folder = user.repository("project");
        user.say_yes(&folder);
        let key = json!(written(&folder));
        let answer = format!("\"{TRUSTED}\": true");
        for (before, after) in [
            (
                "{}".to_owned(),
                format!("{{\"projects\": {{{key}: {{{answer}}}}}}}"),
            ),
            (
                format!("\u{feff}{{\n  {OTHER}\n}}\n"),
                format!("\u{feff}{{\"projects\": {{{key}: {{{answer}}}}},\n  {OTHER}\n}}\n"),
            ),
            (
                format!("{{{OTHER}, \"projects\": {{\"/z\": {{\"x\": 1}}, \"/a\": {{}}}}}}"),
                format!(
                    "{{{OTHER}, \"projects\": {{{key}: {{{answer}}},\"/z\": {{\"x\": 1}}, \"/a\": {{}}}}}}"
                ),
            ),
            (
                format!("{{\"projects\": {{{key}: {{ \"allowedTools\": [] }}}}, {OTHER}}}"),
                format!(
                    "{{\"projects\": {{{key}: {{{answer}, \"allowedTools\": [] }}}}, {OTHER}}}"
                ),
            ),
            (
                format!("{{\"projects\": {{{key}: {{\"{TRUSTED}\": false, \"z\": 1}}}}, {OTHER}}}"),
                format!("{{\"projects\": {{{key}: {{{answer}, \"z\": 1}}}}, {OTHER}}}"),
            ),
        ] {
            fs::write(&user.record, before).unwrap();

            // The second finds the answer, and writes nothing.
            for _ in 0..2 {
                user.pass_on(&folder).unwrap();

                assert_eq!(user.text(), after);
            }
            assert_eq!(user.trusted(), [written(&folder)]);
            assert!(!user.lock().exists());
        }
    }

    #[test]
    fn a_file_that_cannot_be_changed_safely_stays_as_it_is() {
        let user = User::new();
        let folder = user.repository("project");
        user.say_yes(&folder);
        for text in ["", "{\"projects\": {", "[]", "{\"projects\": []}", "{} {}"] {
            fs::write(&user.record, text).unwrap();

            let failure = user.pass_on(&folder).unwrap_err();

            assert!(matches!(failure, PassError::Form { .. }), "{failure:?}");
            assert_eq!(user.text(), text);
            assert!(!user.lock().exists());
        }

        fs::remove_file(&user.record).unwrap();
        user.pass_on(&folder).unwrap();
        assert!(!user.record.exists());

        fs::create_dir(&user.record).unwrap();
        let failure = user.pass_on(&folder).unwrap_err();
        assert!(matches!(failure, PassError::File { .. }), "{failure:?}");
    }

    #[test]
    fn a_lock_another_program_holds_is_waited_for_and_left_alone() {
        let user = User::new();
        let folder = user.repository("project");
        user.say_yes(&folder);
        let before = user.text();
        fs::create_dir(user.lock()).unwrap();

        let failure = user.pass_on(&folder).unwrap_err();

        assert!(matches!(failure, PassError::File { .. }), "{failure:?}");
        assert_eq!(user.text(), before);
        assert!(user.lock().exists());

        let saved = "{\"saved\": \"while the lock was held\"}";
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(POLL * 5);
                fs::write(&user.record, saved).unwrap();
                fs::remove_dir(user.lock()).unwrap();
            });
            user.pass_on(&folder).unwrap();
        });
        assert!(user.text().contains(&saved[1..]), "{}", user.text());
        assert_eq!(user.trusted(), [written(&folder)]);
    }

    #[test]
    fn a_save_made_without_the_lock_is_kept() {
        let user = User::new();
        let consent = Consent::new(&user.record, user.trust.clone());
        let lock = Lock::take(&user.record).unwrap();
        let change = consent.unanswered("/work").unwrap().unwrap();
        let saved = "{\"saved\": \"meanwhile\"}";
        fs::write(&user.record, saved).unwrap();

        assert!(!consent.make(&change, &lock).unwrap());

        assert_eq!(user.text(), saved);
        // Another program took the lock over, so what it does now is unknown.
        let change = consent.unanswered("/work").unwrap().unwrap();
        fs::remove_dir(user.lock()).unwrap();
        assert!(matches!(
            consent.make(&change, &lock),
            Err(PassError::Busy(_))
        ));
        assert_eq!(user.text(), saved);
    }

    /// Several programs that each take the lock, as Claude does, and add a field.
    #[test]
    fn no_save_is_lost_among_programs_that_take_the_lock() {
        const SAVES: usize = 20;
        let user = User::new();
        fs::write(&user.record, "{}").unwrap();
        let folders: Vec<PathBuf> = (0..8)
            .map(|number| {
                let folder = user.folder(&format!("plain-{number}"));
                fs::write(folder.join("CLAUDE.md"), "").unwrap();
                user.say_yes(&folder);
                folder
            })
            .collect();
        let (start, started) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(|| {
                for save in 0..SAVES {
                    let lock = Lock::take(&user.record).unwrap();
                    let mut record: Value = serde_json::from_str(&user.text()).unwrap();
                    record[format!("save-{save}")] = json!(save);
                    let new = user.root.join("claude.tmp");
                    fs::write(&new, record.to_string()).unwrap();
                    fs::rename(new, &user.record).unwrap();
                    drop(lock);
                    let _ = start.send(());
                    thread::sleep(Duration::from_millis(2));
                }
            });
            started.recv().unwrap();
            for folder in &folders {
                scope.spawn(|| user.pass_on(folder).unwrap());
            }
        });

        let record: Value = serde_json::from_str(&user.text()).unwrap();
        for save in 0..SAVES {
            assert_eq!(record[format!("save-{save}")], save);
        }
        assert_eq!(user.trusted().len(), folders.len());
    }

    #[test]
    fn a_name_claude_would_compose_is_left_to_claude() {
        let user = User::new();
        let before = user.text();
        for (name, passes) in [("re\u{301}sume", false), ("caf\u{e9}", true)] {
            let folder = user.repository(name);
            user.say_yes(&folder);
            assert_eq!(user.pass_on(&folder).is_ok(), passes, "{name}");
            assert_eq!(user.text() != before, passes, "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_a_link_and_keeps_its_permissions() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let user = User::new();
        let folder = user.repository("project");
        user.say_yes(&folder);
        let kept = user.folder("dotfiles").join("claude.json");
        fs::rename(&user.record, &kept).unwrap();
        fs::set_permissions(&kept, fs::Permissions::from_mode(0o600)).unwrap();
        symlink("dotfiles/claude.json", &user.record).unwrap();

        user.pass_on(&folder).unwrap();

        assert_eq!(user.trusted(), [written(&folder)]);
        assert!(fs::symlink_metadata(&user.record).unwrap().is_symlink());
        assert_eq!(
            fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
