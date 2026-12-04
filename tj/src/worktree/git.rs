//! Git as a look reads it: each checkout's branch, `HEAD` and `HEAD` log, its changes, and
//! which commits each head holds.

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt as _;
use std::{
    fs, io,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    str,
    sync::atomic::AtomicBool,
};

use chrono::{DateTime, Utc};
use easy_ext::ext;

use super::{Answer, GitError, NETWORK_TIMEOUT, PathExt as _, Worktree};
use crate::domain::{
    forge::{self, Oid},
    session::work::{
        Folder, HeadMove,
        ports::{Change, Checkout, Reach, Repository, WorktreeError, Worktrees},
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

/// The `git` command on `PATH`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Git;

impl From<GitError> for WorktreeError {
    fn from(error: GitError) -> Self {
        Self::Git(Box::new(error))
    }
}

/// Git printed something TJ couldn't read.
fn unreadable(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> WorktreeError {
    WorktreeError::Git(error.into())
}

/// A path Git listed: as TJ records it, and as the file system names it.
struct Listed {
    /// The path as text, with any bytes that aren't UTF-8 replaced.
    shown: String,
    /// The path byte for byte, relative to the checkout.
    path: PathBuf,
}

/// Folders Git reads.
#[ext(PathExt)]
impl Path {
    /// Run `git` in this folder, reading without taking optional locks, so a read never
    /// rewrites a checkout's index.
    fn git(&self, arguments: &[&str]) -> Result<Answer, GitError> {
        Answer::ask(self.git_command(), arguments)
    }

    /// `git` in this folder, without optional locks and without asking for a password.
    fn git_command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(self)
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    /// The object name of the content of `file`, relative to this checkout, as it is now.
    fn hash(&self, file: &Path) -> Result<String, WorktreeError> {
        let mut command = self.git_command();
        command
            .args(["hash-object", "--no-filters", "--"])
            .arg(file);
        let output = Answer::prepare(command, &[])
            .output()
            .map_err(GitError::Execute)?;
        let answer = Answer {
            command: format!("hash-object --no-filters -- {}", file.display()),
            output,
        };
        Ok(answer.printed()?.text()?.trim().to_owned())
    }

    /// This checkout's whole `HEAD` log, oldest first. Each entry's branch is found walking
    /// back from `branch`, the one checked out now, through the checkouts and renames the log
    /// records.
    fn head_log(&self, branch: Option<String>) -> Result<Vec<HeadMove>, WorktreeError> {
        let printed = self
            .git(&[
                "log",
                // `log.showSignature` would add a signature's lines to a signed commit's entry.
                "--no-show-signature",
                "--walk-reflogs",
                "--date=unix",
                "--format=%H%x1f%ct%x1f%gd%x1f%gs",
                "HEAD",
                "--",
            ])?
            .printed()?;
        let mut moves = Vec::new();
        let mut current = branch;
        for line in printed.text()?.lines() {
            let mut fields = line.splitn(4, '\u{1f}');
            let (Some(oid), Some(committed), Some(selector), Some(message)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(unreadable(format!("unexpected HEAD log line `{line}`")));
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

    /// A path Git printed, byte for byte. Git prints a path on Windows as UTF-8.
    fn listed(&self) -> Listed {
        let shown = String::from_utf8_lossy(self).into_owned();
        #[cfg(unix)]
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(self));
        #[cfg(not(unix))]
        let path = PathBuf::from(&shown);
        Listed { shown, path }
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
    /// The remote that is `hosted`. When a remote's URL names a GitHub repository, it is the
    /// one naming `hosted`, `origin` first, and none naming another is ever chosen in its
    /// place. When none names one, as a local mirror's doesn't, it is the one whose `HEAD`
    /// names the default branch, else `origin`, else the only remote.
    fn remote(
        repository: &Repository,
        hosted: &forge::Repository,
    ) -> Result<String, WorktreeError> {
        let listed = repository.root.git(&["remote"])?.printed()?.text()?;
        let remotes: Vec<&str> = listed.lines().collect();
        let mut named = Vec::new();
        let mut on_github = false;
        for remote in &remotes {
            let key = format!("remote.{remote}.url");
            let Some(url) = repository.root.git(&["config", "--get", &key])?.found()? else {
                continue;
            };
            if let Some(repository) = url.text()?.trim().github_repository() {
                on_github = true;
                if repository.is(hosted) {
                    named.push(*remote);
                }
            }
        }
        if on_github {
            return named
                .iter()
                .find(|r| **r == "origin")
                .or_else(|| named.first())
                .map(|r| (*r).to_owned())
                .ok_or_else(|| unreadable(format!("no remote is {hosted}")));
        }
        let tree = Worktree::discover(&repository.root).map_err(unreadable)?;
        if let Some(head) = tree.remote_head().map_err(unreadable)? {
            return Ok(head.remote);
        }
        match remotes.as_slice() {
            [only] => Ok((*only).to_owned()),
            _ if remotes.contains(&"origin") => Ok("origin".to_owned()),
            _ => Err(unreadable("no remote to fetch")),
        }
    }

    /// The changes a hidden index flag keeps from `git status`: entries marked skip-worktree or
    /// assume-unchanged whose file is present.
    fn hidden(root: &Path) -> Result<Vec<Listed>, WorktreeError> {
        let printed = root.git(&["ls-files", "-v", "-z"])?.printed()?;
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
        let answer = folder.git(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-toplevel",
        ])?;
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
        common_dir.git(&["rev-parse", "--git-dir"])?.printed()?;
        Ok(Some(Repository {
            common_dir: common_dir.to_path_buf(),
            root: common_dir.to_path_buf(),
        }))
    }

    fn checkout(&self, path: &Path) -> Result<Option<Checkout>, WorktreeError> {
        let Some(repository) = self.repository(path)? else {
            return Ok(None);
        };
        if repository.root != path {
            return Ok(None);
        }
        let tree = Worktree::discover(path).map_err(unreadable)?;
        let created = fs::metadata(tree.git_dir())
            .and_then(|m| m.created())
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => WorktreeError::Gone(path.to_path_buf()),
                _ => WorktreeError::File(tree.git_dir().to_path_buf(), e),
            })?;
        let branch = path.checked_out_branch()?;
        let head = path
            .git(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])?
            .found()?
            .map(|line| String::from_utf8_lossy(&line).oid())
            .transpose()?;
        let moves = if head.is_some() {
            path.head_log(branch.clone())?
        } else {
            Vec::new()
        };
        Ok(Some(Checkout {
            root: repository.root,
            folder: Folder::new(
                tree.git_dir().to_path_buf(),
                repository.common_dir,
                created.into(),
            ),
            branch,
            head,
            moves,
        }))
    }

    fn checkouts(&self, repository: &Repository) -> Result<Vec<PathBuf>, WorktreeError> {
        let listed = repository
            .root
            .git(&["worktree", "list", "--porcelain"])?
            .printed()?
            .text()?;
        Ok(listed
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from)
            .collect())
    }

    fn changes(&self, checkout: &Path) -> Result<Vec<Change>, WorktreeError> {
        let printed = checkout
            .git(&[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ])?
            .printed()?;
        let mut paths = printed.status_paths();
        paths.extend(Self::hidden(checkout)?);
        paths.sort_by(|a, b| a.path.cmp(&b.path));
        paths.dedup_by(|a, b| a.path == b.path);
        let mut changes = Vec::with_capacity(paths.len());
        for listed in paths {
            let file = checkout.join(&listed.path);
            let content = if file.is_file() {
                checkout.hash(&listed.path)?
            } else if file.exists() {
                "folder".to_owned()
            } else {
                "deleted".to_owned()
            };
            changes.push(Change {
                path: listed.shown,
                content,
            });
        }
        let git_dir = Worktree::discover(checkout)
            .map_err(unreadable)?
            .git_dir()
            .to_path_buf();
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

    fn fetch(
        &self,
        repository: &Repository,
        hosted: &forge::Repository,
        pulls: &[NonZeroU32],
    ) -> Result<(), WorktreeError> {
        let remote = Self::remote(repository, hosted)?;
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
        // Bounded, so a stalled remote stops the look rather than holding it.
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&repository.root)
            .env("GIT_TERMINAL_PROMPT", "0");
        Answer::ask_until(
            command,
            &arguments,
            NETWORK_TIMEOUT,
            &AtomicBool::new(false),
        )?
        .printed()?;
        Ok(())
    }

    fn default_head(
        &self,
        repository: &Repository,
        hosted: &forge::Repository,
    ) -> Result<Option<Oid>, WorktreeError> {
        let remote = Self::remote(repository, hosted)?;
        let head = format!("refs/remotes/{remote}/HEAD");
        let Some(target) = repository
            .root
            .git(&["symbolic-ref", "--quiet", &head])?
            .found()?
        else {
            return Ok(None);
        };
        let target = format!("{}^{{commit}}", target.text()?.trim());
        repository
            .root
            .git(&["rev-parse", "--verify", "--quiet", &target])?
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
        let answer = repository.root.git(&[
            "merge-base",
            "--is-ancestor",
            commit.as_str(),
            head.as_str(),
        ])?;
        Ok(answer.found()?.is_some())
    }

    fn first_parent(
        &self,
        repository: &Repository,
        commit: &Oid,
    ) -> Result<Option<Oid>, WorktreeError> {
        let parents = repository
            .root
            .git(&["rev-list", "--parents", "-n", "1", commit.as_str()])?
            .printed()?
            .text()?;
        parents.split_whitespace().nth(1).map(str::oid).transpose()
    }

    fn reaches(&self, repository: &Repository, commit: &Oid) -> Result<Reach, WorktreeError> {
        let peeled = format!("{commit}^{{commit}}");
        if repository
            .root
            .git(&["rev-parse", "--verify", "--quiet", &peeled])?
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
            .git(&[
                "for-each-ref",
                "--format=%(refname)",
                "--contains",
                commit.as_str(),
                "refs/heads",
                "refs/remotes",
            ])?
            .printed()?
            .text()?;
        let mut reach = Reach {
            local: refs.lines().any(|r| r.starts_with("refs/heads/")),
            remote: refs.lines().any(|r| r.starts_with("refs/remotes/")),
        };
        if !reach.local {
            let listed = repository
                .root
                .git(&["worktree", "list", "--porcelain"])?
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
            .map(|listed| listed.shown)
            .collect();
        assert_eq!(paths, ["f.txt", "new.txt", "untracked dir/x"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_isnt_utf8_is_kept_byte_for_byte() {
        let listed = b"caf\xe9.txt".listed();
        assert_eq!(listed.shown, "caf\u{fffd}.txt");
        assert_eq!(listed.path.as_os_str().as_bytes(), b"caf\xe9.txt");
    }
}
