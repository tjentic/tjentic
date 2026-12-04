use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Answer, GitError, PathExt as _, Worktree};
use crate::{
    domain::session::ports::{
        Checkout, Folder, Identity, InspectError, RecreateError, Recreation, Worktrees,
    },
    workspace::PathExt as _,
    workspace::{self, Workspace},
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

/// A worktree as Git registers it, though its folder may be missing.
#[derive(Debug)]
struct Registered {
    folder: PathBuf,
    /// The branch it holds. A worktree in the middle of a rebase or bisect holds none here.
    branch: Option<String>,
    locked: bool,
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

    /// The shared Git folder of the repository holding `folder`, which must exist.
    fn common_of(folder: &Path) -> Option<PathBuf> {
        Worktree::discover(folder).ok()?.common_dir().ok()
    }

    /// The registered worktrees, as Git lists them.
    fn registered(&self) -> Result<Vec<Registered>, GitError> {
        let listing = self
            .checkout
            .git(&["worktree", "list", "--porcelain"])?
            .printed()?;
        let listing = String::from_utf8_lossy(&listing);
        let mut found = Vec::new();
        for entry in listing.split("\n\n") {
            let mut folder = None;
            let mut branch = None;
            let mut locked = false;
            for line in entry.lines() {
                if let Some(path) = line.strip_prefix("worktree ") {
                    folder = Some(PathBuf::from(path));
                } else if let Some(name) = line.strip_prefix("branch refs/heads/") {
                    branch = Some(name.to_owned());
                } else if line == "locked" || line.starts_with("locked ") {
                    locked = true;
                }
            }
            if let Some(folder) = folder {
                found.push(Registered {
                    folder,
                    branch,
                    locked,
                });
            }
        }
        Ok(found)
    }

    /// Whether `folder` is in the old sibling folder of a registered checkout, `<checkout>.worktrees`,
    /// where worktrees were once made. Git forgets a worktree whose folder is gone once it prunes,
    /// and then no registration says a session there belonged to this repository.
    fn is_in_a_sibling_folder(&self, folder: &Path) -> bool {
        let Some(parent) = folder.parent() else {
            return false;
        };
        let Some(name) = parent
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".worktrees"))
            // `.worktrees` itself leaves no name, and is the folder under the checkout.
            .filter(|name| !name.is_empty())
        else {
            return false;
        };
        let Some(checkout) = parent
            .parent()
            .and_then(|beside| beside.canonicalize().ok())
            .map(|beside| beside.join(name))
        else {
            return false;
        };
        self.registered().is_ok_and(|registered| {
            registered.iter().any(|entry| {
                entry
                    .folder
                    .canonicalize()
                    .as_ref()
                    .unwrap_or(&entry.folder)
                    == &checkout
            })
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
    /// branch another worktree holds, even in the middle of a rebase or bisect. Git keeps the
    /// registration of a folder deleted by hand, so that one registration, and no other, is
    /// removed first when there is one: other missing worktrees may still be recreated.
    fn add(
        &self,
        folder: &Path,
        arguments: &[String],
        recreation: Recreation,
        stale: Option<&Registered>,
    ) -> Result<Recreation, RecreateError> {
        let git = |error| Self::failed(folder, error);
        if let Some(stale) = stale {
            // Git names the registration by the path it recorded, which may reach the folder
            // through a symlink the caller's path does not.
            let path = stale.folder.to_string_lossy();
            self.checkout
                .git_changing(&["worktree", "remove", "--force", "--", &path])
                .and_then(Answer::printed)
                .map_err(git)?;
        }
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
            Err(error) => Err(git(error)),
        }
    }

    fn failed(folder: &Path, source: GitError) -> RecreateError {
        RecreateError::Git {
            folder: folder.to_path_buf(),
            source: Box::new(source),
        }
    }

    /// Whether `folder` is directly under the `.worktrees` folder of the repository's primary
    /// checkout or of the checkout this was discovered from, where TJ places worktrees.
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
                created_at,
            },
        }))
    }

    fn is_dir(&self, folder: &Path) -> bool {
        folder.is_dir()
    }

    fn recreate(&self, folder: &Path, branch: &str) -> Result<Recreation, RecreateError> {
        let git = |error| Self::failed(folder, error);
        let registered = self.registered().map_err(git)?;
        let here = Self::resolved(folder);
        let own = registered
            .iter()
            .find(|entry| Self::resolved(&entry.folder) == here);
        if own.is_none() && !self.is_placed(&registered, &here) {
            return Err(RecreateError::NotItsOwn(folder.to_path_buf()));
        }
        if own.is_some_and(|entry| entry.locked) {
            return Err(RecreateError::Locked(folder.to_path_buf()));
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
        self.add(folder, &arguments, recreation, own)
    }

    fn repository_of(&self, folder: &Path) -> Option<PathBuf> {
        let nearest = folder.ancestors().find(|folder| folder.exists())?;
        let common = Self::common_of(nearest)?;
        if common == self.common {
            return None;
        }
        // A repository's shared folder is its `.git`, and the checkout holding it is the folder
        // above, unless the repository is bare.
        Some(match common.file_name() {
            Some(name) if name == ".git" => common.parent()?.to_path_buf(),
            _ => common,
        })
    }
}
