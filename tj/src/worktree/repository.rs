use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use super::{Answer, GitError, Worktree, checked_out_branch};
use crate::{
    domain::session::ports::{
        Checkout, Folder, Identity, InspectError, RecreateError, Recreation, Worktrees,
    },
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

    /// The registered worktrees, each with its folder and branch.
    fn registered(&self) -> Result<Vec<(PathBuf, Option<String>)>, GitError> {
        let listing = self
            .checkout
            .git(&["worktree", "list", "--porcelain"])?
            .printed()?;
        let listing = String::from_utf8_lossy(&listing);
        let mut found = Vec::new();
        for entry in listing.split("\n\n") {
            let mut folder = None;
            let mut branch = None;
            for line in entry.lines() {
                if let Some(path) = line.strip_prefix("worktree ") {
                    folder = Some(PathBuf::from(path));
                } else if let Some(name) = line.strip_prefix("branch refs/heads/") {
                    branch = Some(name.to_owned());
                }
            }
            if let Some(folder) = folder {
                found.push((folder, branch));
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
            registered
                .iter()
                .any(|(path, _)| path.canonicalize().as_ref().unwrap_or(path) == &checkout)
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

    fn failed(folder: &Path, source: GitError) -> RecreateError {
        RecreateError::Git {
            folder: folder.to_path_buf(),
            source: Box::new(source),
        }
    }

    /// Whether `folder` is directly under the `.worktrees` folder of the repository's primary
    /// checkout or of the checkout this was discovered from, where TJ places worktrees.
    fn is_placed(&self, registered: &[(PathBuf, Option<String>)], folder: &Path) -> bool {
        let Some(parent) = folder.parent() else {
            return false;
        };
        registered
            .first()
            .map(|(primary, _)| primary.as_path())
            .into_iter()
            .chain([self.checkout.root()])
            .any(|checkout| resolved(&checkout.join(".worktrees")) == parent)
    }
}

/// `path` with the symlinks in its existing part resolved, so that a folder that is gone can be
/// compared with the registration Git kept for it.
fn resolved(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut here = path;
    loop {
        if let Ok(real) = here.canonicalize() {
            return missing
                .iter()
                .rev()
                .fold(real, |found, part| found.join(part));
        }
        match (here.parent(), here.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                here = parent;
            }
            _ => return path.to_path_buf(),
        }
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
        let branch = checked_out_branch(tree.root()).map_err(|source| InspectError {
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
        let here = resolved(folder);
        let registered_here = registered.iter().any(|(at, _)| resolved(at) == here);
        if !registered_here && !self.is_placed(&registered, &here) {
            return Err(RecreateError::NotItsOwn(folder.to_path_buf()));
        }
        // Whatever Git registers as holding the branch holds it, though its folder is missing or
        // locked: it may return, and a second checkout of the branch would leave the two stale.
        let held = registered
            .iter()
            .find(|(at, held)| held.as_deref() == Some(branch) && resolved(at) != here);
        if let Some((at, _)) = held {
            return Err(RecreateError::CheckedOut {
                branch: branch.to_owned(),
                at: at.clone(),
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
        let folder_argument = folder.to_string_lossy();
        // `-f` lets Git reuse this folder's own registration, which it keeps after the folder is
        // deleted by hand. It is not given otherwise, and no other worktree holds the branch.
        let force: &[&str] = if registered_here { &["-f"] } else { &[] };
        if self.has_local(branch).map_err(git)? {
            let arguments: [&[&str]; 3] = [
                &["worktree", "add"],
                force,
                &["--", &folder_argument, branch],
            ];
            self.checkout
                .git_changing(&arguments.concat())
                .and_then(Answer::printed)
                .map_err(git)?;
            return Ok(Recreation::Local(branch.to_owned()));
        }
        let Some(remote) = self.remote_with(branch)? else {
            return Err(RecreateError::NoBranch(branch.to_owned()));
        };
        let start = format!("refs/remotes/{remote}/{branch}");
        let arguments: [&[&str]; 3] = [
            &["worktree", "add"],
            force,
            &["--track", "-b", branch, "--", &folder_argument, &start],
        ];
        self.checkout
            .git_changing(&arguments.concat())
            .and_then(Answer::printed)
            .map_err(git)?;
        Ok(Recreation::Remote(format!("{remote}/{branch}")))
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

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn git(directory: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(directory)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    /// `path`, resolved, without the `\\?\` prefix Windows adds, which Git can't use.
    fn plain(path: &Path) -> PathBuf {
        let resolved = path.canonicalize().unwrap();
        match resolved
            .to_str()
            .and_then(|text| text.strip_prefix(r"\\?\"))
        {
            Some(text) => PathBuf::from(text),
            None => resolved,
        }
    }

    /// The branch the worktree at `folder` holds.
    fn branch_of(repository: &Repository, folder: &Path) -> Option<String> {
        match repository.inspect(folder).unwrap() {
            Folder::Worktree(checkout) => checkout.branch,
            other => panic!("{other:?}"),
        }
    }

    /// A worktree on a new branch `name`, at `folder`.
    fn add(primary: &Path, folder: &Path, name: &str) {
        git(
            primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                name,
                folder.to_str().unwrap(),
            ],
        );
    }

    /// A repository with one commit, and the folder it sits in.
    fn repository(root: &Path) -> PathBuf {
        let primary = root.join("primary");
        std::fs::create_dir(&primary).unwrap();
        git(&primary, &["init", "-q"]);
        git(
            &primary,
            &["commit", "-q", "--allow-empty", "-m", "Initial"],
        );
        plain(&primary)
    }

    #[test]
    fn a_missing_worktree_is_recreated_from_its_local_branch_and_the_branch_stays_put() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        let folder = primary.join(".worktrees/topic");
        git(
            &primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "topic",
                folder.to_str().unwrap(),
            ],
        );
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "Work"]);
        let tip = Command::new("git")
            .arg("-C")
            .arg(&primary)
            .args(["rev-parse", "topic"])
            .output()
            .unwrap()
            .stdout;
        std::fs::remove_dir_all(&folder).unwrap();
        let repository = Repository::discover(&primary).unwrap();
        assert_eq!(repository.inspect(&folder).unwrap(), Folder::Missing);
        assert_eq!(
            repository.recreate(&folder, "topic").unwrap(),
            Recreation::Local("topic".to_owned())
        );
        assert_eq!(branch_of(&repository, &folder), Some("topic".to_owned()));
        let after = Command::new("git")
            .arg("-C")
            .arg(&primary)
            .args(["rev-parse", "topic"])
            .output()
            .unwrap()
            .stdout;
        assert_eq!(tip, after);
    }

    #[test]
    fn a_branch_held_by_a_worktree_that_exists_is_not_checked_out_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        let held = primary.join(".worktrees/held");
        git(
            &primary,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "topic",
                held.to_str().unwrap(),
            ],
        );
        let repository = Repository::discover(&primary).unwrap();
        let error = repository
            .recreate(&primary.join(".worktrees/other"), "topic")
            .unwrap_err();
        assert!(matches!(error, RecreateError::CheckedOut { .. }), "{error}");
    }

    #[test]
    fn a_branch_held_by_a_registered_worktree_is_never_checked_out_again_whatever_its_state() {
        for lock in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let primary = repository(tmp.path());
            let held = primary.join(".worktrees/held");
            add(&primary, &held, "topic");
            if lock {
                git(&primary, &["worktree", "lock", held.to_str().unwrap()]);
            }
            // Its folder is gone, as when its drive is unmounted, and Git still registers it.
            std::fs::remove_dir_all(&held).unwrap();
            let repository = Repository::discover(&primary).unwrap();
            let other = primary.join(".worktrees/other");
            let error = repository.recreate(&other, "topic").unwrap_err();
            assert!(
                matches!(&error, RecreateError::CheckedOut { at, .. } if resolved(at) == resolved(&held)),
                "locked: {lock}: {error}"
            );
            assert!(!other.exists(), "locked: {lock}");
            // Its own registration may be reused, the one case that needs `-f`.
            assert_eq!(repository.recreate(&held, "topic").is_err(), lock);
        }
    }

    #[test]
    fn only_a_registered_worktree_or_a_folder_under_worktrees_is_recreated() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        git(&primary, &["branch", "feature"]);
        let repository = Repository::discover(&primary).unwrap();
        // A deleted nested repository or submodule is not a worktree of this one.
        for elsewhere in [
            primary.join("vendor/lib"),
            primary.join(".worktrees/nested/deeper"),
            primary.parent().unwrap().join("primary.worktrees/old"),
            primary.parent().unwrap().join("unrelated"),
        ] {
            let error = repository.recreate(&elsewhere, "feature").unwrap_err();
            assert!(matches!(error, RecreateError::NotItsOwn(_)), "{error}");
            assert!(!elsewhere.exists(), "{}", elsewhere.display());
        }
        // A folder Git registers a worktree at is its own, wherever it is, though it is gone.
        let registered = tmp.path().join("registered-elsewhere");
        add(&primary, &registered, "topic");
        std::fs::remove_dir_all(&registered).unwrap();
        assert_eq!(
            repository.recreate(&registered, "topic").unwrap(),
            Recreation::Local("topic".to_owned())
        );
        let placed = primary.join(".worktrees/new");
        assert_eq!(
            repository.recreate(&placed, "feature").unwrap(),
            Recreation::Local("feature".to_owned())
        );
    }

    #[test]
    fn a_worktree_made_again_at_the_same_path_is_another_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        let folder = primary.join(".worktrees/topic");
        add(&primary, &folder, "topic");
        let repository = Repository::discover(&primary).unwrap();
        let identity = |repository: &Repository| match repository.inspect(&folder).unwrap() {
            Folder::Worktree(checkout) => checkout.identity,
            other => panic!("{other:?}"),
        };
        let first = identity(&repository);
        assert_eq!(first, identity(&repository));
        std::fs::remove_dir_all(&folder).unwrap();
        git(&primary, &["worktree", "prune"]);
        std::thread::sleep(std::time::Duration::from_millis(50));
        add(&primary, &folder, "other");
        let second = identity(&repository);
        assert!(!first.is_same_as(&second), "{first:?} {second:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_worktree_is_made_in_a_partial_clone_by_fetching_the_files_it_lacks() {
        let tmp = tempfile::tempdir().unwrap();
        let upstream = repository(tmp.path());
        git(&upstream, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &upstream,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        git(&upstream, &["switch", "-q", "-c", "fix/7"]);
        std::fs::write(upstream.join("only-here"), "contents the clone lacks").unwrap();
        git(&upstream, &["add", "only-here"]);
        git(&upstream, &["commit", "-q", "-m", "Add a file"]);
        git(&upstream, &["switch", "-q", "main"]);
        let clone = tmp.path().join("clone");
        git(
            tmp.path(),
            &[
                "clone",
                "-q",
                "--filter=blob:none",
                &format!("file://{}", upstream.display()),
                clone.to_str().unwrap(),
            ],
        );
        let clone = plain(&clone);
        let repository = Repository::discover(&clone).unwrap();
        let folder = clone.join(".worktrees/fix-7");
        assert_eq!(
            repository.recreate(&folder, "fix/7").unwrap(),
            Recreation::Remote("origin/fix/7".to_owned())
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("only-here")).unwrap(),
            "contents the clone lacks"
        );
    }

    #[test]
    fn a_branch_that_exists_nowhere_is_not_invented() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = repository(tmp.path());
        let repository = Repository::discover(&primary).unwrap();
        let folder = primary.join(".worktrees/gone");
        let error = repository.recreate(&folder, "nowhere").unwrap_err();
        assert!(matches!(error, RecreateError::NoBranch(_)), "{error}");
        assert!(!folder.exists());
        assert!(matches!(
            repository.recreate(&folder, "--detach").unwrap_err(),
            RecreateError::NoBranch(_)
        ));
    }

    #[test]
    fn a_remote_branch_becomes_a_tracking_local_one_and_other_folders_are_told_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let upstream = repository(tmp.path());
        git(&upstream, &["branch", "fix/42"]);
        let clone = tmp.path().join("clone");
        git(
            tmp.path(),
            &[
                "clone",
                "-q",
                upstream.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        let clone = plain(&clone);
        let repository = Repository::discover(&clone).unwrap();
        let folder = clone.join(".worktrees/fix-42");
        assert_eq!(
            repository.recreate(&folder, "fix/42").unwrap(),
            Recreation::Remote("origin/fix/42".to_owned())
        );
        assert_eq!(branch_of(&repository, &folder), Some("fix/42".to_owned()));
        // A plain folder, and another repository's worktree, are not this repository's.
        let plain = clone.join(".worktrees/plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(repository.inspect(&plain).unwrap(), Folder::Other);
        assert_eq!(repository.inspect(&upstream).unwrap(), Folder::Other);
        assert_eq!(
            repository.repository_of(&upstream.join(".worktrees/gone")),
            Some(upstream)
        );
        assert_eq!(repository.repository_of(&clone.join("anything")), None);
    }
}
