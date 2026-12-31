//! Which repository a folder's `.git` belongs to, as Git's own files say. TJ reads them itself,
//! before any Git command runs in the folder, so nothing Git does there can change them first.

use std::{
    ffi::OsStr,
    fs,
    io::{self, Read as _},
    iter::Peekable,
    path::{Component, Path, PathBuf, Prefix},
    str::Chars,
};

/// What the `.git` in a folder makes of the folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Checkout {
    /// The main folder or a worktree of the repository whose Git folder this is, which names the
    /// folder itself.
    Repository(PathBuf),
    /// A folder that no repository names as its own: what its `.git` says may have been written
    /// by anyone, so it can't borrow a repository's yes.
    Unclaimed,
}

impl Checkout {
    /// What `folder`, a path without links, is a checkout of, or `None` when Git would look for
    /// one above it.
    pub(super) fn read(folder: &Path) -> Option<Self> {
        let entry = folder.join(".git");
        match fs::symlink_metadata(&entry) {
            // Git passes over a `.git` folder that holds no repository.
            Ok(found) if !found.is_dir() || holds_repository(&entry) => {
                Some(Self::claimed(folder, &entry).map_or(Self::Unclaimed, Self::Repository))
            }
            // A folder can be a Git folder itself, whose settings can name any main folder.
            _ => holds_repository(folder).then_some(Self::Unclaimed),
        }
    }

    /// The Git folder that `folder`'s `.git`, `entry`, leads to, when that repository names
    /// `folder` as its main folder or as one of its worktrees.
    fn claimed(folder: &Path, entry: &Path) -> Option<PathBuf> {
        if let Ok(link) = fs::read_link(entry) {
            near(folder, link)?;
        }
        let found = dunce::canonicalize(entry).ok()?;
        let git = if found.is_dir() {
            found
        } else {
            let text = text(&found).ok()?;
            let named = text.strip_prefix("gitdir: ")?;
            dunce::canonicalize(near(folder, named.trim_end_matches(['\r', '\n']))?).ok()?
        };
        let Some(common) = line(&git.join("commondir")).ok()? else {
            return (main_folder(&git)? == folder).then_some(git);
        };
        // A linked worktree: only the repository's own record of it counts, inside its Git
        // folder, which must name this folder already.
        let common = dunce::canonicalize(near(&git, common)?).ok()?;
        if git.parent()? != common.join("worktrees") {
            return None;
        }
        let recorded = near(&git, line(&git.join("gitdir")).ok()??)?;
        let names_folder = recorded.file_name() == Some(OsStr::new(".git"))
            && dunce::canonicalize(recorded.parent()?).ok()? == folder;
        names_folder.then_some(common)
    }
}

/// Whether Git takes `folder` for a Git folder: it has a `HEAD`, and refs of its own or another
/// Git folder's.
fn holds_repository(folder: &Path) -> bool {
    let has = |name| fs::symlink_metadata(folder.join(name)).is_ok();
    has("HEAD") && (has("refs") || has("commondir"))
}

/// The drive or share that `path` starts at, which only Windows has.
fn prefix(path: &Path) -> Option<Prefix<'_>> {
    match path.components().next()? {
        Component::Prefix(prefix) => Some(prefix.kind()),
        _ => None,
    }
}

/// The path that `named`, from one of the files in `folder`, leads to, unless it is on another
/// computer. Windows signs in to one to open a path there, and nobody has trusted the folder yet.
fn near(folder: &Path, named: impl AsRef<Path>) -> Option<PathBuf> {
    let path = folder.join(named);
    let near = match prefix(&path) {
        None | Some(Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => true,
        other => share(other).is_some_and(|share| self::share(prefix(folder)) == Some(share)),
    };
    near.then_some(path)
}

/// The computer and share that `prefix` names. Git writes `//host/share` where Windows gives
/// `\\?\UNC\host\share`, and neither name's case counts.
fn share(prefix: Option<Prefix<'_>>) -> Option<[String; 2]> {
    match prefix? {
        Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => {
            Some([host, share].map(|name| name.to_string_lossy().to_lowercase()))
        }
        _ => None,
    }
}

/// The main folder of the repository whose Git folder is `git`: the one its settings name, as a
/// submodule's do, or else the folder that holds it when it is named `.git`. A bare repository
/// has none, and neither has one whose settings can't be read.
fn main_folder(git: &Path) -> Option<PathBuf> {
    let settings = Settings::read(git)?;
    if settings.bare {
        return None;
    }
    match settings.worktree {
        Some(named) => dunce::canonicalize(near(git, named)?).ok(),
        None if git.file_name() == Some(OsStr::new(".git")) => git.parent().map(Path::to_path_buf),
        None => None,
    }
}

/// As [`main_folder`], when that folder's own `.git` leads back to `git`: a repository's settings
/// can name any folder, and only its own may stand for it.
pub(super) fn own_main_folder(git: &Path) -> Option<PathBuf> {
    main_folder(git).filter(
        |main| matches!(Checkout::read(main), Some(Checkout::Repository(leads)) if leads == git),
    )
}

/// More than any settings file Git writes, and little enough to read before anyone trusts it.
const LARGEST: u64 = 1024 * 1024;

/// What `file` holds. Nobody has trusted the folder yet, so a pipe or a device, which might never
/// answer, and a file larger than [`LARGEST`] are refused rather than read.
fn text(file: &Path) -> io::Result<String> {
    let refused = |why| Err(io::Error::new(io::ErrorKind::InvalidData, why));
    if !fs::metadata(file)?.is_file() {
        return refused("not a regular file");
    }
    let mut text = String::new();
    fs::File::open(file)?
        .take(LARGEST + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LARGEST {
        return refused("too large for Git's own files");
    }
    Ok(text)
}

/// The one line `file` holds, or `None` when there is no such file.
fn line(file: &Path) -> io::Result<Option<String>> {
    match text(file) {
        Ok(text) => Ok(Some(text.trim_end_matches(['\r', '\n']).to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// What a repository's own settings say of its main folder.
#[derive(Debug, Default)]
struct Settings {
    /// `core.bare`.
    bare: bool,
    /// `core.worktree`.
    worktree: Option<String>,
    /// `extensions.worktreeConfig`: `config.worktree` holds the main folder's own settings.
    per_worktree: bool,
}

impl Settings {
    /// The settings in the Git folder `git`, or `None` when they can't be read or aren't Git's.
    fn read(git: &Path) -> Option<Self> {
        let mut settings = Self::default();
        settings.apply(&git.join("config"))?;
        if settings.per_worktree {
            settings.apply(&git.join("config.worktree"))?;
        }
        Some(settings)
    }

    /// Take what `file` sets, over what is set already. A file that isn't there sets nothing.
    fn apply(&mut self, file: &Path) -> Option<()> {
        let text = match text(file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(()),
            Err(_) => return None,
        };
        for Entry { key, value } in Reader::of(&text).entries()? {
            match key.as_str() {
                "core.bare" => self.bare = switched_on(value.as_deref())?,
                "core.worktree" => self.worktree = Some(value?),
                "extensions.worktreeconfig" => self.per_worktree = switched_on(value.as_deref())?,
                _ => {}
            }
        }
        Some(())
    }
}

/// Whether a setting with `value` is on, as Git reads one: a name with no value is.
fn switched_on(value: Option<&str>) -> Option<bool> {
    let Some(value) = value else {
        return Some(true);
    };
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" | "" => Some(false),
        number => number.parse::<i64>().ok().map(|number| number != 0),
    }
}

/// One setting: its section and name, in lower case and joined by a dot, and its value when it
/// has one.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    key: String,
    value: Option<String>,
}

/// Reads Git's settings format, as `git help config` gives its syntax. It gives up on text Git
/// would refuse, so that a folder is asked about rather than misread.
///
/// `git config` can't read them here, since no Git command runs in a folder before you trust it.
/// The crate that can, `gix-config`, also brings gitoxide's refs, globs and ownership checks, for
/// the three names above.
struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
}

impl<'a> Reader<'a> {
    fn of(text: &'a str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        Self {
            rest: text.chars().peekable(),
        }
    }

    /// Every setting in the text, in order, or `None` for text Git would refuse.
    fn entries(mut self) -> Option<Vec<Entry>> {
        let mut entries = Vec::new();
        let mut section = None;
        while let Some(&next) = self.rest.peek() {
            match next {
                '#' | ';' => self.skip_line(),
                '[' => section = Some(self.section()?),
                _ if next.is_ascii_whitespace() => {
                    self.rest.next();
                }
                _ if next.is_ascii_alphabetic() => {
                    let name = self.name();
                    let value = self.assigned()?;
                    let section = section.as_ref()?;
                    entries.push(Entry {
                        key: format!("{section}.{name}"),
                        value,
                    });
                }
                _ => return None,
            }
        }
        Some(entries)
    }

    /// The letters, digits, `-` and `.` that come next, in lower case.
    fn name(&mut self) -> String {
        let mut name = String::new();
        while let Some(next) = self
            .rest
            .next_if(|next| next.is_ascii_alphanumeric() || matches!(next, '-' | '.'))
        {
            name.push(next.to_ascii_lowercase());
        }
        name
    }

    /// The section a `[section]` or `[section "part"]` names, the part as it is written.
    fn section(&mut self) -> Option<String> {
        self.rest.next_if_eq(&'[')?;
        let mut section = self.name();
        self.skip_blanks();
        if self.rest.next_if_eq(&'"').is_some() {
            section.push('.');
            loop {
                match self.rest.next()? {
                    '"' => break,
                    '\n' => return None,
                    '\\' => section.push(self.rest.next()?),
                    other => section.push(other),
                }
            }
        }
        self.rest.next_if_eq(&']')?;
        Some(section)
    }

    /// What follows a setting's name: `None` inside when the line gives it no value.
    #[expect(
        clippy::option_option,
        reason = "text Git would refuse, a name with no value, and a value are three things"
    )]
    fn assigned(&mut self) -> Option<Option<String>> {
        self.skip_blanks();
        match self.rest.peek() {
            Some('=') => {
                self.rest.next();
                self.skip_blanks();
                self.value().map(Some)
            }
            None | Some('\r' | '\n' | '#' | ';') => Some(None),
            Some(_) => None,
        }
    }

    /// A value to the end of its line: quotes keep blanks and comment marks, `\` escapes, and a
    /// line that ends in `\` goes on in the next.
    fn value(&mut self) -> Option<String> {
        let mut value = String::new();
        // Blanks count only when something follows them on the line.
        let mut blanks = String::new();
        let mut quoted = false;
        loop {
            let next = match self.rest.next() {
                None | Some('\n') if quoted => return None,
                None | Some('\n') => return Some(value),
                Some('#' | ';') if !quoted => {
                    self.skip_line();
                    return Some(value);
                }
                Some('"') => {
                    quoted = !quoted;
                    continue;
                }
                Some(blank @ (' ' | '\t' | '\r')) if !quoted => {
                    blanks.push(blank);
                    continue;
                }
                Some('\\') => match self.rest.next()? {
                    '\n' => continue,
                    '\r' => {
                        self.rest.next_if_eq(&'\n')?;
                        continue;
                    }
                    't' => '\t',
                    'b' => '\u{8}',
                    'n' => '\n',
                    same @ ('\\' | '"') => same,
                    _ => return None,
                },
                Some(other) => other,
            };
            value.push_str(&blanks);
            blanks.clear();
            value.push(next);
        }
    }

    fn skip_blanks(&mut self) {
        while self
            .rest
            .next_if(|next| matches!(next, ' ' | '\t'))
            .is_some()
        {}
    }

    /// Skip to the end of the line, and past it.
    fn skip_line(&mut self) {
        while self.rest.next().is_some_and(|next| next != '\n') {}
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;

    /// Run Git in `folder` as nobody in particular.
    fn git(folder: &Path, arguments: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=TJ", "-c", "user.email=tj@example.com"])
            .args(["-c", "init.defaultBranch=main"])
            .args(arguments)
            .current_dir(folder)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    /// A scratch folder, by the path its links lead to.
    fn scratch() -> (TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let path = dunce::canonicalize(root.path()).unwrap();
        (root, path)
    }

    /// The folder `name` in `root`, made.
    fn folder(root: &Path, name: &str) -> PathBuf {
        let folder = root.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A repository with one commit in `root`'s folder `name`.
    fn repository(root: &Path, name: &str) -> PathBuf {
        let folder = folder(root, name);
        git(&folder, &["init", "--quiet"]);
        git(
            &folder,
            &["commit", "--quiet", "--allow-empty", "-m", "Start"],
        );
        folder
    }

    #[test]
    fn a_folder_without_git_is_no_checkout() {
        let (_root, root) = scratch();

        assert_eq!(Checkout::read(&root), None);
    }

    #[test]
    fn a_git_folder_that_names_itself_a_checkout_is_unclaimed() {
        let (_root, root) = scratch();
        let project = folder(&root, "project");
        git(&project, &["init", "--quiet", "--bare", "."]);
        git(&project, &["config", "core.bare", "false"]);
        git(&project, &["config", "core.worktree", "."]);

        assert_eq!(Checkout::read(&project), Some(Checkout::Unclaimed));
    }

    #[test]
    fn a_git_folder_that_holds_no_repository_is_passed_over_as_git_does() {
        let (_root, root) = scratch();
        let outer = repository(&root, "outer");
        let inner = folder(&outer, "inner");
        folder(&inner, ".git");

        assert_eq!(Checkout::read(&inner), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_on_another_computer_is_never_opened() {
        let folder = Path::new(r"C:\project");
        for named in [
            r"\\host.invalid\share\x",
            "//host.invalid/share/x",
            r"\\?\UNC\host.invalid\share\x",
            r"\\.\pipe\x",
        ] {
            assert_eq!(near(folder, named), None, "{named}");
        }
        for named in ["../kept.git", r"D:\kept.git", r"\kept.git"] {
            assert!(near(folder, named).is_some(), "{named}");
        }
        // A checkout on a share can name its own share.
        for shared in [r"\\host\share\project", r"\\?\UNC\host\share\project"].map(Path::new) {
            for named in [
                r"\\host\share\kept.git",
                "//Host/share/kept.git",
                "../kept.git",
            ] {
                assert!(near(shared, named).is_some(), "{named}");
            }
            for named in [
                r"\\other\share\kept.git",
                r"\\host\other\kept.git",
                r"\\.\pipe\x",
            ] {
                assert_eq!(near(shared, named), None, "{named}");
            }
        }
    }

    #[test]
    fn a_main_folder_and_its_worktrees_are_one_repository() {
        let (_root, root) = scratch();
        let main = repository(&root, "main");
        git(&main, &["worktree", "add", "--quiet", "../linked"]);

        assert_eq!(
            Checkout::read(&main),
            Some(Checkout::Repository(main.join(".git")))
        );
        assert_eq!(
            Checkout::read(&root.join("linked")),
            Some(Checkout::Repository(main.join(".git")))
        );
    }

    #[test]
    fn a_git_file_that_borrows_a_worktree_s_record_is_unclaimed() {
        let (_root, root) = scratch();
        let main = repository(&root, "main");
        git(&main, &["worktree", "add", "--quiet", "../linked"]);
        let other = folder(&root, "other");
        for borrowed in [main.join(".git/worktrees/linked"), main.join(".git")] {
            fs::write(
                other.join(".git"),
                format!("gitdir: {}\n", borrowed.display()),
            )
            .unwrap();

            assert_eq!(Checkout::read(&other), Some(Checkout::Unclaimed));
        }
    }

    #[test]
    fn a_worktree_s_record_outside_the_repository_is_unclaimed() {
        let (_root, root) = scratch();
        let main = repository(&root, "main");
        let other = folder(&root, "other");
        let forged = folder(&root, "other/forged");
        fs::write(
            forged.join("commondir"),
            format!("{}\n", main.join(".git").display()),
        )
        .unwrap();
        fs::write(
            forged.join("gitdir"),
            format!("{}\n", other.join(".git").display()),
        )
        .unwrap();
        fs::write(other.join(".git"), "gitdir: forged\n").unwrap();

        assert_eq!(Checkout::read(&other), Some(Checkout::Unclaimed));
    }

    #[test]
    fn settings_that_name_another_folder_leave_this_one_unclaimed() {
        let (_root, root) = scratch();
        let main = repository(&root, "main");
        let other = repository(&root, "other");
        git(&other, &["config", "core.worktree", main.to_str().unwrap()]);

        assert_eq!(Checkout::read(&other), Some(Checkout::Unclaimed));
    }

    #[test]
    fn a_git_folder_kept_elsewhere_counts_only_when_its_settings_name_the_folder() {
        let (_root, root) = scratch();
        let project = folder(&root, "project");
        git(
            &project,
            &["init", "--quiet", "--separate-git-dir", "../kept.git"],
        );
        assert_eq!(Checkout::read(&project), Some(Checkout::Unclaimed));

        // As a submodule's Git folder names its own.
        git(&project, &["config", "core.worktree", "../project"]);

        assert_eq!(
            Checkout::read(&project),
            Some(Checkout::Repository(root.join("kept.git")))
        );
    }

    #[test]
    fn a_bare_repository_gives_nothing_to_the_folder_that_holds_it() {
        let (_root, root) = scratch();
        let project = folder(&root, "project");
        let source = repository(&root, "source");
        git(
            &project,
            &[
                "clone",
                "--quiet",
                "--bare",
                source.to_str().unwrap(),
                ".git",
            ],
        );
        git(&project, &["worktree", "add", "--quiet", "main"]);
        let bare = project.join(".git");
        assert_eq!(Checkout::read(&project), Some(Checkout::Unclaimed));
        assert_eq!(
            Checkout::read(&project.join("main")),
            Some(Checkout::Repository(bare.clone()))
        );

        // Where Git keeps the setting once worktrees have settings of their own.
        git(&project, &["config", "--unset", "core.bare"]);
        git(&project, &["config", "extensions.worktreeConfig", "true"]);
        fs::write(bare.join("config.worktree"), "[core]\n\tbare = true\n").unwrap();

        assert_eq!(Checkout::read(&project), Some(Checkout::Unclaimed));
        assert_eq!(
            Checkout::read(&project.join("main")),
            Some(Checkout::Repository(bare))
        );
    }

    /// Git finds a repository's main folder without the files its settings include, so TJ, which
    /// doesn't read those either, counts no folder that Git wouldn't. This fails if Git changes.
    #[test]
    fn a_file_the_settings_include_changes_no_main_folder_for_git_either() {
        let (_root, root) = scratch();
        let other = folder(&root, "other");
        let named = other.display().to_string().replace('\\', "/");
        for (name, included) in [
            ("bare", "[core]\n\tbare = true\n".to_owned()),
            ("elsewhere", format!("[core]\n\tworktree = {named}\n")),
            (
                "moved",
                "[extensions]\n\tworktreeConfig = true\n".to_owned(),
            ),
        ] {
            let project = repository(&root, name);
            let git_folder = project.join(".git");
            fs::write(git_folder.join("included"), included).unwrap();
            fs::write(
                git_folder.join("config.worktree"),
                format!("[core]\n\tworktree = {named}\n"),
            )
            .unwrap();
            git(&project, &["config", "include.path", "included"]);

            let output = Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .current_dir(&project)
                .output()
                .unwrap();

            let top = String::from_utf8(output.stdout).unwrap();
            assert_eq!(
                dunce::canonicalize(top.trim_end()).unwrap(),
                project,
                "{name}"
            );
            assert_eq!(
                Checkout::read(&project),
                Some(Checkout::Repository(git_folder)),
                "{name}"
            );
        }
    }

    #[test]
    fn a_file_too_large_to_be_git_s_leaves_the_folder_unclaimed() {
        let (_root, root) = scratch();
        let main = repository(&root, "main");
        let config = main.join(".git/config");
        let mut settings = fs::read_to_string(&config).unwrap();
        settings.push_str(&"#".repeat(usize::try_from(LARGEST).unwrap()));
        fs::write(config, settings).unwrap();

        assert_eq!(Checkout::read(&main), Some(Checkout::Unclaimed));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_in_place_of_a_file_is_refused_without_waiting() {
        let (_root, root) = scratch();
        let pipe = root.join(".git");
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );

        assert_eq!(Checkout::read(&root), Some(Checkout::Unclaimed));
    }

    fn entries(text: &str) -> Option<Vec<(String, Option<String>)>> {
        let entries = Reader::of(text).entries()?;
        Some(
            entries
                .into_iter()
                .map(|entry| (entry.key, entry.value))
                .collect(),
        )
    }

    #[test]
    fn settings_are_read_as_git_writes_them() {
        let text = "# a comment\r\n[Core]\r\n\tBare = false ; why\r\n\tworktree = \"../a b\" \r\n\
                    [remote \"origin\"] url = x#y\n\tflag\n[core]\n\tlong = one \\\n two\\\"\n";

        let read = entries(text).unwrap();

        let expected = [
            ("core.bare", Some("false")),
            ("core.worktree", Some("../a b")),
            ("remote.origin.url", Some("x")),
            ("remote.origin.flag", None),
            ("core.long", Some("one  two\"")),
        ]
        .map(|(key, value)| (key.to_owned(), value.map(str::to_owned)));
        assert_eq!(read, expected);
    }

    #[test]
    fn text_git_would_refuse_is_not_read() {
        for text in [
            "bare = true\n",
            "[core\n\tbare = true\n",
            "[core]\n\tworktree = \"open\n",
            "[core]\n\tworktree = a\\q\n",
            "[core]\n\t= true\n",
            "[core]\n\tbare true\n",
        ] {
            assert_eq!(entries(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_switch_reads_as_git_reads_it() {
        for (value, on) in [
            (None, Some(true)),
            (Some("TRUE"), Some(true)),
            (Some("1"), Some(true)),
            (Some("off"), Some(false)),
            (Some(""), Some(false)),
            (Some("maybe"), None),
        ] {
            assert_eq!(switched_on(value), on, "{value:?}");
        }
    }
}
