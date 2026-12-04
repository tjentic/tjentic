use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use easy_ext::ext;
use thiserror::Error;

use super::{Answer, GitError, PathExt as _, Worktree};
use crate::{
    domain::session::ports::{
        Cause, Checkout, Folder, InspectError, LockError, Repositories, Restoration, RestoreError,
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

/// A repository's lock for one `tj recover` at a time, held until it is dropped.
#[derive(Debug)]
pub struct OpenLock {
    _file: Option<fs::File>,
}

impl OpenLock {
    /// Take the lock held by the file at `path`, and write this process's ID in it, so a run that
    /// finds it held can name the holder.
    fn take(path: &Path) -> Result<Self, LockError> {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(|error| LockError::Io(Box::new(error)))?;
        match file.try_lock() {
            Ok(()) => {
                let written = file
                    .set_len(0)
                    .and_then(|()| write!(file, "{}", std::process::id()));
                written.map_err(|error| LockError::Io(Box::new(error)))?;
                Ok(Self { _file: Some(file) })
            }
            Err(fs::TryLockError::WouldBlock) => Err(LockError::Busy(
                fs::read_to_string(path)
                    .ok()
                    .and_then(|text| text.trim().parse().ok()),
            )),
            Err(fs::TryLockError::Error(error)) => Err(LockError::Io(Box::new(error))),
        }
    }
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
        if Self::is_outside(&error) {
            DiscoverError::Outside(directory.to_path_buf())
        } else {
            DiscoverError::Checkout(error)
        }
    }

    /// Whether Git found no repository, and not that it refused the one it found.
    fn is_outside(error: &super::DiscoverError) -> bool {
        matches!(
            error,
            super::DiscoverError::Root(GitError::Rejected { message, .. })
                if message.contains("not a git repository")
        )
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

    /// Take this repository's lock for one `tj recover` at a time, which two runs would
    /// otherwise share the folders they write, and the sessions they open. It is held until the
    /// lock is dropped, or the process ends.
    pub fn lock_open(&self) -> Result<OpenLock, LockError> {
        OpenLock::take(&self.common.join("tj-recover.lock"))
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
    /// worktree of it, or `None` when it is in none.
    fn common_of(folder: &Path) -> Option<PathBuf> {
        let mut git = Command::new("git");
        git.arg("-C").arg(folder);
        let line = Answer::ask(
            git,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .ok()?
        .line()
        .ok()?;
        Some(PathBuf::from(line).components().collect())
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
    fn contains(&self, folder: &Path) -> bool {
        let folder = folder.resolved();
        // A folder that is there belongs to the repository whose Git folder it is in, which for
        // a worktree is shared and for a nested repository, a submodule or a separate Git
        // folder's checkout is its own.
        if folder.exists() {
            return Self::common_of(&folder)
                .is_some_and(|common| common.resolved() == self.common.resolved());
        }
        // One that is gone was where Git registers a worktree, or in a folder TJ places them
        // in, or in a folder below one of those.
        let registered = self.registered().unwrap_or_default();
        folder
            .ancestors()
            .take_while(|ancestor| !ancestor.exists())
            .any(|ancestor| self.is_registered_or_placed(ancestor, &registered))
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
            Err(error) if Self::is_outside(&error) => return Ok(Folder::Other),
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

    fn key(&self) -> Option<PathBuf> {
        Some(self.common.resolved())
    }

    fn checkout(&self) -> Option<PathBuf> {
        // The repository's main checkout, whichever worktree it was found from. Git lists a
        // bare repository, and the Git folder of a submodule or a separate Git folder, in its
        // place, and those are no checkout.
        let common = self.common.resolved();
        let main = self
            .registered()
            .ok()
            .and_then(|registered| registered.into_iter().next())
            .filter(|entry| !entry.bare)
            .map(|entry| entry.folder.resolved().plain())
            .filter(|folder| folder.resolved() != common);
        Some(main.unwrap_or_else(|| self.checkout.root().to_path_buf()))
    }

    fn has_checkout_under(&self, directory: &Path) -> bool {
        let directory = directory.resolved();
        let registered = self.registered().unwrap_or_default();
        self.checkouts(&registered)
            .iter()
            .any(|checkout| checkout.starts_with(&directory))
    }
}

/// What holds a folder a session ran in: a repository, or no repository.
#[derive(Debug)]
pub struct Place(Option<Repository>);

impl Worktrees for Place {
    fn contains(&self, folder: &Path) -> bool {
        self.0.as_ref().is_some_and(|held| held.contains(folder))
    }

    fn inspect(&self, folder: &Path) -> Result<Folder, InspectError> {
        match &self.0 {
            Some(held) => held.inspect(folder),
            None if folder.exists() => Ok(Folder::Other),
            None => Ok(Folder::Missing),
        }
    }

    fn is_dir(&self, folder: &Path) -> bool {
        folder.is_dir()
    }

    fn restore(&self, folder: &Path) -> Result<Restoration, RestoreError> {
        match &self.0 {
            Some(held) => held.restore(folder),
            None => Ok(Restoration::Forgotten),
        }
    }

    fn key(&self) -> Option<PathBuf> {
        self.0.as_ref().and_then(Worktrees::key)
    }

    fn checkout(&self) -> Option<PathBuf> {
        self.0.as_ref().and_then(Worktrees::checkout)
    }

    fn has_checkout_under(&self, directory: &Path) -> bool {
        self.0
            .as_ref()
            .is_some_and(|held| held.has_checkout_under(directory))
    }
}

/// The repositories on this machine, found from the folders sessions ran in.
#[derive(Debug, Clone)]
pub struct Places {
    /// Where the lock for the folders no repository holds lives.
    other: PathBuf,
}

impl Places {
    /// The places sessions ran in, with the lock for the folders in no repository in `state`.
    pub fn new(state: &Path) -> Self {
        Self {
            other: state.join("tj-recover-other.lock"),
        }
    }
}

impl Repositories for Places {
    type Place = Place;
    type Lock = OpenLock;

    fn holding(&self, folder: &Path) -> Place {
        // The repository the session's own folder is in, by its checkout. A folder that is gone
        // is in the layout of the repository it was a worktree of, if it is in one.
        let place = if folder.exists() {
            Some(folder.to_path_buf())
        } else {
            folder
                .layout_checkout()
                .filter(|checkout| checkout.exists())
        };
        Place(place.and_then(|place| Repository::discover(&place).ok()))
    }

    fn lock(&self, place: &Place) -> Result<OpenLock, LockError> {
        match &place.0 {
            Some(held) => held.lock_open(),
            None => OpenLock::take(&self.other),
        }
    }

    fn is_under(&self, folder: &Path, directory: &Path) -> bool {
        folder.resolved().starts_with(directory.resolved())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
