use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Answer, GitError, PathExt as _, Worktree};
use crate::{
    domain::session::ports::{
        Cause, Checkout, Folder, Identity, InspectError, RecreateError, Recreation, RestoreError,
        Worktrees,
    },
    workspace::PathExt as _,
    workspace::{self, Registered, Workspace},
};

/// The folder is not in a Git repository.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// The folder is not in a checkout.
    #[error("{} is not in a Git repository", .0.display())]
    Outside(PathBuf),
    /// The checkout cannot be read.
    #[error("cannot read the repository's checkout")]
    Checkout(#[source] super::DiscoverError),
    /// Git cannot list the repository's worktrees.
    #[error("cannot list the repository's worktrees")]
    Listing(#[source] workspace::DiscoverError),
    /// Git cannot name the repository's shared folder.
    #[error("cannot find the repository's Git folder")]
    Common(#[source] GitError),
}

/// `tj recover --open` could not take its lock on the repository.
#[derive(Debug, Error)]
pub enum LockError {
    /// Another run holds it.
    #[error("another `tj recover --open` is running for this repository")]
    Busy,
    /// The lock file could not be opened or locked.
    #[error("cannot lock the repository for `tj recover --open`")]
    Io(#[source] std::io::Error),
}

/// A repository's lock for one `tj recover --open` at a time, held until it is dropped.
#[derive(Debug)]
pub struct OpenLock {
    _file: fs::File,
}

/// A repository, by one of its checkouts and every worktree Git registers for it.
#[derive(Debug)]
pub struct Repository {
    checkout: Worktree,
    common: PathBuf,
    workspace: Workspace,
}

impl Repository {
    /// The repository of the checkout holding `directory`, or `Outside` when it holds none.
    pub fn discover(directory: &Path) -> Result<Self, DiscoverError> {
        let checkout = Worktree::discover(directory).map_err(|error| match error {
            super::DiscoverError::Root(_) => DiscoverError::Outside(directory.to_path_buf()),
            other => DiscoverError::Checkout(other),
        })?;
        let common = checkout.common_dir().map_err(DiscoverError::Common)?;
        let workspace = Workspace::discover(directory).map_err(DiscoverError::Listing)?;
        Ok(Self {
            checkout,
            common,
            workspace,
        })
    }

    /// The registered worktrees, as Git lists them.
    fn registered(&self) -> Result<Vec<Registered>, GitError> {
        Self::listed(&self.checkout)
    }

    /// The worktrees of the repository `checkout` is in, as its Git lists them: the main one
    /// first.
    fn listed(checkout: &Worktree) -> Result<Vec<Registered>, GitError> {
        match workspace::registered(checkout.root()) {
            Ok(Some(found)) => Ok(found),
            Ok(None) => Err(GitError::Rejected {
                command: "worktree list".to_owned(),
                message: "Git has no listing for it".to_owned(),
            }),
            Err(error) => Err(GitError::Execute(error)),
        }
    }

    /// Take this repository's lock for one `tj recover --open` at a time, which two runs would
    /// otherwise share the folders they write, and the sessions they open. It is held until the
    /// lock is dropped, or the process ends.
    pub fn lock_open(&self) -> Result<OpenLock, LockError> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.common.join("tj-recover.lock"))
            .map_err(LockError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(OpenLock { _file: file }),
            Err(fs::TryLockError::WouldBlock) => Err(LockError::Busy),
            Err(fs::TryLockError::Error(error)) => Err(LockError::Io(error)),
        }
    }

    /// The folders beside a registered checkout where worktrees were once made,
    /// `<checkout>.worktrees`, as the checkout's name and the folder beside it that holds them.
    fn sibling_folders(&self) -> Vec<PathBuf> {
        let Ok(registered) = self.registered() else {
            return Vec::new();
        };
        registered
            .iter()
            .filter(|entry| !entry.bare)
            .filter_map(|entry| {
                let checkout = Self::resolved(&entry.folder);
                let mut name = checkout.file_name()?.to_os_string();
                name.push(".worktrees");
                Some(checkout.with_file_name(name))
            })
            .collect()
    }

    /// Whether `folder`, or a folder above it, is directly in the old sibling folder of a
    /// registered checkout, `<checkout>.worktrees`, where worktrees were once made. Git forgets
    /// a worktree whose folder is gone once it prunes, and then no registration says a session
    /// there belonged to this repository. It says only where the session was: what is there
    /// now is checked before the session is opened.
    fn is_in_a_sibling_folder(&self, folder: &Path) -> bool {
        let siblings = self.sibling_folders();
        folder.ancestors().any(|ancestor| {
            ancestor
                .parent()
                .is_some_and(|parent| siblings.contains(&Self::resolved(parent)))
        })
    }

    /// Whether the local branch exists.
    fn has_local(&self, branch: &str) -> Result<bool, GitError> {
        let reference = format!("refs/heads/{branch}");
        Ok(self
            .checkout
            .git(&["show-ref", "--verify", "--quiet", &reference])?
            .found()?
            .is_some())
    }

    /// The remote to make a missing local branch from: `origin` when it has the branch, else the
    /// only remote that does.
    fn remote_with(&self, branch: &str) -> Result<Option<String>, RecreateError> {
        let git = |error| Self::failed(self.checkout.root(), error);
        let remotes = self
            .checkout
            .git(&["remote"])
            .and_then(Answer::printed)
            .map_err(git)?;
        let mut having = Vec::new();
        for remote in String::from_utf8_lossy(&remotes).lines() {
            let reference = format!("refs/remotes/{remote}/{branch}");
            let found = self
                .checkout
                .git(&["show-ref", "--verify", "--quiet", &reference])
                .and_then(Answer::found)
                .map_err(git)?;
            if found.is_some() {
                having.push(remote.to_owned());
            }
        }
        match having.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only.clone())),
            _ if having.iter().any(|remote| remote == "origin") => Ok(Some("origin".to_owned())),
            _ => Err(RecreateError::Ambiguous(branch.to_owned())),
        }
    }

    /// `path` with the symlinks in its existing part resolved, so a folder that is gone can be
    /// compared with the registration Git kept for it.
    fn resolved(path: &Path) -> PathBuf {
        path.resolve().unwrap_or_else(|| path.to_path_buf())
    }

    /// Run `git worktree add` with `arguments`, never forced, so Git's own refusals stand: a
    /// branch another worktree holds, even in the middle of a rebase or bisect.
    fn add(
        &self,
        folder: &Path,
        arguments: &[String],
        recreation: Recreation,
    ) -> Result<Recreation, RecreateError> {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match self
            .checkout
            .git_changing(&arguments)
            .and_then(Answer::printed)
        {
            Ok(_) => Ok(recreation),
            // A hook can refuse after Git made the folder, which is then there to be told of.
            Err(error) if folder.exists() => Err(RecreateError::Created {
                folder: folder.to_path_buf(),
                recreation,
                source: Box::new(error),
            }),
            Err(error) => Err(Self::failed(folder, error)),
        }
    }

    /// The folder in the repository's `worktrees` folder that holds the registration of the
    /// worktree at `folder`: the one whose `gitdir` file names `folder/.git`. A relative name is
    /// relative to that folder, as Git reads it.
    fn administrative(&self, folder: &Path) -> Result<Option<PathBuf>, std::io::Error> {
        for entry in fs::read_dir(self.common.join("worktrees"))? {
            let administrative = entry?.path();
            let Ok(named) = fs::read_to_string(administrative.join("gitdir")) else {
                continue;
            };
            let named = Self::joined(&administrative.canonicalize()?, Path::new(named.trim_end()));
            let names_it = named.file_name().is_some_and(|name| name == ".git")
                && named
                    .parent()
                    .is_some_and(|parent| Self::resolved(parent) == folder);
            if names_it {
                return Ok(Some(administrative));
            }
        }
        Ok(None)
    }

    /// `path` as `base` reaches it: itself when it is absolute, with `..` and `.` taken out.
    fn joined(base: &Path, path: &Path) -> PathBuf {
        let mut joined = PathBuf::new();
        for part in base.join(path).components() {
            match part {
                Component::ParentDir => {
                    joined.pop();
                }
                Component::CurDir => {}
                other => joined.push(other),
            }
        }
        joined
    }

    /// The folder a worktree is written in before it is moved to its place, so a run that is
    /// cut off leaves this and never half a worktree where one is looked for.
    fn restoring(folder: &Path) -> Option<PathBuf> {
        let name = folder.file_name()?.to_os_string();
        let mut name = name;
        name.push(".tj-restoring");
        Some(folder.with_file_name(name))
    }

    /// `path` without the `\\?\` prefix Windows gives a resolved one, which Git can't use.
    fn plain(path: &Path) -> PathBuf {
        match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(text) if !text.starts_with("UNC\\") => PathBuf::from(text),
            _ => path.to_path_buf(),
        }
    }

    /// `to` as a path from the folder `from`, both absolute, or `None` when they share no root, as
    /// on two drives.
    fn relative(from: &Path, to: &Path) -> Option<PathBuf> {
        let from: Vec<_> = from.components().collect();
        let to: Vec<_> = to.components().collect();
        let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        if shared == 0 {
            return None;
        }
        let mut path = PathBuf::new();
        for _ in &from[shared..] {
            path.push("..");
        }
        for part in &to[shared..] {
            path.push(part);
        }
        Some(path)
    }

    /// Write the files of the worktree whose registration is `administrative` from its own
    /// index into a folder beside `folder`, and move that to `folder` once whole. Its `.git`
    /// file is written last, in the form the registration's own `gitdir` has, relative or
    /// absolute, so the two point at each other and nothing needs repairing: Git's own repair
    /// would also write to every other worktree whose folder is there. The registration is only
    /// read. What this made is removed when a step fails.
    fn rebuild(&self, folder: &Path, administrative: &Path) -> Result<(), Cause> {
        let sibling = Self::restoring(folder).ok_or("the folder has no name")?;
        // Resolved, as `folder` is below, to compare and take the one from the other; Git is given
        // the plain form of it.
        let resolved = administrative.canonicalize()?;
        let administrative = Self::plain(&resolved);
        let named = fs::read_to_string(administrative.join("gitdir"))?;
        let relative = Path::new(named.trim_end()).is_relative();
        let pointer = if relative {
            Self::relative(&Self::resolved(folder), &resolved)
        } else {
            None
        }
        .unwrap_or_else(|| administrative.clone());
        // What an earlier run left when it was cut off is TJ's own, and never the worktree.
        match fs::remove_dir_all(&sibling) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(Box::new(error)),
        }
        fs::create_dir(&sibling)?;
        let built = (|| -> Result<(), Cause> {
            let mut git = Command::new("git");
            git.arg("-C").arg(&sibling);
            Answer::ask(
                git,
                &[
                    &format!("--git-dir={}", administrative.display()),
                    &format!("--work-tree={}", sibling.display()),
                    "checkout-index",
                    "--all",
                    "--force",
                ],
            )?
            .printed()?;
            fs::write(
                sibling.join(".git"),
                // Git writes forward slashes, on Windows too, and reads them.
                format!("gitdir: {}\n", pointer.to_string_lossy().replace('\\', "/")),
            )?;
            // The folder is the worktree Git registers before it is put in its place.
            let mut git = Command::new("git");
            git.arg("-C").arg(&sibling);
            let named =
                Answer::ask(git, &["rev-parse", "--path-format=absolute", "--git-dir"])?.line()?;
            if Self::resolved(Path::new(&named)) != resolved {
                return Err(format!("git finds {named}, not {}", administrative.display()).into());
            }
            let here = Self::resolved(folder);
            if !self
                .registered()?
                .iter()
                .any(|entry| Self::resolved(&entry.folder) == here)
            {
                return Err("git does not list the folder as a worktree".into());
            }
            fs::rename(&sibling, folder)?;
            Ok(())
        })();
        if let Err(error) = built {
            let _ = fs::remove_dir_all(&sibling);
            return Err(error);
        }
        Ok(())
    }

    fn failed(folder: &Path, source: GitError) -> RecreateError {
        RecreateError::Git {
            folder: folder.to_path_buf(),
            source: Box::new(source),
        }
    }

    /// Whether the folder that would hold `folder` is there.
    fn has_parent(folder: &Path) -> bool {
        folder.parent().is_some_and(Path::is_dir)
    }

    /// Whether `folder` is directly under the `.worktrees` folder of the repository's primary
    /// checkout or of the checkout this was discovered from, or in the sibling folder of a
    /// registered checkout, `<checkout>.worktrees`, where TJ places worktrees.
    fn is_placed(&self, registered: &[Registered], folder: &Path) -> bool {
        let Some(parent) = folder.parent() else {
            return false;
        };
        registered
            .first()
            .map(|primary| primary.folder.as_path())
            .into_iter()
            .chain([self.checkout.root()])
            .any(|checkout| Self::resolved(&checkout.join(".worktrees")) == parent)
            || self
                .sibling_folders()
                .iter()
                .any(|siblings| siblings == parent)
    }
}

impl Worktrees for Repository {
    fn contains(&self, folder: &Path) -> bool {
        self.workspace.contains(folder) || self.is_in_a_sibling_folder(folder)
    }

    fn inspect(&self, folder: &Path) -> Result<Folder, InspectError> {
        if !folder.exists() {
            return Ok(Folder::Missing);
        }
        let Ok(tree) = Worktree::discover(folder) else {
            return Ok(Folder::Other);
        };
        let same_folder = tree.root().canonicalize().ok() == folder.canonicalize().ok();
        if !same_folder || tree.common_dir().ok().as_ref() != Some(&self.common) {
            return Ok(Folder::Other);
        }
        let branch = tree
            .root()
            .checked_out_branch()
            .map_err(|source| InspectError {
                folder: folder.to_path_buf(),
                source: Box::new(source),
            })?;
        let created_at = fs::metadata(tree.git_dir())
            .and_then(|metadata| metadata.created())
            .ok()
            .map(DateTime::<Utc>::from);
        Ok(Folder::Worktree(Checkout {
            branch,
            identity: Identity {
                git_dir: tree.git_dir().to_path_buf(),
                common_dir: self.common.clone(),
                created_at,
            },
        }))
    }

    fn is_dir(&self, folder: &Path) -> bool {
        folder.is_dir()
    }

    fn is_common_dir(&self, common_dir: &Path) -> bool {
        Self::resolved(common_dir) == Self::resolved(&self.common)
    }

    fn restore(&self, folder: &Path) -> Result<Option<Recreation>, RestoreError> {
        let failed = |source: Cause| RestoreError::Git {
            folder: folder.to_path_buf(),
            source,
        };
        let registered = self.registered().map_err(|error| failed(Box::new(error)))?;
        let here = Self::resolved(folder);
        let Some(own) = registered
            .iter()
            .find(|entry| Self::resolved(&entry.folder) == here)
        else {
            return Ok(None);
        };
        if own.locked {
            return Err(RestoreError::Locked(folder.to_path_buf()));
        }
        let administrative = self
            .administrative(&here)
            .map_err(|error| failed(Box::new(error)))?
            .ok_or_else(|| failed("no registration names its folder".into()))?;
        // Unmerged entries mean a merge or rebase stopped on a conflict: files written from
        // such an index would hold none of the conflict.
        let git_dir = format!("--git-dir={}", administrative.display());
        let unmerged = self
            .checkout
            .git_changing(&[&git_dir, "ls-files", "--unmerged"])
            .and_then(Answer::printed)
            .map_err(|error| failed(Box::new(error)))?;
        if !unmerged.is_empty() {
            return Err(RestoreError::Unmerged(folder.to_path_buf()));
        }
        // A parent that is not there may be a drive that is not mounted, and nothing is made in
        // its place.
        if let Some(parent) = folder.parent()
            && !Self::has_parent(folder)
        {
            return Err(RestoreError::NoParent(parent.to_path_buf()));
        }
        self.rebuild(folder, &administrative).map_err(failed)?;
        Ok(Some(Recreation::Restored))
    }

    fn recreate(&self, folder: &Path, branch: &str) -> Result<Recreation, RecreateError> {
        let git = |error| Self::failed(folder, error);
        let registered = self.registered().map_err(git)?;
        let here = Self::resolved(folder);
        if !self.is_placed(&registered, &here) {
            return Err(RecreateError::NotItsOwn(folder.to_path_buf()));
        }
        // A parent that is not there may be a drive that is not mounted, and nothing is made in
        // its place.
        if let Some(parent) = folder.parent()
            && !Self::has_parent(folder)
        {
            return Err(RecreateError::NoParent(parent.to_path_buf()));
        }
        // Whatever Git registers as holding the branch holds it, though its folder is missing or
        // locked: it may return, and a second checkout of the branch would leave the two stale.
        let held = registered.iter().find(|entry| {
            entry.branch.as_deref() == Some(branch) && Self::resolved(&entry.folder) != here
        });
        if let Some(entry) = held {
            return Err(RecreateError::CheckedOut {
                branch: branch.to_owned(),
                at: entry.folder.clone(),
            });
        }
        // Git would read a name that starts with a dash as an option.
        if branch.starts_with('-') {
            return Err(RecreateError::NoBranch(branch.to_owned()));
        }
        let named = self
            .checkout
            .git(&["check-ref-format", "--branch", branch])
            .and_then(Answer::found)
            .map_err(git)?;
        if named.is_none() {
            return Err(RecreateError::NoBranch(branch.to_owned()));
        }
        let folder_argument = folder.to_string_lossy().into_owned();
        let (recreation, arguments) = if self.has_local(branch).map_err(git)? {
            let arguments = ["worktree", "add", "--", &folder_argument, branch];
            (
                Recreation::Local(branch.to_owned()),
                arguments.map(str::to_owned).to_vec(),
            )
        } else {
            let Some(remote) = self.remote_with(branch)? else {
                return Err(RecreateError::NoBranch(branch.to_owned()));
            };
            let start = format!("refs/remotes/{remote}/{branch}");
            let arguments = [
                "worktree",
                "add",
                "--track",
                "-b",
                branch,
                "--",
                &folder_argument,
                &start,
            ];
            (
                Recreation::Remote(format!("{remote}/{branch}")),
                arguments.map(str::to_owned).to_vec(),
            )
        };
        self.add(folder, &arguments, recreation)
    }

    fn repository_of(&self, folder: &Path) -> Option<PathBuf> {
        let nearest = folder.ancestors().find(|folder| folder.exists())?;
        let checkout = Worktree::discover(nearest).ok()?;
        let common = checkout.common_dir().ok()?;
        if common == self.common {
            return None;
        }
        // Git lists the main checkout first. A bare repository has none, and Git lists a
        // submodule's or a separate Git folder's checkout as that folder itself: neither is a
        // checkout, so the first one that is stands in, and else the checkout the folder is in.
        let listed = Self::listed(&checkout).ok()?;
        let main = listed
            .into_iter()
            .find(|entry| !entry.bare && Self::resolved(&entry.folder) != Self::resolved(&common))
            .map(|entry| entry.folder);
        Some(main.unwrap_or_else(|| checkout.root().to_path_buf()))
    }
}
