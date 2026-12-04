use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    process::Command,
};

use easy_ext::ext;
use thiserror::Error;

/// A project and every Git worktree registered for its repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    directory: PathBuf,
    worktrees: HashSet<PathBuf>,
}

/// Git could not describe the project's worktrees.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// Git could not run.
    #[error("cannot run git to list worktrees")]
    Git(#[source] io::Error),
    /// The directory is inside a repository Git cannot list.
    #[error("git could not list this project's worktrees")]
    Listing,
    /// The directory cannot be resolved.
    #[error("cannot resolve {}", .0.display())]
    Directory(PathBuf),
}

/// A worktree as Git registers it, though its folder may be missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Registered {
    /// Where Git says the worktree is.
    pub(crate) folder: PathBuf,
    /// The branch it holds. A worktree in the middle of a rebase or bisect holds none here.
    pub(crate) branch: Option<String>,
    /// Whether its registration is locked.
    pub(crate) locked: bool,
    /// A repository's main folder with no checkout.
    pub(crate) bare: bool,
}

/// The worktrees of the repository `directory` is in, as Git lists them, the main one first, or
/// `None` when Git has no listing for it.
pub(crate) fn registered(directory: &Path) -> Result<Option<Vec<Registered>>, io::Error> {
    let Some(listing) = git(directory, &["worktree", "list", "--porcelain", "-z"])? else {
        return Ok(None);
    };
    Ok(Some(parse(&listing)))
}

/// The entries of `git worktree list --porcelain -z`: attributes end at a NUL, and an entry at
/// an empty one, so a path may hold a newline.
fn parse(listing: &[u8]) -> Vec<Registered> {
    let mut found = Vec::new();
    for entry in listing
        .split(|b| *b == 0)
        .collect::<Vec<_>>()
        .split(|f| f.is_empty())
    {
        let Some(location) = entry.first().and_then(|f| f.strip_prefix(b"worktree ")) else {
            continue;
        };
        let mut registered = Registered {
            folder: PathBuf::from(String::from_utf8_lossy(location).trim_end_matches(['\n', '\r'])),
            branch: None,
            locked: false,
            bare: false,
        };
        for attribute in &entry[1..] {
            let attribute = String::from_utf8_lossy(attribute);
            if let Some(name) = attribute.strip_prefix("branch refs/heads/") {
                registered.branch = Some(name.to_owned());
            } else if attribute == "locked" || attribute.starts_with("locked ") {
                registered.locked = true;
            } else if attribute == "bare" {
                registered.bare = true;
            }
        }
        found.push(registered);
    }
    found
}

fn git(directory: &Path, args: &[&str]) -> Result<Option<Vec<u8>>, io::Error> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()?;
    Ok(output.status.success().then_some(output.stdout))
}

/// Paths placed in a project.
#[ext(PathExt)]
pub(crate) impl Path {
    /// This path with symlinks resolved in its longest existing prefix, keeping a vanished
    /// remainder as written.
    fn resolve(&self) -> Option<PathBuf> {
        let mut missing = Vec::new();
        let mut current = self;
        loop {
            match current.canonicalize() {
                Ok(mut resolved) => {
                    for part in missing.iter().rev() {
                        resolved.push(part);
                    }
                    return Some(resolved);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    missing.push(current.file_name()?.to_owned());
                    current = current.parent()?;
                }
                // A symlink loop or an unreadable directory cannot be placed in a project.
                Err(_) => return None,
            }
        }
    }
}

impl Workspace {
    /// The project containing `directory`: its repository's registered worktrees, or just
    /// the directory itself outside Git.
    pub fn discover(directory: &Path) -> Result<Self, DiscoverError> {
        let directory = directory
            .resolve()
            .ok_or_else(|| DiscoverError::Directory(directory.to_path_buf()))?;
        let listing = registered(&directory).map_err(DiscoverError::Git)?;
        let Some(listing) = listing else {
            if directory.ancestors().any(|p| p.join(".git").exists()) {
                return Err(DiscoverError::Listing);
            }
            return Ok(Self {
                directory,
                worktrees: HashSet::new(),
            });
        };
        let identity = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let common = git(&directory, &identity)
            .map_err(DiscoverError::Git)?
            .ok_or(DiscoverError::Listing)?;
        let mut worktrees = HashSet::new();
        for entry in listing {
            if entry.bare {
                continue;
            }
            let Some(root) = entry.folder.resolve() else {
                continue;
            };
            // Git keeps a missing worktree's record even after another repository takes its path.
            if root != directory && root.exists() {
                let foreign = !root.join(".git").exists()
                    || git(&root, &identity).map_err(DiscoverError::Git)?.as_ref() != Some(&common);
                if foreign {
                    continue;
                }
            }
            worktrees.insert(root);
        }
        Ok(Self {
            directory,
            worktrees,
        })
    }

    /// Whether a session's recorded directory belongs to this project and not to a nested
    /// repository.
    pub fn contains(&self, directory: &Path) -> bool {
        let Some(resolved) = directory.resolve() else {
            return false;
        };
        if self.worktrees.is_empty() {
            return resolved == self.directory;
        }
        for path in resolved.ancestors() {
            if self.worktrees.contains(path) {
                return true;
            }
            if path.join(".git").exists() {
                return false;
            }
            if path.join("HEAD").is_file() {
                // Ask Git about this directory itself, so it cannot answer for a parent.
                let bare = git(path, &["--git-dir=.", "rev-parse", "--is-bare-repository"]);
                if bare.is_ok_and(|out| out.is_some_and(|out| out.trim_ascii() == b"true")) {
                    return false;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn run(args: &[&OsStr]) {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
    }

    fn os(text: &str) -> &OsStr {
        OsStr::new(text)
    }

    #[test]
    fn a_nested_repository_keeps_its_own_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("nested/.git")).unwrap();
        let workspace = Workspace {
            directory: root.clone(),
            worktrees: HashSet::from([root.clone()]),
        };
        assert!(workspace.contains(&root.join("component")));
        assert!(!workspace.contains(&root.join("nested/component")));
    }

    #[test]
    fn a_nested_bare_repository_keeps_its_own_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        run(&[os("init"), os("-q"), root.as_os_str()]);
        let mirror = root.join("mirror");
        run(&[os("init"), os("-q"), os("--bare"), mirror.as_os_str()]);
        let ordinary = root.join("notes.git");
        std::fs::create_dir(&ordinary).unwrap();
        std::fs::write(ordinary.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let workspace = Workspace::discover(root).unwrap();
        assert!(workspace.contains(&ordinary));
        assert!(!workspace.contains(&mirror));
        assert!(!workspace.contains(&mirror.join("objects")));
    }

    #[test]
    fn a_plain_directory_matches_only_its_own_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let workspace = Workspace::discover(tmp.path()).unwrap();
        assert!(workspace.contains(tmp.path()));
        assert!(!workspace.contains(tmp.path().parent().unwrap()));
    }

    #[test]
    fn registered_paths_belong_to_the_project_that_currently_uses_them() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let project = root.join("project");
        let bare = root.join("project.git");
        run(&[os("init"), os("-q"), project.as_os_str()]);
        run(&[
            os("-C"),
            project.as_os_str(),
            os("commit"),
            os("-q"),
            os("--allow-empty"),
            os("-m"),
            os("Initial"),
        ]);
        run(&[
            os("clone"),
            os("-q"),
            os("--bare"),
            project.as_os_str(),
            bare.as_os_str(),
        ]);
        let [current, retired, offline] = ["current", "retired", "offline"].map(|n| root.join(n));
        for checkout in [&current, &retired, &offline] {
            run(&[
                os("-C"),
                bare.as_os_str(),
                os("worktree"),
                os("add"),
                os("-q"),
                os("--detach"),
                checkout.as_os_str(),
            ]);
        }
        std::fs::rename(&retired, root.join("moved")).unwrap();
        run(&[os("init"), os("-q"), retired.as_os_str()]);
        std::fs::rename(&offline, root.join("unmounted")).unwrap();
        let workspace = Workspace::discover(&current).unwrap();
        assert!(workspace.contains(&current.join("src")));
        assert!(workspace.contains(&offline.join("src")));
        assert!(!workspace.contains(&retired.join("src")));
        assert!(!workspace.contains(&bare.join("objects")));
    }

    #[cfg(unix)]
    #[test]
    fn an_unresolvable_session_path_does_not_break_project_filtering() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let looped = root.join("loop");
        std::os::unix::fs::symlink(&looped, &looped).unwrap();
        let workspace = Workspace {
            directory: root.clone(),
            worktrees: HashSet::new(),
        };
        assert!(!workspace.contains(&looped.join("old-session")));
        assert!(workspace.contains(&root));
    }
}
