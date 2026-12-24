use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
};

use super::{Answer, GitError, LOCAL_TIMEOUT};
use crate::domain::{
    drift::{Repository, ports::Repositories},
    forge,
};

/// The clones on this machine, each read from Git once for each of its worktrees.
#[derive(Debug, Default)]
pub struct Clones {
    /// The clone of each worktree read so far, by the folder that holds its `.git`.
    read: HashMap<PathBuf, Repository>,
}

impl Clones {
    /// None read yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The clone of the worktree at `root`.
    fn read(root: &Path) -> Result<Repository, GitError> {
        let ask = |arguments: &[&str]| {
            let mut git = Command::new("git");
            git.arg("-C").arg(root);
            Answer::ask(git, arguments, LOCAL_TIMEOUT, None)
        };
        let git_dir = ask(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?.line()?;
        let remotes = ask(&["config", "--get-regexp", r"^remote\..*\.url$"])?
            .found()?
            .unwrap_or_default();
        let names = String::from_utf8_lossy(&remotes)
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter_map(|(_, url)| forge::Repository::parse_remote(url).ok())
            .collect();
        Ok(Repository::new(
            PathBuf::from(git_dir).components().collect(),
            names,
        ))
    }
}

impl Repositories for Clones {
    /// A folder Git can't read is asked about again the next time.
    fn holding(&mut self, path: &Path) -> Option<Repository> {
        let root = path
            .ancestors()
            .find(|folder| folder.join(".git").exists())?;
        if let Some(repository) = self.read.get(root) {
            return Some(repository.clone());
        }
        let repository = Self::read(root).ok()?;
        self.read.insert(root.to_path_buf(), repository.clone());
        Some(repository)
    }
}
