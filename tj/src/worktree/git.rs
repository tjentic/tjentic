//! Git as a look reads it: each checkout's branch, `HEAD` and `HEAD` log, its changes, and
//! which commits each head holds.

#[cfg(unix)]
use std::os::unix::{ffi::OsStrExt as _, fs::MetadataExt as _};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write as _},
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    str,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use easy_ext::ext;
use itertools::Itertools as _;
use percent_encoding::{NON_ALPHANUMERIC, percent_encode};

use super::{Answer, GitError, LOCAL_TIMEOUT, NETWORK_TIMEOUT};
use crate::child::Group;
use crate::domain::{
    forge::{self, Oid},
    session::work::{
        Birth, Folder, HeadMove,
        ports::{Change, Checkout, CheckoutError, Reach, Repository, WorktreeError, Worktrees},
    },
};

/// Git's own operations that leave a checkout midway, by the file each leaves in its Git folder.
const IN_PROGRESS: [(&str, &str); 6] = [
    ("MERGE_HEAD", "a merge"),
    ("rebase-merge", "a rebase"),
    ("rebase-apply", "a rebase"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    ("BISECT_LOG", "a bisect"),
];

/// The `git` command on `PATH`. Each command that may wait on a network, a stalled file system
/// or a large checkout is killed with what it started once its stop flag is set.
#[derive(Debug, Clone, Default)]
pub struct Git {
    stop: Arc<AtomicBool>,
}

impl Git {
    /// Git whose commands are killed once `stop` is set, as by Ctrl-C.
    pub fn stopped_by(stop: Arc<AtomicBool>) -> Self {
        Self { stop }
    }
}

/// When a command reading a checkout must stop: at its reading's deadline, or once `stop` is
/// set.
#[derive(Clone, Copy)]
struct Until<'s> {
    deadline: Instant,
    stop: &'s AtomicBool,
}

impl From<GitError> for WorktreeError {
    fn from(error: GitError) -> Self {
        Self(Box::new(error))
    }
}

impl From<GitError> for CheckoutError {
    fn from(error: GitError) -> Self {
        Self::Git(error.into())
    }
}

/// Git printed something TJ couldn't read.
fn unreadable(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> WorktreeError {
    WorktreeError(error.into())
}

/// A path Git listed: as TJ records it, and as the file system names it.
struct Listed {
    /// The path as text: itself when it is UTF-8, else `/` and its bytes percent-encoded,
    /// which no relative path starts with.
    stored: String,
    /// The path byte for byte, relative to the checkout.
    path: PathBuf,
}

/// Folders Git reads.
#[ext(PathExt)]
impl Path {
    /// Run `git` in this folder, reading without taking optional locks, so a read never
    /// rewrites a checkout's index, in its own process group, killed with what it started
    /// after [`LOCAL_TIMEOUT`] or once `stop` is set.
    fn git(&self, stop: &AtomicBool, arguments: &[&str]) -> Result<Answer, GitError> {
        Answer::ask_until(self.git_command(), arguments, LOCAL_TIMEOUT, stop)
    }

    /// `git` in this folder, without optional locks and without asking for a password.
    fn git_command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .arg("--no-optional-locks")
            // A repository's `core.fsmonitor` never runs a command for TJ.
            .args(["-c", "core.fsmonitor=false"])
            .arg("-C")
            .arg(self)
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    /// Run `git` with `arguments` in this folder, stopped with what it started as `until` says.
    fn git_by(&self, arguments: &[&str], until: Until<'_>) -> Result<Answer, CheckoutError> {
        let mut command = self.git_command();
        command.args(arguments);
        self.run_by(command, arguments.join(" "), None, until)
    }

    /// Run `command`, Git in this folder, as `label` says, writing `input` to it, stopped with
    /// what it started as `until` says.
    fn run_by(
        &self,
        command: Command,
        label: String,
        input: Option<Vec<u8>>,
        until: Until<'_>,
    ) -> Result<Answer, CheckoutError> {
        let mut command = Answer::prepare(command, &[]);
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = Group::new(command).spawn().map_err(GitError::Execute)?;
        // Written apart, so a Git that stops reading never holds the deadline off.
        let writing = input.and_then(|input| {
            let mut stdin = child.stdin()?;
            Some(thread::spawn(move || stdin.write_all(&input)))
        });
        let output = child
            .output_until(
                until.deadline.saturating_duration_since(Instant::now()),
                until.stop,
            )
            .map_err(GitError::Execute)?
            .ok_or_else(|| CheckoutError::Late(self.to_path_buf()))?;
        if let Some(Ok(Err(error))) = writing.map(thread::JoinHandle::join)
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(GitError::Execute(error).into());
        }
        Ok(Answer {
            command: label,
            output,
        })
    }

    /// The object names of the contents of `files`, relative to this checkout, as they are now,
    /// in their order, by one Git process. Each path goes to it C-quoted, which Git unquotes to
    /// exactly that path, whatever quotes, carriage returns or line breaks it holds.
    fn hash_all(&self, files: &[&Path], until: Until<'_>) -> Result<Vec<String>, CheckoutError> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = Vec::new();
        for file in files {
            input.extend_from_slice(&file.raw().c_quoted());
            input.push(b'\n');
        }
        let mut command = self.git_command();
        command.args(["hash-object", "--no-filters", "--stdin-paths"]);
        let label = "hash-object --no-filters --stdin-paths".to_owned();
        let printed = self
            .run_by(command, label, Some(input), until)?
            .printed()?
            .text()?;
        let hashed: Vec<String> = printed.lines().map(str::to_owned).collect();
        if hashed.len() != files.len() {
            return Err(unreadable(format!(
                "Git hashed {} of {} files",
                hashed.len(),
                files.len()
            ))
            .into());
        }
        Ok(hashed)
    }

    /// What the files of a repository in this folder, inside a checkout, are now: each one's
    /// name relative to it, kind, size and modification time, in order of name, without its
    /// Git folders. Git never runs in it: its configuration, such as `core.fsmonitor` or a
    /// filter, is anyone's.
    fn files_now(&self, until: Until<'_>) -> Result<Vec<u8>, CheckoutError> {
        let mut entries: Vec<(PathBuf, String)> = Vec::new();
        let mut folders = vec![PathBuf::new()];
        while let Some(folder) = folders.pop() {
            if Instant::now() >= until.deadline || until.stop.load(Ordering::SeqCst) {
                return Err(CheckoutError::Late(self.to_path_buf()));
            }
            let at = self.join(&folder);
            let listed =
                fs::read_dir(&at).map_err(|e| CheckoutError::File(at.clone(), e.into()))?;
            for entry in listed {
                let entry = entry.map_err(|e| CheckoutError::File(at.clone(), e.into()))?;
                if entry.file_name() == ".git" {
                    continue;
                }
                let name = folder.join(entry.file_name());
                let metadata = fs::symlink_metadata(entry.path())
                    .map_err(|e| CheckoutError::File(entry.path(), e.into()))?;
                let kind = metadata.file_type();
                let modified = metadata
                    .modified()
                    .ok()
                    .map(|at| DateTime::<Utc>::from(at).to_rfc3339());
                if kind.is_dir() {
                    folders.push(name.clone());
                }
                let shape = if kind.is_dir() {
                    "folder"
                } else if kind.is_symlink() {
                    "link"
                } else {
                    "file"
                };
                entries.push((
                    name,
                    format!(
                        "{shape} {} {}",
                        metadata.len(),
                        modified.unwrap_or_default()
                    ),
                ));
            }
        }
        entries.sort();
        let mut listing = Vec::new();
        for (name, what) in entries {
            listing.extend_from_slice(&name.raw().c_quoted());
            listing.push(b' ');
            listing.extend_from_slice(what.as_bytes());
            listing.push(0);
        }
        Ok(listing)
    }

    /// The commit the `HEAD` of the repository in this folder names, read from its Git folder's
    /// files as gitrepository-layout describes them, without running Git there: a loose ref,
    /// in its own Git folder or the common one, or one `packed-refs` lists. `None` when it
    /// names none, as before its first commit.
    fn head_commit(&self) -> Option<String> {
        let dot = self.join(".git");
        let git_dir = if dot.is_dir() {
            dot
        } else {
            let named = fs::read_to_string(&dot).ok()?;
            self.join(named.trim().strip_prefix("gitdir:")?.trim())
        };
        let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
        let Some(name) = head.trim().strip_prefix("ref:") else {
            return Some(head.trim().to_owned());
        };
        let name = name.trim();
        let common = fs::read_to_string(git_dir.join("commondir"))
            .map_or_else(|_| git_dir.clone(), |c| git_dir.join(c.trim()));
        let loose = [&git_dir, &common]
            .into_iter()
            .find_map(|dir| fs::read_to_string(dir.join(name)).ok())
            .map(|oid| oid.trim().to_owned());
        loose.or_else(|| {
            fs::read_to_string(common.join("packed-refs"))
                .ok()?
                .lines()
                .filter(|line| !line.starts_with(['#', '^']))
                .find_map(|line| {
                    let (oid, packed) = line.split_once(' ')?;
                    (packed == name).then(|| oid.to_owned())
                })
        })
    }

    /// The gitlinks of the checkout in this folder: each path its index records as a commit,
    /// a submodule or a repository staged inside it, with that commit.
    fn gitlinks(&self, until: Until<'_>) -> Result<Vec<(Listed, String)>, CheckoutError> {
        let printed = self.git_by(&["ls-files", "-s", "-z"], until)?.printed()?;
        Ok(printed
            .split(|&b| b == 0)
            .filter_map(|entry| {
                // `<mode> <object> <stage>\t<path>`, where a gitlink's mode is 160000.
                let tab = entry.iter().position(|&b| b == b'\t')?;
                let (fields, path) = (&entry[..tab], &entry[tab + 1..]);
                let mut fields = fields.split(|&b| b == b' ');
                (fields.next()? == b"160000")
                    .then(|| {
                        Some((
                            path.listed(),
                            String::from_utf8_lossy(fields.next()?).into_owned(),
                        ))
                    })
                    .flatten()
            })
            .collect())
    }

    /// The Git object name of `bytes`, hashed by Git in this checkout.
    fn hash_bytes(&self, bytes: Vec<u8>, until: Until<'_>) -> Result<String, CheckoutError> {
        let mut command = self.git_command();
        command.args(["hash-object", "--no-filters", "--stdin"]);
        let label = "hash-object --no-filters --stdin".to_owned();
        let hashed = self.run_by(command, label, Some(bytes), until)?.printed()?;
        Ok(String::from_utf8_lossy(&hashed).trim().to_owned())
    }

    /// This path's bytes: on Windows, where Git lists paths as UTF-8, as UTF-8.
    fn raw(&self) -> Vec<u8> {
        #[cfg(unix)]
        return self.as_os_str().as_bytes().to_vec();
        #[cfg(not(unix))]
        return self.to_string_lossy().into_owned().into_bytes();
    }

    /// The branch checked out in this checkout, by its name under `refs/heads/`, or `None` when
    /// its `HEAD` is detached, within `until`.
    fn branch_by(&self, until: Until<'_>) -> Result<Option<String>, CheckoutError> {
        let Some(printed) = self
            .git_by(&["symbolic-ref", "--quiet", "HEAD"], until)?
            .found()?
        else {
            return Ok(None);
        };
        let name = printed.text()?;
        let name = name.trim();
        Ok(Some(
            name.strip_prefix("refs/heads/").unwrap_or(name).to_owned(),
        ))
    }

    /// This checkout's whole `HEAD` log, oldest first. Each entry's branch is found walking
    /// back from `branch`, the one checked out now, through the checkouts and renames the log
    /// records.
    fn head_log(
        &self,
        branch: Option<String>,
        until: Until<'_>,
    ) -> Result<Vec<HeadMove>, CheckoutError> {
        let printed = self
            .git_by(
                &[
                    "log",
                    // `log.showSignature` would add a signature's lines to a signed commit's entry.
                    "--no-show-signature",
                    "--walk-reflogs",
                    "--date=unix",
                    "--format=%H%x1f%ct%x1f%gd%x1f%gs",
                    "HEAD",
                    "--",
                ],
                until,
            )?
            .printed()?;
        let mut moves = Vec::new();
        let mut current = branch;
        for line in printed.text()?.lines() {
            let mut fields = line.splitn(4, '\u{1f}');
            let (Some(oid), Some(committed), Some(selector), Some(message)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(unreadable(format!("unexpected HEAD log line `{line}`")).into());
            };
            let at = selector
                .strip_prefix("HEAD@{")
                .and_then(|s| s.strip_suffix('}'))
                .ok_or_else(|| unreadable(format!("unexpected selector `{selector}`")))?;
            moves.push(HeadMove::new(
                oid.oid()?,
                at.seconds()?,
                committed.seconds()?,
                current.clone(),
            ));
            current = message.branch_before(current);
        }
        moves.reverse();
        Ok(moves)
    }
}

/// What Git printed.
#[ext(SliceExt)]
impl [u8] {
    /// The text Git printed.
    fn text(&self) -> Result<String, WorktreeError> {
        str::from_utf8(self).map(str::to_owned).map_err(unreadable)
    }

    /// These bytes as Git's C-quoted path, which Git reads back as exactly these bytes: in
    /// double quotes, with a quote and a backslash escaped and every control byte in octal.
    fn c_quoted(&self) -> Vec<u8> {
        let mut quoted = vec![b'"'];
        for &byte in self {
            match byte {
                b'"' | b'\\' => quoted.extend([b'\\', byte]),
                0..0x20 | 0x7f => quoted.extend(format!("\\{byte:03o}").into_bytes()),
                _ => quoted.push(byte),
            }
        }
        quoted.push(b'"');
        quoted
    }

    /// A path Git printed, byte for byte. Git prints a path on Windows as UTF-8.
    fn listed(&self) -> Listed {
        let stored = match str::from_utf8(self) {
            Ok(text) => text.to_owned(),
            Err(_) => format!("/{}", percent_encode(self, NON_ALPHANUMERIC)),
        };
        #[cfg(unix)]
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(self));
        #[cfg(not(unix))]
        let path = PathBuf::from(String::from_utf8_lossy(self).into_owned());
        Listed { stored, path }
    }

    /// The paths `git status --porcelain=v2 -z` lists.
    fn status_paths(&self) -> Vec<Listed> {
        let mut paths = Vec::new();
        let mut records = self.split(|&b| b == 0).filter(|r| !r.is_empty());
        while let Some(record) = records.next() {
            let fields = match record.first() {
                Some(b'1') => 9,
                Some(b'2') => 10,
                Some(b'u') => 11,
                Some(b'?' | b'!') => 2,
                _ => continue,
            };
            if let Some(path) = record.splitn(fields, |&b| b == b' ').nth(fields - 1) {
                paths.push(path.listed());
            }
            if record.first() == Some(&b'2') {
                // A rename's original path follows as its own record.
                records.next();
            }
        }
        paths
    }
}

/// Text Git printed.
#[ext(StrExt)]
impl str {
    /// The object name this text holds.
    fn oid(&self) -> Result<Oid, WorktreeError> {
        Oid::parse(self.trim()).map_err(unreadable)
    }

    /// The time this text holds, in seconds since the Unix epoch.
    fn seconds(&self) -> Result<DateTime<Utc>, WorktreeError> {
        self.trim()
            .parse::<i64>()
            .ok()
            .and_then(|s| DateTime::from_timestamp(s, 0))
            .ok_or_else(|| unreadable(format!("`{self}` is not a time")))
    }

    /// The branch this name in a `HEAD` log message is, or `None` for a commit name, which a
    /// detached `HEAD` shows.
    fn branch_named(&self) -> Option<String> {
        let name = self.strip_prefix("refs/heads/").unwrap_or(self);
        (Oid::parse(name).is_err()).then(|| name.to_owned())
    }

    /// The branch checked out before the `HEAD` log entry with this message, given the one
    /// checked out after it.
    fn branch_before(&self, after: Option<String>) -> Option<String> {
        if let Some(moved) = self.strip_prefix("checkout: moving from ")
            && let Some((from, _)) = moved.rsplit_once(" to ")
        {
            return from.branch_named();
        }
        if let Some(renamed) = self.strip_prefix("Branch: renamed ")
            && let Some((from, _)) = renamed.split_once(" to ")
        {
            return from.branch_named();
        }
        after
    }

    /// The GitHub repository this remote URL names, if it names one, in any form Git accepts,
    /// such as `https://github.com/o/n`, `git@github.com:o/n` or `ssh://git@github.com/o/n`,
    /// with or without `.git`.
    fn github_repository(&self) -> Option<forge::Repository> {
        let url = gix_url::parse(self).ok()?;
        let host = url.host()?;
        if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com")
        {
            return None;
        }
        let path = String::from_utf8(url.path.into()).ok()?;
        let path = path.trim_matches('/');
        forge::Repository::parse(path.strip_suffix(".git").unwrap_or(path)).ok()
    }
}

impl Git {
    /// Each remote of `repository`, by name, with the GitHub repository its URL names, as Git
    /// resolves it with its `insteadOf` rewrites, if it names one.
    fn remotes(
        &self,
        repository: &Repository,
    ) -> Result<Vec<(String, Option<forge::Repository>)>, WorktreeError> {
        let listed = repository
            .root
            .git(&self.stop, &["remote"])?
            .printed()?
            .text()?;
        let mut remotes = Vec::new();
        for remote in listed.lines() {
            let url = repository
                .root
                .git(&self.stop, &["remote", "get-url", remote])?
                .printed()?
                .text()?;
            remotes.push((remote.to_owned(), url.trim().github_repository()));
        }
        Ok(remotes)
    }

    /// The remote that is the GitHub repository known by `names`, its name now first: one
    /// whose URL names it by one of them, `origin` first. Failing that, of the remotes whose
    /// URL names no other GitHub repository, as an SSH host alias or a local mirror doesn't,
    /// the one whose `HEAD` is set, `origin`'s first, else `origin`, else the only one. A
    /// remote naming another GitHub repository is never chosen in its place.
    fn remote(
        &self,
        repository: &Repository,
        names: &[forge::Repository],
    ) -> Result<String, WorktreeError> {
        let remotes = self.remotes(repository)?;
        let mut named = Vec::new();
        let mut eligible = Vec::new();
        for (remote, url_names) in &remotes {
            let remote = remote.as_str();
            match url_names {
                Some(other) if !names.iter().any(|name| other.is(name)) => {}
                Some(_) => {
                    named.push(remote);
                    eligible.push(remote);
                }
                None => eligible.push(remote),
            }
        }
        if let Some(remote) = named.iter().find(|r| **r == "origin").or(named.first()) {
            return Ok((*remote).to_owned());
        }
        let mut headed = Vec::new();
        for remote in &eligible {
            let head = format!("refs/remotes/{remote}/HEAD");
            // A remote named by a URL has no refs, and asking for one is an error.
            let named = repository
                .root
                .git(&self.stop, &["check-ref-format", &head])?
                .found()?
                .is_some();
            if named
                && repository
                    .root
                    .git(&self.stop, &["symbolic-ref", "--quiet", &head])?
                    .found()?
                    .is_some()
            {
                headed.push(*remote);
            }
        }
        if let Some(remote) = headed
            .iter()
            .find(|r| **r == "origin")
            .or(match headed.as_slice() {
                [only] => Some(only),
                _ => None,
            })
        {
            return Ok((*remote).to_owned());
        }
        if eligible.contains(&"origin") {
            return Ok("origin".to_owned());
        }
        match eligible.as_slice() {
            [only] => Ok((*only).to_owned()),
            _ => Err(unreadable(format!(
                "no remote to fetch {} from",
                names.first().map_or_else(String::new, ToString::to_string)
            ))),
        }
    }

    /// The changes a hidden index flag keeps from `git status`: entries marked skip-worktree or
    /// assume-unchanged whose file is present.
    fn hidden(root: &Path, until: Until<'_>) -> Result<Vec<Listed>, CheckoutError> {
        let printed = root.git_by(&["ls-files", "-v", "-z"], until)?.printed()?;
        Ok(printed
            .split(|&b| b == 0)
            .filter_map(|entry| {
                let space = entry.iter().position(|&b| b == b' ')?;
                let (tag, path) = (&entry[..space], &entry[space + 1..]);
                (tag == b"S" || tag.iter().all(u8::is_ascii_lowercase)).then(|| path.listed())
            })
            .filter(|listed| root.join(&listed.path).exists())
            .collect())
    }
}

impl Worktrees for Git {
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, WorktreeError> {
        if !folder.is_dir() {
            return Ok(None);
        }
        let answer = folder.git(
            &self.stop,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--show-toplevel",
            ],
        )?;
        // Git says "not a repository" for a broken `.git` file too, so the folders decide.
        if !answer.output.status.success() && !folder.ancestors().any(|f| f.join(".git").exists()) {
            return Ok(None);
        }
        let printed = answer.printed()?.text()?;
        let mut lines = printed.lines();
        let (Some(common), Some(root)) = (lines.next(), lines.next()) else {
            return Err(unreadable(format!(
                "Git named no repository for {}",
                folder.display()
            )));
        };
        Ok(Some(Repository {
            common_dir: PathBuf::from(common).components().collect(),
            root: PathBuf::from(root).components().collect(),
        }))
    }

    fn repository_at(&self, common_dir: &Path) -> Result<Option<Repository>, WorktreeError> {
        if !common_dir.is_dir() {
            return Ok(None);
        }
        common_dir
            .git(&self.stop, &["rev-parse", "--git-dir"])?
            .printed()?;
        Ok(Some(Repository {
            common_dir: common_dir.to_path_buf(),
            root: common_dir.to_path_buf(),
        }))
    }

    fn checkout(&self, path: &Path, time: Duration) -> Result<Option<Checkout>, CheckoutError> {
        let until = Until {
            deadline: Instant::now() + time,
            stop: &self.stop,
        };
        if !path.is_dir() {
            return Ok(None);
        }
        let answer = path.git_by(
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--show-toplevel",
                "--absolute-git-dir",
            ],
            until,
        )?;
        // Git says "not a repository" for a broken `.git` file too, so the folders decide.
        if !answer.output.status.success() && !path.ancestors().any(|f| f.join(".git").exists()) {
            return Ok(None);
        }
        let printed = answer.printed()?.text()?;
        let named: Vec<PathBuf> = printed
            .lines()
            .map(|line| PathBuf::from(line).components().collect())
            .collect();
        let [common_dir, root, git_dir] = named.as_slice() else {
            return Err(unreadable(format!("Git named no checkout for {}", path.display())).into());
        };
        if root != path {
            return Ok(None);
        }
        let metadata = fs::metadata(git_dir).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => CheckoutError::Gone(path.to_path_buf()),
            _ => CheckoutError::File(git_dir.clone(), e.into()),
        })?;
        let birth = match metadata.created() {
            Ok(created) => Birth::At(created.into()),
            // A file system that records no creation time gives a folder made again a new
            // inode.
            #[cfg(unix)]
            Err(_) => Birth::Inode {
                device: metadata.dev(),
                inode: metadata.ino(),
            },
            #[cfg(not(unix))]
            Err(error) => return Err(CheckoutError::File(git_dir.clone(), error.into())),
        };
        let branch = path.branch_by(until)?;
        let head = path
            .git_by(
                &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
                until,
            )?
            .found()?
            .map(|line| String::from_utf8_lossy(&line).oid())
            .transpose()?;
        let moves = if head.is_some() {
            path.head_log(branch.clone(), until)?
        } else {
            Vec::new()
        };
        Ok(Some(Checkout {
            root: root.clone(),
            folder: Folder::new(git_dir.clone(), common_dir.clone(), birth),
            branch,
            head,
            moves,
            deadline: until.deadline,
        }))
    }

    fn checkouts(&self, repository: &Repository) -> Result<Vec<PathBuf>, WorktreeError> {
        let listed = repository
            .root
            .git(&self.stop, &["worktree", "list", "--porcelain"])?
            .printed()?
            .text()?;
        Ok(listed
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            // Git writes `/` on Windows too; a path TJ compares uses the platform's separator.
            .map(|line| PathBuf::from(line).components().collect())
            .collect())
    }

    fn changes(&self, read: &Checkout) -> Result<Vec<Change>, CheckoutError> {
        let checkout = read.root.as_path();
        let until = Until {
            deadline: read.deadline,
            stop: &self.stop,
        };
        let printed = checkout
            .git_by(
                &[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--untracked-files=all",
                    // Git would run its own status in each gitlink, under that repository's
                    // configuration, so TJ reads them itself.
                    "--ignore-submodules=all",
                ],
                until,
            )?
            .printed()?;
        let mut paths = printed.status_paths();
        paths.extend(Self::hidden(checkout, until)?);
        paths.sort_by(|a, b| a.path.cmp(&b.path));
        paths.dedup_by(|a, b| a.path == b.path);
        // Each entry as itself, a link not followed, so its key changes whenever it does.
        let kinds: Vec<Option<fs::FileType>> = paths
            .iter()
            .map(|listed| {
                fs::symlink_metadata(checkout.join(&listed.path))
                    .ok()
                    .map(|m| m.file_type())
            })
            .collect();
        let files: Vec<&Path> = paths
            .iter()
            .zip(&kinds)
            .filter(|(_, kind)| kind.is_some_and(|k| k.is_file()))
            .map(|(listed, _)| listed.path.as_path())
            .collect();
        let mut hashed: HashMap<&Path, String> = files
            .iter()
            .copied()
            .zip(checkout.hash_all(&files, until)?)
            .collect();
        let mut changes = Vec::with_capacity(paths.len());
        for (listed, kind) in paths.iter().zip(kinds) {
            let entry = checkout.join(&listed.path);
            let content = match (hashed.remove(listed.path.as_path()), kind) {
                (Some(name), _) => name,
                (None, None) => "deleted".to_owned(),
                // A link, dangling or not, by the text of its target.
                (None, Some(kind)) if kind.is_symlink() => {
                    let target = fs::read_link(&entry)
                        .map_err(|e| CheckoutError::File(entry.clone(), e.into()))?;
                    format!("link:{}", target.to_string_lossy())
                }
                // A repository inside it, by its files, read without running Git there.
                (None, Some(_)) if entry.join(".git").exists() => format!(
                    "repository:{}",
                    checkout.hash_bytes(entry.files_now(until)?, until)?
                ),
                (None, Some(_)) => "folder".to_owned(),
            };
            changes.push(Change {
                path: listed.stored.clone(),
                content,
            });
        }
        // A gitlink whose repository is at another commit than the index records, a
        // submodule or a repository staged inside it, by that commit and its files, so a
        // commit or an edit there changes its key. Git never runs in it.
        for (listed, recorded) in checkout.gitlinks(until)? {
            let entry = checkout.join(&listed.path);
            if paths.iter().any(|p| p.path == listed.path) || !entry.join(".git").exists() {
                continue;
            }
            let head = entry.head_commit();
            if head.as_deref() == Some(recorded.as_str()) {
                continue;
            }
            changes.push(Change {
                path: listed.stored,
                content: format!(
                    "gitlink:{}:{}",
                    head.as_deref().unwrap_or("none"),
                    checkout.hash_bytes(entry.files_now(until)?, until)?
                ),
            });
        }
        let git_dir = read.folder.git_dir();
        for (marker, operation) in IN_PROGRESS {
            if git_dir.join(marker).exists() {
                changes.push(Change {
                    path: format!("{operation} in progress"),
                    content: "in-progress".to_owned(),
                });
            }
        }
        Ok(changes)
    }

    fn named(&self, repository: &Repository) -> Result<Vec<forge::Repository>, WorktreeError> {
        Ok(self
            .remotes(repository)?
            .into_iter()
            .filter_map(|(_, named)| named)
            .unique()
            .collect())
    }

    fn fetch(
        &self,
        repository: &Repository,
        names: &[forge::Repository],
        pulls: &[NonZeroU32],
        commits: &[Oid],
    ) -> Result<(), WorktreeError> {
        let remote = self.remote(repository, names)?;
        let heads: Vec<String> = pulls
            .iter()
            .map(|n| format!("refs/pull/{n}/head"))
            .collect();
        // Pruning drops the tracking branch of a branch the remote deleted, which no longer
        // puts a commit on a remote.
        let mut arguments = vec![
            "fetch",
            "--quiet",
            "--prune",
            "--no-write-fetch-head",
            remote.as_str(),
        ];
        arguments.extend(heads.iter().map(String::as_str));
        arguments.extend(commits.iter().map(Oid::as_str));
        // Bounded, so a stalled remote stops the look rather than holding it.
        let mut command = Command::new("git");
        command
            .args(["-c", "core.fsmonitor=false"])
            .arg("-C")
            .arg(&repository.root)
            .env("GIT_TERMINAL_PROMPT", "0");
        Answer::ask_until(command, &arguments, NETWORK_TIMEOUT, &self.stop)?.printed()?;
        Ok(())
    }

    fn default_head(
        &self,
        repository: &Repository,
        names: &[forge::Repository],
    ) -> Result<Option<Oid>, WorktreeError> {
        let remote = self.remote(repository, names)?;
        let head = format!("refs/remotes/{remote}/HEAD");
        let Some(target) = repository
            .root
            .git(&self.stop, &["symbolic-ref", "--quiet", &head])?
            .found()?
        else {
            return Ok(None);
        };
        let target = format!("{}^{{commit}}", target.text()?.trim());
        repository
            .root
            .git(&self.stop, &["rev-parse", "--verify", "--quiet", &target])?
            .found()?
            .map(|line| String::from_utf8_lossy(&line).oid())
            .transpose()
    }

    fn contains(
        &self,
        repository: &Repository,
        head: &Oid,
        commit: &Oid,
    ) -> Result<bool, WorktreeError> {
        let answer = repository.root.git(
            &self.stop,
            &[
                "merge-base",
                "--is-ancestor",
                commit.as_str(),
                head.as_str(),
            ],
        )?;
        Ok(answer.found()?.is_some())
    }

    fn first_parent(
        &self,
        repository: &Repository,
        commit: &Oid,
    ) -> Result<Option<Oid>, WorktreeError> {
        let parents = repository
            .root
            .git(
                &self.stop,
                &["rev-list", "--parents", "-n", "1", commit.as_str()],
            )?
            .printed()?
            .text()?;
        parents.split_whitespace().nth(1).map(str::oid).transpose()
    }

    fn reaches(&self, repository: &Repository, commit: &Oid) -> Result<Reach, WorktreeError> {
        let peeled = format!("{commit}^{{commit}}");
        if repository
            .root
            .git(&self.stop, &["rev-parse", "--verify", "--quiet", &peeled])?
            .found()?
            .is_none()
        {
            // Garbage collection pruned it, so nothing reaches it any more.
            return Ok(Reach {
                local: false,
                remote: false,
            });
        }
        let refs = repository
            .root
            .git(
                &self.stop,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    "--contains",
                    commit.as_str(),
                    "refs/heads",
                    "refs/remotes",
                ],
            )?
            .printed()?
            .text()?;
        let mut reach = Reach {
            local: refs.lines().any(|r| r.starts_with("refs/heads/")),
            remote: refs.lines().any(|r| r.starts_with("refs/remotes/")),
        };
        if !reach.local {
            let listed = repository
                .root
                .git(&self.stop, &["worktree", "list", "--porcelain"])?
                .printed()?
                .text()?;
            // A checkout before its first commit lists a `HEAD` of zeros, which reaches nothing.
            let heads = listed
                .lines()
                .filter_map(|l| l.strip_prefix("HEAD "))
                .filter(|head| !head.bytes().all(|b| b == b'0'));
            for head in heads {
                if let Ok(head) = Oid::parse(head)
                    && self.contains(repository, &head, commit)?
                {
                    reach.local = true;
                    break;
                }
            }
        }
        Ok(reach)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_goes_to_git_c_quoted() {
        assert_eq!(b"\"out.txt\"".c_quoted(), b"\"\\\"out.txt\\\"\"");
        assert_eq!(b"trail\r".c_quoted(), b"\"trail\\015\"");
        assert_eq!(b"a\nb\\c".c_quoted(), b"\"a\\012b\\\\c\"");
        assert_eq!(
            "caf\u{e9}".as_bytes().c_quoted(),
            "\"caf\u{e9}\"".as_bytes()
        );
    }

    #[test]
    fn a_reading_past_its_deadline_is_stopped_as_late() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert!(matches!(
            Git::default().checkout(here, Duration::ZERO),
            Err(CheckoutError::Late(_))
        ));
    }

    #[test]
    fn the_branch_before_a_checkout_or_rename_is_the_one_it_left() {
        let after = Some("b".to_owned());
        assert_eq!(
            "checkout: moving from main to b".branch_before(after.clone()),
            Some("main".to_owned())
        );
        assert_eq!(
            format!("checkout: moving from {} to b", "a".repeat(40)).branch_before(after.clone()),
            None
        );
        assert_eq!(
            "Branch: renamed refs/heads/old to refs/heads/b".branch_before(after.clone()),
            Some("old".to_owned())
        );
        assert_eq!("commit: two".branch_before(after.clone()), after);
    }

    #[test]
    fn a_remote_url_names_its_github_repository() {
        for url in [
            "https://github.com/paper/widget.git",
            "https://token@github.com/paper/widget",
            "git@github.com:paper/widget.git",
            "ssh://git@github.com/paper/widget.git/",
            "ssh://git@github.com:22/paper/widget",
            "git@github.com:paper/widget",
            "github.com:paper/widget.git",
            "https://www.github.com/paper/widget/",
        ] {
            assert_eq!(
                url.github_repository().map(|r| r.to_string()),
                Some("paper/widget".to_owned()),
                "{url}"
            );
        }
        for url in [
            "/srv/git/widget.git",
            "https://gitlab.com/paper/widget.git",
            "git@gitlab.com:paper/widget.git",
            "file:///srv/github.com/paper/widget",
        ] {
            assert!(url.github_repository().is_none(), "{url}");
        }
    }

    #[test]
    fn status_lists_each_path_once_and_skips_a_renames_origin() {
        let printed = b"1 .M N... 100644 100644 100644 a a f.txt\x002 R. N... 100644 100644 100644 a a R100 new.txt\x00old.txt\x00? untracked dir/x\x00";
        let paths: Vec<String> = printed
            .status_paths()
            .into_iter()
            .map(|listed| listed.stored)
            .collect();
        assert_eq!(paths, ["f.txt", "new.txt", "untracked dir/x"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_isnt_utf8_is_kept_byte_for_byte() {
        let listed = b"caf\xe9.txt".listed();
        assert_eq!(listed.stored, "/caf%E9%2Etxt");
        assert_eq!(listed.path.as_os_str().as_bytes(), b"caf\xe9.txt");
        assert_ne!(b"caf\xe8.txt".listed().stored, listed.stored);
        assert_eq!(b"caf\xc3\xa9.txt".listed().stored, "caf\u{e9}.txt");
    }
}
