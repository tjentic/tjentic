use crate::domain::forge::{Oid, OidError};
use file_id::FileId;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    string::FromUtf8Error,
};
use thiserror::Error;

/// A checkout bound to the filesystem identity of its per-worktree Git directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Worktree {
    root: PathBuf,
    git_dir: PathBuf,
    device: u64,
    inode: u128,
}

/// A stored Git binding has no portable, absolute path representation.
#[derive(Debug, Error)]
#[error("worktree paths must be absolute UTF-8 paths")]
pub struct PathError;

/// A local Git query could not return its requested value.
#[derive(Debug, Error)]
pub enum GitError {
    /// Git could not be invoked.
    #[error("could not execute git")]
    Execute(#[source] io::Error),
    /// Git rejected the query.
    #[error("git {command} failed: {message}")]
    Rejected {
        /// The command's arguments.
        command: String,
        /// Git's diagnostic.
        message: String,
    },
    /// The database and native clients require a Unicode path.
    #[error("git returned a non-UTF-8 value")]
    Encoding(#[source] FromUtf8Error),
}

/// A repository or its per-worktree identity could not be inspected.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// The checkout root could not be located.
    #[error("could not locate the Git worktree root")]
    Root(#[source] GitError),
    /// The per-worktree metadata directory could not be located.
    #[error("could not locate the Git directory for this worktree")]
    Directory(#[source] GitError),
    /// The metadata directory could not be identified on disk.
    #[error("could not identify the registered Git directory")]
    Identity(#[source] io::Error),
    /// Git returned paths which cannot be bound to a workflow.
    #[error(transparent)]
    Path(#[from] PathError),
}

/// A checked-out revision could not be compared with a pull request.
#[derive(Debug, Error)]
pub enum HeadError {
    /// The checkout has no readable commit at HEAD.
    #[error("could not read the checked-out Git revision")]
    Git(#[source] GitError),
    /// Git returned an invalid object identifier.
    #[error(transparent)]
    Oid(#[from] OidError),
}

/// The branch whose committed files a repository's sessions start from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Branch {
    name: String,
    commit: Oid,
}

impl Branch {
    /// The ref it was read from, short enough to show.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn commit(&self) -> &Oid {
        &self.commit
    }
}

/// A query about commits got no answer.
#[derive(Debug, Error)]
pub enum QueryError {
    /// Git failed.
    #[error("git could not answer")]
    Git(#[source] GitError),
    /// Git named something that is not a commit.
    #[error("git named no commit")]
    Oid(#[source] OidError),
}

/// Why the default branch cannot be told.
#[derive(Debug, Error)]
pub enum DefaultBranchError {
    /// The repository cannot be asked.
    #[error("cannot ask the repository about its remotes")]
    Query(#[source] QueryError),
    /// A remote's `HEAD` names a branch that is gone, as after the remote renames its default.
    #[error(
        "refs/remotes/{remote}/HEAD names {target}, which does not exist: run `git fetch {remote}` and then `git remote set-head {remote} --auto`; a clone of a single branch needs `git remote set-branches {remote} '*'` first"
    )]
    Dangling {
        /// The remote.
        remote: String,
        /// The ref its `HEAD` names.
        target: String,
    },
}

/// A remote's `HEAD`: the remote and the ref that its `HEAD` names.
struct RemoteHead {
    remote: String,
    target: String,
}

/// A commit's file cannot be read.
#[derive(Debug, Error)]
pub enum FileError {
    /// A query failed, as one does for contents that a partial clone hasn't fetched.
    #[error("git could not read it; in a partial clone, `git show {object}` fetches it")]
    Git {
        /// The file, as `<commit>:<path>`.
        object: String,
        /// Why.
        #[source]
        source: GitError,
    },
    /// The path holds something other than a file, or passes through a symbolic link or a
    /// submodule.
    #[error("it is not a regular file there")]
    NotRegular,
}

/// A Git command that has run.
struct Answer {
    command: String,
    output: Output,
}

impl Answer {
    /// Run `git` with `arguments` after the options it already has.
    fn ask(git: Command, arguments: &[&str]) -> Result<Self, GitError> {
        Self::ask_with(git, arguments, "")
    }

    /// [`Self::ask`], with `input` on the command's standard input. The variables that point
    /// Git at a repository, as a hook's do, are removed, so that the directory decides it.
    fn ask_with(mut git: Command, arguments: &[&str], input: &str) -> Result<Self, GitError> {
        for variable in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
        ] {
            git.env_remove(variable);
        }
        let mut child = git
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(GitError::Execute)?;
        // The input is one line, which a pipe holds whole, and dropping the pipe ends it.
        child
            .stdin
            .take()
            .expect("stdin was piped")
            .write_all(input.as_bytes())
            .map_err(GitError::Execute)?;
        let output = child.wait_with_output().map_err(GitError::Execute)?;
        Ok(Self {
            command: arguments.join(" "),
            output,
        })
    }

    /// What the command printed, or its diagnostic when it failed.
    fn printed(self) -> Result<Vec<u8>, GitError> {
        if self.output.status.success() {
            Ok(self.output.stdout)
        } else {
            Err(GitError::Rejected {
                command: self.command,
                message: String::from_utf8_lossy(&self.output.stderr)
                    .trim_end()
                    .to_owned(),
            })
        }
    }

    /// [`Self::printed`], with `None` for exit status 1, by which a quiet query answers "none"
    /// or "no".
    fn found(self) -> Result<Option<Vec<u8>>, GitError> {
        if self.output.status.code() == Some(1) {
            Ok(None)
        } else {
            self.printed().map(Some)
        }
    }

    /// The one line the command printed.
    fn line(self) -> Result<String, GitError> {
        let mut value = String::from_utf8(self.printed()?).map_err(GitError::Encoding)?;
        if value.ends_with('\n') {
            value.pop();
        }
        Ok(value)
    }
}

fn rev_parse(directory: &Path, option: &'static str) -> Result<String, GitError> {
    let mut git = Command::new("git");
    git.arg("-C").arg(directory);
    Answer::ask(git, &["rev-parse", option])?.line()
}

impl Worktree {
    /// Resolve the same binding from the root or any subdirectory of a linked checkout.
    pub fn discover(directory: &Path) -> Result<Self, DiscoverError> {
        let root =
            PathBuf::from(rev_parse(directory, "--show-toplevel").map_err(DiscoverError::Root)?);
        let git_dir = PathBuf::from(
            rev_parse(directory, "--absolute-git-dir").map_err(DiscoverError::Directory)?,
        );
        let (device, inode) =
            match file_id::get_file_id(&git_dir).map_err(DiscoverError::Identity)? {
                FileId::Inode {
                    device_id,
                    inode_number,
                } => (device_id, u128::from(inode_number)),
                FileId::LowRes {
                    volume_serial_number,
                    file_index,
                } => (u64::from(volume_serial_number), u128::from(file_index)),
                FileId::HighRes {
                    volume_serial_number,
                    file_id,
                } => (volume_serial_number, file_id),
            };
        // Git prints forward slashes on Windows. Bind the same native spelling as Python.
        if !root.is_absolute() || !git_dir.is_absolute() {
            return Err(DiscoverError::Path(PathError));
        }
        Ok(Self {
            root: root.components().collect(),
            git_dir: git_dir.components().collect(),
            device,
            inode,
        })
    }

    /// Return the directory where the item is registered.
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Return this worktree's own Git metadata directory.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }
    /// Return the metadata directory's device number or volume serial number.
    pub fn device(&self) -> u64 {
        self.device
    }
    /// Return the metadata directory's inode or Windows file identifier.
    pub fn inode(&self) -> u128 {
        self.inode
    }
    /// Read the commit currently checked out in this worktree.
    pub fn head(&self) -> Result<Oid, HeadError> {
        Ok(Oid::parse(
            &rev_parse(&self.root, "HEAD^{commit}").map_err(HeadError::Git)?,
        )?)
    }

    /// The Git folder that every worktree of this clone shares.
    pub(crate) fn common_dir(&self) -> Result<PathBuf, GitError> {
        let folder = self
            .git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?
            .line()?;
        Ok(PathBuf::from(folder).components().collect())
    }

    /// The default branch of the remote that names one, `origin` where several do. The local
    /// branch stands for it when it already contains it, as after a merge not yet pushed.
    /// Without such a remote it is the primary worktree's commit, and there is none before the
    /// first commit.
    pub(crate) fn default_branch(&self) -> Result<Option<Branch>, DefaultBranchError> {
        const PRIMARY: &str = "main-worktree/HEAD";
        let Some(RemoteHead { remote, target }) =
            self.remote_head().map_err(DefaultBranchError::Query)?
        else {
            let primary = self.commit(PRIMARY).map_err(DefaultBranchError::Query)?;
            return Ok(primary.map(|commit| Branch {
                name: PRIMARY.to_owned(),
                commit,
            }));
        };
        let Some(commit) = self.commit(&target).map_err(DefaultBranchError::Query)? else {
            return Err(DefaultBranchError::Dangling { remote, target });
        };
        if let Some(branch) = target.strip_prefix(&format!("refs/remotes/{remote}/"))
            && let Some(local) = self
                .commit(&format!("refs/heads/{branch}"))
                .map_err(DefaultBranchError::Query)?
            && self
                .is_ancestor(&commit, &local)
                .map_err(|source| DefaultBranchError::Query(QueryError::Git(source)))?
        {
            return Ok(Some(Branch {
                name: branch.to_owned(),
                commit: local,
            }));
        }
        Ok(Some(Branch {
            name: target.trim_start_matches("refs/remotes/").to_owned(),
            commit,
        }))
    }

    /// The `HEAD` that names the default branch: `origin`'s, or else the only remote's. A
    /// `HEAD` whose branch is gone still counts, and one that names no branch doesn't.
    fn remote_head(&self) -> Result<Option<RemoteHead>, QueryError> {
        let remotes = self
            .git(&["remote"])
            .and_then(Answer::printed)
            .map_err(QueryError::Git)?;
        let remotes = String::from_utf8(remotes)
            .map_err(|source| QueryError::Git(GitError::Encoding(source)))?;
        let mut heads = Vec::new();
        for remote in remotes.lines() {
            let head = format!("refs/remotes/{remote}/HEAD");
            // A remote can be named by a URL, as a partial fetch from one writes it. No ref is
            // under such a name, and asking for one is an error.
            if self
                .git(&["check-ref-format", &head])
                .and_then(Answer::found)
                .map_err(QueryError::Git)?
                .is_none()
            {
                continue;
            }
            // `for-each-ref` would leave out a `HEAD` whose branch is gone.
            let Some(target) = self
                .git(&["symbolic-ref", "--quiet", &head])
                .and_then(Answer::found)
                .map_err(QueryError::Git)?
            else {
                continue;
            };
            let head = RemoteHead {
                remote: remote.to_owned(),
                target: String::from_utf8_lossy(&target).trim_end().to_owned(),
            };
            if remote == "origin" {
                return Ok(Some(head));
            }
            heads.push(head);
        }
        let last = heads.pop();
        Ok(last.filter(|_| heads.is_empty()))
    }

    /// Where the checked-out branch left `commit`: every merge base of the two. There is none
    /// before the first commit or between unrelated histories.
    pub(crate) fn merge_bases(&self, commit: &Oid) -> Result<Vec<Oid>, QueryError> {
        if self.commit("HEAD")?.is_none() {
            return Ok(Vec::new());
        }
        let found = self
            .git(&["merge-base", "--all", "HEAD", commit.as_str()])
            .and_then(Answer::found)
            .map_err(QueryError::Git)?;
        String::from_utf8_lossy(&found.unwrap_or_default())
            .lines()
            .map(|line| Oid::parse(line).map_err(QueryError::Oid))
            .collect()
    }

    /// The bytes of a regular file as `commit` holds it, or `None` where it holds nothing.
    /// `file` is relative to the root, with `/` between its parts.
    pub(crate) fn file_at(&self, commit: &Oid, file: &str) -> Result<Option<Vec<u8>>, FileError> {
        let unread = |source| FileError::Git {
            object: format!("{}:{file}", commit.as_str()),
            source,
        };
        let entry = self.entry_at(commit, file).map_err(unread)?;
        if entry.is_empty() {
            // `ls-tree` also prints nothing where a folder above the file is a link or a
            // submodule, which a checkout reads through.
            for (end, _) in file.match_indices('/') {
                let above = self.entry_at(commit, &file[..end]).map_err(unread)?;
                if above.is_empty() || above.starts_with("040000 tree ") {
                    continue;
                }
                if !above.starts_with("120000 ")
                    || self.leads_somewhere(commit, file).map_err(unread)?
                {
                    return Err(FileError::NotRegular);
                }
            }
            return Ok(None);
        }
        let mut fields = entry.split([' ', '\t']);
        let (Some("100644" | "100755"), Some("blob"), Some(object)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(FileError::NotRegular);
        };
        self.git(&["cat-file", "blob", object])
            .and_then(Answer::printed)
            .map(Some)
            .map_err(unread)
    }

    /// What `commit` holds at `path`, as `<mode> <type> <object>\t<path>`, or nothing.
    fn entry_at(&self, commit: &Oid, path: &str) -> Result<String, GitError> {
        let entry = self
            .git(&["ls-tree", "-z", commit.as_str(), "--", path])
            .and_then(Answer::printed)?;
        Ok(String::from_utf8_lossy(&entry).into_owned())
    }

    /// Whether `path`, followed through the links that `commit` holds, names something or
    /// leaves the repository, where Git cannot look.
    fn leads_somewhere(&self, commit: &Oid, path: &str) -> Result<bool, GitError> {
        let answer = Answer::ask_with(
            self.history(),
            &["cat-file", "--batch-check", "--follow-symlinks"],
            &format!("{}:{path}\n", commit.as_str()),
        )?
        .printed()?;
        // A link whose end is not in the commit is answered `dangling <size>`.
        Ok(!answer.starts_with(b"dangling "))
    }

    /// Run a query of this repository's history.
    fn git(&self, arguments: &[&str]) -> Result<Answer, GitError> {
        Answer::ask(self.history(), arguments)
    }

    /// Git for a query of this repository's history. It ignores replacement objects, and a
    /// partial clone must not contact its promisor remote just to answer it.
    fn history(&self) -> Command {
        let mut git = Command::new("git");
        git.arg("--no-replace-objects")
            .arg("-C")
            .arg(&self.root)
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "");
        git
    }

    /// The commit that `revision` names, if it names one.
    fn commit(&self, revision: &str) -> Result<Option<Oid>, QueryError> {
        let revision = format!("{revision}^{{commit}}");
        self.git(&["rev-parse", "--verify", "--quiet", &revision])
            .and_then(Answer::found)
            .map_err(QueryError::Git)?
            .map(|line| {
                Oid::parse(String::from_utf8_lossy(&line).trim_end()).map_err(QueryError::Oid)
            })
            .transpose()
    }

    /// Whether `descendant`'s history holds `ancestor`.
    fn is_ancestor(&self, ancestor: &Oid, descendant: &Oid) -> Result<bool, GitError> {
        let answer = self
            .git(&[
                "merge-base",
                "--is-ancestor",
                ancestor.as_str(),
                descendant.as_str(),
            ])?
            .found()?;
        Ok(answer.is_some())
    }
}
