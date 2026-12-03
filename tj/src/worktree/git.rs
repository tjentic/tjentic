//! Git as a look reads it: each checkout's branch, `HEAD` and `HEAD` log, its changes, and
//! which commits each head holds.

use std::{
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
};

use chrono::{DateTime, Utc};

use super::{Answer, GitError, Worktree, checked_out_branch};
use crate::domain::{
    forge::Oid,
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
        Self::Git(error.to_string())
    }
}

/// Run `git` in `folder`, reading without taking optional locks, so a read never rewrites a
/// checkout's index.
fn git(folder: &Path, arguments: &[&str]) -> Result<Answer, GitError> {
    let mut command = Command::new("git");
    command
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(folder)
        .env("GIT_TERMINAL_PROMPT", "0");
    Answer::ask(command, arguments)
}

/// The text Git printed.
fn text(bytes: Vec<u8>) -> Result<String, WorktreeError> {
    String::from_utf8(bytes).map_err(|e| WorktreeError::Git(e.to_string()))
}

fn parse_oid(text: &str) -> Result<Oid, WorktreeError> {
    Oid::parse(text.trim()).map_err(|e| WorktreeError::Git(e.to_string()))
}

fn seconds(text: &str) -> Result<DateTime<Utc>, WorktreeError> {
    text.trim()
        .parse::<i64>()
        .ok()
        .and_then(|s| DateTime::from_timestamp(s, 0))
        .ok_or_else(|| WorktreeError::Git(format!("`{text}` is not a time")))
}

/// A branch named in a `HEAD` log message, or `None` for a commit name, which a detached
/// `HEAD` shows.
fn branch_named(name: &str) -> Option<String> {
    let name = name.strip_prefix("refs/heads/").unwrap_or(name);
    (Oid::parse(name).is_err()).then(|| name.to_owned())
}

/// The branch checked out before the entry with `message`, given the one checked out after it.
fn branch_before(message: &str, after: Option<String>) -> Option<String> {
    if let Some(moved) = message.strip_prefix("checkout: moving from ")
        && let Some((from, _)) = moved.rsplit_once(" to ")
    {
        return branch_named(from);
    }
    if let Some(renamed) = message.strip_prefix("Branch: renamed ")
        && let Some((from, _)) = renamed.split_once(" to ")
    {
        return branch_named(from);
    }
    after
}

/// The checkout's whole `HEAD` log, oldest first. Each entry's branch is found walking back
/// from the branch checked out now, through the checkouts and renames the log records.
fn head_log(root: &Path, branch: Option<String>) -> Result<Vec<HeadMove>, WorktreeError> {
    let printed = git(
        root,
        &[
            "log",
            "--walk-reflogs",
            "--date=unix",
            "--format=%H%x1f%ct%x1f%gd%x1f%gs",
            "HEAD",
            "--",
        ],
    )?
    .printed()?;
    let mut moves = Vec::new();
    let mut current = branch;
    for line in text(printed)?.lines() {
        let mut fields = line.splitn(4, '\u{1f}');
        let (Some(oid), Some(committed), Some(selector), Some(message)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(WorktreeError::Git(format!(
                "unexpected HEAD log line `{line}`"
            )));
        };
        let at = selector
            .strip_prefix("HEAD@{")
            .and_then(|s| s.strip_suffix('}'))
            .ok_or_else(|| WorktreeError::Git(format!("unexpected selector `{selector}`")))?;
        moves.push(HeadMove::new(
            parse_oid(oid)?,
            seconds(at)?,
            seconds(committed)?,
            current.clone(),
        ));
        current = branch_before(message, current);
    }
    moves.reverse();
    Ok(moves)
}

/// The paths `git status --porcelain=v2 -z` lists.
fn status_paths(printed: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut records = printed.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let record = String::from_utf8_lossy(record);
        let fields = match record.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            Some(b'?' | b'!') => 2,
            _ => continue,
        };
        if let Some(path) = record.splitn(fields, ' ').nth(fields - 1) {
            paths.push(path.to_owned());
        }
        if record.starts_with('2') {
            // A rename's original path follows as its own record.
            records.next();
        }
    }
    paths
}

impl Git {
    /// The remote to fetch: the one whose `HEAD` names the default branch, else `origin`, else
    /// the only remote.
    fn remote(repository: &Repository) -> Result<String, WorktreeError> {
        let tree =
            Worktree::discover(&repository.root).map_err(|e| WorktreeError::Git(e.to_string()))?;
        if let Some(head) = tree
            .remote_head()
            .map_err(|e| WorktreeError::Git(e.to_string()))?
        {
            return Ok(head.remote);
        }
        let remotes = text(git(&repository.root, &["remote"])?.printed()?)?;
        let remotes: Vec<&str> = remotes.lines().collect();
        match remotes.as_slice() {
            [only] => Ok((*only).to_owned()),
            _ if remotes.contains(&"origin") => Ok("origin".to_owned()),
            _ => Err(WorktreeError::Git("no remote to fetch".to_owned())),
        }
    }

    /// The changes a hidden index flag keeps from `git status`: entries marked skip-worktree or
    /// assume-unchanged whose file is present.
    fn hidden(root: &Path) -> Result<Vec<String>, WorktreeError> {
        let printed = text(git(root, &["ls-files", "-v", "-z"])?.printed()?)?;
        Ok(printed
            .split('\0')
            .filter_map(|entry| entry.split_once(' '))
            .filter(|(tag, path)| {
                (*tag == "S" || tag.chars().all(|c| c.is_ascii_lowercase()))
                    && root.join(path).exists()
            })
            .map(|(_, path)| path.to_owned())
            .collect())
    }
}

impl Worktrees for Git {
    fn repository(&self, folder: &Path) -> Result<Option<Repository>, WorktreeError> {
        if !folder.is_dir() {
            return Ok(None);
        }
        let answer = git(
            folder,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--show-toplevel",
            ],
        )?;
        if !answer.output.status.success() {
            return Ok(None);
        }
        let printed = text(answer.printed()?)?;
        let mut lines = printed.lines();
        let (Some(common), Some(root)) = (lines.next(), lines.next()) else {
            return Ok(None);
        };
        Ok(Some(Repository {
            common_dir: PathBuf::from(common).components().collect(),
            root: PathBuf::from(root).components().collect(),
        }))
    }

    fn checkout(&self, path: &Path) -> Result<Option<Checkout>, WorktreeError> {
        let Some(repository) = self.repository(path)? else {
            return Ok(None);
        };
        if repository.root != path {
            return Ok(None);
        }
        let tree = Worktree::discover(path).map_err(|e| WorktreeError::Git(e.to_string()))?;
        let created = fs::metadata(tree.git_dir())
            .and_then(|m| m.created())
            .map_err(|_| WorktreeError::Gone(path.to_path_buf()))?;
        let branch = checked_out_branch(path)?;
        let head = git(path, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])?
            .found()?
            .map(|line| parse_oid(&String::from_utf8_lossy(&line)))
            .transpose()?;
        let moves = if head.is_some() {
            head_log(path, branch.clone())?
        } else {
            Vec::new()
        };
        Ok(Some(Checkout {
            root: repository.root,
            folder: Folder::new(tree.git_dir().to_path_buf(), created.into()),
            common_dir: repository.common_dir,
            branch,
            head,
            moves,
        }))
    }

    fn changes(&self, checkout: &Path) -> Result<Vec<Change>, WorktreeError> {
        let printed = git(
            checkout,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
        )?
        .printed()?;
        let mut paths = status_paths(&printed);
        paths.extend(Self::hidden(checkout)?);
        paths.sort();
        paths.dedup();
        let mut changes = Vec::with_capacity(paths.len());
        for path in paths {
            let file = checkout.join(&path);
            let content = if file.is_file() {
                let hashed = git(checkout, &["hash-object", "--no-filters", "--", &path])?;
                text(hashed.printed()?)?.trim().to_owned()
            } else if file.exists() {
                "folder".to_owned()
            } else {
                "deleted".to_owned()
            };
            changes.push(Change { path, content });
        }
        let git_dir = Worktree::discover(checkout)
            .map_err(|_| WorktreeError::Gone(checkout.to_path_buf()))?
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

    fn fetch(&self, repository: &Repository, pulls: &[NonZeroU32]) -> Result<(), WorktreeError> {
        let remote = Self::remote(repository)?;
        let heads: Vec<String> = pulls
            .iter()
            .map(|n| format!("refs/pull/{n}/head"))
            .collect();
        let mut arguments = vec!["fetch", "--quiet", "--no-write-fetch-head", remote.as_str()];
        arguments.extend(heads.iter().map(String::as_str));
        git(&repository.root, &arguments)?.printed()?;
        Ok(())
    }

    fn default_head(&self, repository: &Repository) -> Result<Option<Oid>, WorktreeError> {
        let tree =
            Worktree::discover(&repository.root).map_err(|e| WorktreeError::Git(e.to_string()))?;
        let Some(head) = tree
            .remote_head()
            .map_err(|e| WorktreeError::Git(e.to_string()))?
        else {
            return Ok(None);
        };
        let target = format!("{}^{{commit}}", head.target);
        git(
            &repository.root,
            &["rev-parse", "--verify", "--quiet", &target],
        )?
        .found()?
        .map(|line| parse_oid(&String::from_utf8_lossy(&line)))
        .transpose()
    }

    fn contains(
        &self,
        repository: &Repository,
        head: &Oid,
        commit: &Oid,
    ) -> Result<bool, WorktreeError> {
        let answer = git(
            &repository.root,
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
        let parents = text(
            git(
                &repository.root,
                &["rev-list", "--parents", "-n", "1", commit.as_str()],
            )?
            .printed()?,
        )?;
        parents.split_whitespace().nth(1).map(parse_oid).transpose()
    }

    fn reaches(&self, repository: &Repository, commit: &Oid) -> Result<Reach, WorktreeError> {
        let refs = text(
            git(
                &repository.root,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    "--contains",
                    commit.as_str(),
                    "refs/heads",
                    "refs/remotes",
                ],
            )?
            .printed()?,
        )?;
        let mut reach = Reach {
            local: refs.lines().any(|r| r.starts_with("refs/heads/")),
            remote: refs.lines().any(|r| r.starts_with("refs/remotes/")),
        };
        if !reach.local {
            let listed =
                text(git(&repository.root, &["worktree", "list", "--porcelain"])?.printed()?)?;
            for head in listed.lines().filter_map(|l| l.strip_prefix("HEAD ")) {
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
            branch_before("checkout: moving from main to b", after.clone()),
            Some("main".to_owned())
        );
        assert_eq!(
            branch_before(
                &format!("checkout: moving from {} to b", "a".repeat(40)),
                after.clone()
            ),
            None
        );
        assert_eq!(
            branch_before(
                "Branch: renamed refs/heads/old to refs/heads/b",
                after.clone()
            ),
            Some("old".to_owned())
        );
        assert_eq!(branch_before("commit: two", after.clone()), after);
    }

    #[test]
    fn status_lists_each_path_once_and_skips_a_renames_origin() {
        let printed = b"1 .M N... 100644 100644 100644 a a f.txt\x002 R. N... 100644 100644 100644 a a R100 new.txt\x00old.txt\x00? untracked dir/x\x00";
        assert_eq!(
            status_paths(printed),
            ["f.txt", "new.txt", "untracked dir/x"]
        );
    }
}
