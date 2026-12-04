use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use easy_ext::ext;
use thiserror::Error;

use super::{Answer, GitError, PathExt as _, Worktree};
use crate::{
    domain::session::ports::{
        Cause, Checkout, Folder, InspectError, OtherRepository, Restoration, RestoreError,
        Worktrees,
    },
    workspace::PathExt as _,
    workspace::{self, Registered},
};

/// The folder is not in a Git repository.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// The folder is not in a checkout.
    #[error("{} is not in a Git repository", .0.display())]
    Outside(PathBuf),
    /// The checkout cannot be read, as when Git refuses it as not the user's own.
    #[error("cannot read the repository's checkout")]
    Checkout(#[source] super::DiscoverError),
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

/// Paths in and beside a repository's folders.
#[ext(PathExt)]
impl Path {
    /// This path with the symlinks in its existing part resolved, so a folder that is gone can
    /// be compared with the registration Git kept for it.
    fn resolved(&self) -> PathBuf {
        self.resolve().unwrap_or_else(|| self.to_path_buf())
    }

    /// This path without the `\\?\` prefix Windows gives a resolved one, which Git can't use.
    fn plain(&self) -> PathBuf {
        dunce::simplified(self).to_path_buf()
    }

    /// Whether the folder that would hold this one is there.
    fn has_parent(&self) -> bool {
        self.parent().is_some_and(Path::is_dir)
    }

    /// The folder a worktree is written in before it is moved here, beside it, so a run that is
    /// cut off leaves that and never half a worktree where one is looked for.
    fn restoring(&self) -> Option<PathBuf> {
        let mut name = self.file_name()?.to_os_string();
        name.push(RESTORING);
        Some(self.with_file_name(name))
    }

    /// The checkout whose worktrees folder this path is in, or below, by the layout TJ places
    /// worktrees in: `<checkout>/.worktrees/<name>` and `<checkout>.worktrees/<name>`.
    fn layout_checkout(&self) -> Option<PathBuf> {
        self.ancestors().find_map(|ancestor| {
            let folder = ancestor.parent()?;
            let name = folder.file_name()?.to_str()?;
            if name == ".worktrees" {
                return folder.parent().map(Path::to_path_buf);
            }
            let checkout = name
                .strip_suffix(".worktrees")
                .filter(|name| !name.is_empty())?;
            Some(folder.with_file_name(checkout))
        })
    }

    /// Whether this folder is what an earlier restore left when it was cut off.
    fn is_restoring(&self) -> bool {
        self.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(RESTORING))
    }
}

/// What a folder written for a restore is named after: the worktree's folder, and this.
const RESTORING: &str = ".tj-restoring";

/// A repository, by one of its checkouts and every worktree Git registers for it.
#[derive(Debug)]
pub struct Repository {
    checkout: Worktree,
    common: PathBuf,
}

impl Repository {
    /// The repository of the checkout holding `directory`, or `Outside` when it holds none.
    pub fn discover(directory: &Path) -> Result<Self, DiscoverError> {
        let checkout =
            Worktree::discover(directory).map_err(|error| Self::refused(error, directory))?;
        let common = checkout.common_dir().map_err(DiscoverError::Common)?;
        Ok(Self { checkout, common })
    }

    /// Why Git found no checkout in `directory`: only a folder in no repository is `Outside`,
    /// and any other refusal, as for a repository it will not trust, is Git's own to report.
    fn refused(error: super::DiscoverError, directory: &Path) -> DiscoverError {
        if Self::is_outside(&error, directory) {
            DiscoverError::Outside(directory.to_path_buf())
        } else {
            DiscoverError::Checkout(error)
        }
    }

    /// Whether Git found no repository, and not that it refused the one it found: its words say
    /// it is in none, and no `.git` is in `folder` or above it. A `.git` whose repository is
    /// gone, as for a worktree whose registration was pruned, is a repository Git cannot read.
    fn is_outside(error: &super::DiscoverError, folder: &Path) -> bool {
        match error {
            super::DiscoverError::Root(error) => Self::finds_none(error, folder),
            _ => false,
        }
    }

    /// See [`Self::is_outside`].
    fn finds_none(error: &GitError, folder: &Path) -> bool {
        matches!(
            error,
            GitError::Rejected { message, .. } if message.contains("not a git repository")
        ) && !folder
            .ancestors()
            .any(|ancestor| ancestor.join(".git").exists())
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

    /// The checkouts of this repository: the one this was discovered from, and each worktree
    /// Git registers that has a folder of its own. Git lists a submodule's or a separate Git
    /// folder's checkout as that folder itself, which is none.
    fn checkouts(&self, registered: &[Registered]) -> Vec<PathBuf> {
        let common = self.common.resolved();
        std::iter::once(self.checkout.root().resolved())
            .chain(
                registered
                    .iter()
                    .filter(|entry| !entry.bare)
                    .map(|entry| entry.folder.resolved())
                    .filter(|folder| *folder != common),
            )
            .collect()
    }

    /// The folders TJ places worktrees in: `.worktrees` in each checkout, and
    /// `<checkout>.worktrees` beside it, where worktrees were once made.
    fn placement_folders(&self, registered: &[Registered]) -> Vec<PathBuf> {
        self.checkouts(registered)
            .iter()
            .flat_map(|checkout| {
                let mut name = checkout.file_name().map(std::ffi::OsStr::to_os_string);
                let beside = name.as_mut().map(|name| {
                    name.push(".worktrees");
                    checkout.with_file_name(name)
                });
                [Some(checkout.join(".worktrees")), beside]
            })
            .flatten()
            .collect()
    }

    /// Whether `folder` is the folder of a registered worktree, or directly in a folder TJ places
    /// worktrees in: where a worktree Git no longer shows once its folder is gone was.
    fn is_registered_or_placed(&self, folder: &Path, registered: &[Registered]) -> bool {
        self.checkouts(registered)
            .iter()
            .any(|checkout| checkout == folder)
            || folder.parent().is_some_and(|parent| {
                self.placement_folders(registered)
                    .iter()
                    .any(|placement| placement == parent)
            })
    }

    /// The Git folder shared by the repository `folder` is in, which is the same for every
    /// worktree of it, or `None` when it is in none. Git refusing or failing is an error, with
    /// Git's own words.
    fn common_of(folder: &Path) -> Result<Option<PathBuf>, GitError> {
        let mut git = Command::new("git");
        git.arg("-C").arg(folder);
        match Answer::ask(
            git,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .and_then(Answer::line)
        {
            Ok(line) => Ok(Some(PathBuf::from(line).components().collect())),
            Err(error) if Self::finds_none(&error, folder) => Ok(None),
            Err(error) => Err(error),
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
            let named = administrative.join(named.trim_end());
            let names_it = named.file_name().is_some_and(|name| name == ".git")
                && named
                    .parent()
                    .is_some_and(|parent| parent.resolved() == folder);
            if names_it {
                return Ok(Some(administrative));
            }
        }
        Ok(None)
    }

    /// Where the worktree registered in `administrative` was moved by hand, when a folder where
    /// TJ places worktrees holds a `.git` file that names it. A move anywhere else can't be
    /// found.
    fn moved_to(&self, administrative: &Path) -> Result<Option<PathBuf>, Cause> {
        let wanted = administrative.resolved();
        for placement in self.placement_folders(&self.registered()?) {
            let Ok(children) = fs::read_dir(&placement) else {
                continue;
            };
            for child in children {
                let child = child?.path();
                // A folder an earlier restore left names the registration too, and is not a move.
                if child.is_restoring() {
                    continue;
                }
                let Ok(pointer) = fs::read_to_string(child.join(".git")) else {
                    continue;
                };
                let Some(named) = pointer.trim_end().strip_prefix("gitdir: ") else {
                    continue;
                };
                if child.join(named).resolved() == wanted {
                    return Ok(Some(child));
                }
            }
        }
        Ok(None)
    }

    /// Write the files of the worktree whose registration is `administrative` from its own
    /// index into a folder beside `folder`, and move that to `folder` once whole. Its `.git`
    /// file is written last, in the form the registration's own `gitdir` has, relative or
    /// absolute, so the two point at each other and nothing needs repairing: Git's own repair
    /// would also write to every other worktree whose folder is there. The registration is only
    /// read. What this made is removed when a step fails.
    fn rebuild(&self, folder: &Path, administrative: &Path) -> Result<(), Cause> {
        let sibling = folder.restoring().ok_or("the folder has no name")?;
        // Resolved, as `folder` is below, to compare and take the one from the other; Git is given
        // the plain form of it.
        let resolved = administrative.canonicalize()?;
        let administrative = resolved.plain();
        let named = fs::read_to_string(administrative.join("gitdir"))?;
        let pointer = if Path::new(named.trim_end()).is_relative() {
            pathdiff::diff_paths(&resolved, folder.resolved())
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
            if Path::new(&named).resolved() != resolved {
                return Err(format!("git finds {named}, not {}", administrative.display()).into());
            }
            let here = folder.resolved();
            if !self
                .registered()?
                .iter()
                .any(|entry| entry.folder.resolved() == here)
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
}

impl Worktrees for Repository {
    fn contains(&self, folder: &Path) -> Result<bool, InspectError> {
        let folder = folder.resolved();
        // A folder that is there belongs to the repository whose Git folder it is in, which for
        // a worktree is shared and for a nested repository, a submodule or a separate Git
        // folder's checkout is its own.
        if folder.exists() {
            let common = Self::common_of(&folder).map_err(|error| InspectError {
                folder: folder.clone(),
                source: Box::new(error),
            })?;
            return Ok(common.is_some_and(|common| common.resolved() == self.common.resolved()));
        }
        // One that is gone was where Git registers a worktree, or in a folder TJ places them
        // in, or in a folder below one of those.
        let registered = self.registered().unwrap_or_default();
        Ok(folder
            .ancestors()
            .take_while(|ancestor| !ancestor.exists())
            .any(|ancestor| self.is_registered_or_placed(ancestor, &registered)))
    }

    fn inspect(&self, folder: &Path) -> Result<Folder, InspectError> {
        if !folder.exists() {
            return Ok(Folder::Missing);
        }
        // A folder in no repository is something else. Git refusing a folder, as for one it
        // does not trust, is not an answer about it, and is reported with Git's own words.
        let unreadable = |source: Cause| InspectError {
            folder: folder.to_path_buf(),
            source,
        };
        let tree = match Worktree::discover(folder) {
            Ok(tree) => tree,
            Err(error) if Self::is_outside(&error, folder) => return Ok(Folder::Other),
            Err(error) => return Err(unreadable(Box::new(error))),
        };
        let same_folder = tree.root().canonicalize().ok() == folder.canonicalize().ok();
        let common = tree
            .common_dir()
            .map_err(|error| unreadable(Box::new(error)))?;
        if !same_folder || common != self.common {
            return Ok(Folder::Other);
        }
        let branch = tree
            .root()
            .checked_out_branch()
            .map_err(|source| InspectError {
                folder: folder.to_path_buf(),
                source: Box::new(source),
            })?;
        Ok(Folder::Worktree(Checkout { branch }))
    }

    fn is_dir(&self, folder: &Path) -> bool {
        folder.is_dir()
    }

    fn restore(&self, folder: &Path) -> Result<Restoration, RestoreError> {
        let failed = |source: Cause| RestoreError::Git {
            folder: folder.to_path_buf(),
            source,
        };
        let registered = self.registered().map_err(|error| failed(Box::new(error)))?;
        let here = folder.resolved();
        let Some(own) = registered
            .iter()
            .find(|entry| entry.folder.resolved() == here)
        else {
            return Ok(Restoration::Forgotten);
        };
        if own.locked {
            return Err(RestoreError::Locked(folder.to_path_buf()));
        }
        let administrative = self
            .administrative(&here)
            .map_err(|error| failed(Box::new(error)))?
            .ok_or_else(|| failed("no registration names its folder".into()))?;
        // A worktree moved by hand is still registered at its old path, and a second folder
        // sharing its HEAD and index would let one change what the other, with the work in it,
        // reports.
        if let Some(moved) = self.moved_to(&administrative).map_err(failed)? {
            return Err(RestoreError::Moved(moved.plain()));
        }
        // Unmerged entries mean a merge or rebase stopped on a conflict: files written from
        // such an index would hold none of the conflict.
        let git_dir = format!("--git-dir={}", administrative.display());
        let unmerged = self
            .checkout
            .git(&[&git_dir, "ls-files", "--unmerged"])
            .and_then(Answer::printed)
            .map_err(|error| failed(Box::new(error)))?;
        if !unmerged.is_empty() {
            return Err(RestoreError::Unmerged(folder.to_path_buf()));
        }
        // A parent that is not there may be a drive that is not mounted, and nothing is made in
        // its place.
        if let Some(parent) = folder.parent()
            && !folder.has_parent()
        {
            return Err(RestoreError::NoParent(parent.to_path_buf()));
        }
        self.rebuild(folder, &administrative).map_err(failed)?;
        Ok(Restoration::Restored)
    }

    fn repository_of(&self, folder: &Path) -> Result<Option<OtherRepository>, InspectError> {
        // The repository the session's own folder is in. A folder that is gone is in the layout
        // of the repository it was a worktree of, if it is in one.
        let place = if folder.exists() {
            folder.to_path_buf()
        } else if let Some(checkout) = folder
            .layout_checkout()
            .filter(|checkout| checkout.exists())
        {
            checkout
        } else {
            return Ok(None);
        };
        let unreadable = |source: Cause| InspectError {
            folder: place.clone(),
            source,
        };
        let tree = match Worktree::discover(&place) {
            Ok(tree) => tree,
            Err(error) if Self::is_outside(&error, &place) => return Ok(None),
            Err(error) => return Err(unreadable(Box::new(error))),
        };
        let common = tree
            .common_dir()
            .map_err(|error| unreadable(Box::new(error)))?
            .resolved();
        if common == self.common.resolved() {
            return Ok(None);
        }
        // Where to run `tj recover --open` for it: its main checkout, which Git lists first, or
        // else its first worktree, as Git lists a submodule's or a separate Git folder's checkout
        // as that folder itself.
        let checkout = Self::listed(&tree)
            .unwrap_or_default()
            .into_iter()
            .find(|entry| !entry.bare && entry.folder.resolved() != common)
            .map_or_else(|| tree.root().to_path_buf(), |entry| entry.folder);
        Ok(Some(OtherRepository {
            git_folder: common.plain(),
            checkout: checkout.plain(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_git_whose_repository_is_gone_is_not_a_folder_in_no_repository() {
        let said = || GitError::Rejected {
            command: "rev-parse".to_owned(),
            message: "fatal: not a git repository: /gone/.git/worktrees/x".to_owned(),
        };
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        assert!(Repository::finds_none(&said(), &plain));
        // A worktree whose registration was pruned keeps its `.git` file, and Git cannot read
        // it: that is a refusal to report, not a folder in no repository.
        let kept = tmp.path().join("kept");
        std::fs::create_dir(&kept).unwrap();
        std::fs::write(kept.join(".git"), "gitdir: /gone/.git/worktrees/x\n").unwrap();
        assert!(!Repository::finds_none(&said(), &kept));
        // Git refusing a repository it will not trust is no more a folder in no repository.
        let dubious = GitError::Rejected {
            command: "rev-parse".to_owned(),
            message: "fatal: detected dubious ownership in repository at '/work'".to_owned(),
        };
        assert!(!Repository::finds_none(&dubious, &plain));
    }

    #[test]
    fn only_a_folder_in_no_repository_is_outside_and_any_other_refusal_keeps_gits_words() {
        let rejected = |message: &str| {
            super::super::DiscoverError::Root(GitError::Rejected {
                command: "rev-parse --show-toplevel".to_owned(),
                message: message.to_owned(),
            })
        };
        let folder = Path::new("/work/project");
        let outside = Repository::refused(
            rejected("fatal: not a git repository (or any of the parent directories): .git"),
            folder,
        );
        assert!(matches!(outside, DiscoverError::Outside(_)), "{outside}");
        let dubious = Repository::refused(
            rejected("fatal: detected dubious ownership in repository at '/work/project'"),
            folder,
        );
        let DiscoverError::Checkout(refused) = dubious else {
            panic!("{dubious:?}");
        };
        assert!(
            std::error::Error::source(&refused)
                .unwrap()
                .to_string()
                .contains("dubious ownership")
        );
    }
}
