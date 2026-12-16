//! The source an install follows, read with `git`: the commit its branch or tag names now, and
//! the toolchain that commit pins.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use serde::Deserialize;
use thiserror::Error;

use crate::{command::Group, domain::forge::Oid, worktree::REPOSITORY_VARIABLES};

use super::{
    Reference, Source,
    remote::{self, Argument, Url},
};

/// How long `git ls-remote` may take: it took 0.5 to 0.7 seconds here.
const LIST: Duration = Duration::from_secs(30);

/// How long fetching one commit, without its history, may take.
const FETCH: Duration = Duration::from_mins(2);

/// A `git` command failed.
#[derive(Debug, Error)]
pub enum CommandError {
    /// `git` could not be run.
    #[error("cannot run git")]
    Execute(#[source] io::Error),
    /// `git` exited with an error.
    #[error("git {command} failed: {message}")]
    Failed {
        /// The command's arguments.
        command: String,
        /// Git's diagnostic.
        message: String,
    },
    /// `git` didn't finish in time and was stopped.
    #[error("git {command} didn't finish within {seconds} seconds")]
    Timeout {
        /// The command's arguments.
        command: String,
        /// The limit.
        seconds: u64,
    },
}

/// The commit the source's branch or tag names could not be read.
#[derive(Debug, Error)]
pub enum HeadError {
    /// `git ls-remote` failed.
    #[error(transparent)]
    Git(CommandError),
    /// The source has no such branch or tag.
    #[error("{url} has no {reference}")]
    Missing {
        /// The source's URL.
        url: Box<Url>,
        /// What the install follows.
        reference: Reference,
    },
}

/// The toolchain a commit pins could not be read.
#[derive(Debug, Error)]
pub enum ToolchainError {
    /// The folder the commit is fetched into could not be made.
    #[error("cannot create {}", .0.display())]
    Folder(PathBuf, #[source] io::Error),
    /// Fetching the commit or reading its file failed.
    #[error(transparent)]
    Git(CommandError),
    /// The commit's `rust-toolchain.toml` isn't one rustup reads.
    #[error("rust-toolchain.toml at {commit} names no toolchain rustup reads")]
    Parse {
        /// The commit.
        commit: String,
        /// Why it couldn't be read.
        #[source]
        source: Box<toml::de::Error>,
    },
}

/// The variables that keep `git`, and Cargo's own fetch, from waiting for a person: no password
/// prompt, and SSH in batch mode unless you chose an SSH command yourself.
pub(super) struct Environment(Vec<(&'static str, OsString)>);

impl Environment {
    /// Read your SSH command from the environment and from Git's configuration, as seen from
    /// `folder`, which isn't a repository.
    pub(super) fn new(folder: &Path) -> Self {
        let mut variables = vec![("GIT_TERMINAL_PROMPT", OsString::from("0"))];
        let chosen = ["GIT_SSH_COMMAND", "GIT_SSH"]
            .into_iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
            || Self::git(folder)
                .args(["config", "--get", "core.sshCommand"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .is_ok_and(|output| output.status.success() && !output.stdout.is_empty());
        if !chosen {
            variables.push(("GIT_SSH_COMMAND", OsString::from("ssh -o BatchMode=yes")));
        }
        Self(variables)
    }

    /// Add the variables to `command`.
    pub(super) fn apply(&self, command: &mut Command) {
        for (name, value) in &self.0 {
            command.env(name, value);
        }
    }

    /// `git` run from `folder`, without the variables that would point it at a repository.
    fn git(folder: &Path) -> Command {
        let mut git = Command::new("git");
        git.current_dir(folder);
        for variable in REPOSITORY_VARIABLES {
            git.env_remove(variable);
        }
        git
    }

    /// Run `git` in `folder` with `arguments` and these variables, in a process group of its own,
    /// so it has no terminal to prompt on, stopped after `limit`. Returns what it printed.
    fn run(
        &self,
        folder: &Path,
        arguments: &[Argument<'_>],
        limit: Duration,
    ) -> Result<Vec<u8>, CommandError> {
        let command = arguments
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let mut git = Self::git(folder);
        self.apply(&mut git);
        git.args(arguments.iter().map(|argument| argument.expose()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let never = AtomicBool::new(false);
        let Output {
            status,
            stdout,
            stderr,
        } = Group::new(git)
            .spawn()
            .and_then(|mut child| child.output_until(limit, &never))
            .map_err(CommandError::Execute)?
            .ok_or_else(|| CommandError::Timeout {
                command: command.clone(),
                seconds: limit.as_secs(),
            })?;
        if status.success() {
            Ok(stdout)
        } else {
            Err(CommandError::Failed {
                command,
                message: remote::redact(String::from_utf8_lossy(&stderr).trim()),
            })
        }
    }
}

/// `rust-toolchain.toml`, as far as the build reads it.
#[derive(Deserialize)]
struct ToolchainFile {
    toolchain: Toolchain,
}

#[derive(Deserialize)]
struct Toolchain {
    channel: String,
}

impl Source {
    /// The commit the source's branch or tag names now, read with `git ls-remote` from
    /// `folder`. Only the full name matches, since `ls-remote` would also match a branch
    /// `x/main` for `main`, and a tag gives the commit it points to, which `ls-remote` lists
    /// only when asked for its `^{}` name.
    pub(super) fn head(&self, folder: &Path, environment: &Environment) -> Result<Oid, HeadError> {
        let wanted = self.reference.full_name();
        let peeled = format!("{wanted}^{{}}");
        let listed = environment
            .run(
                folder,
                &[
                    Argument::plain("ls-remote"),
                    Argument::plain("--"),
                    Argument::Url(&self.url),
                    Argument::plain(&wanted),
                    Argument::plain(&peeled),
                ],
                LIST,
            )
            .map_err(HeadError::Git)?;
        let listed = String::from_utf8_lossy(&listed);
        let commit = |name: &str| {
            listed.lines().find_map(|line| {
                let (commit, listed) = line.split_once('\t')?;
                (listed == name).then(|| Oid::parse(commit.trim()).ok())?
            })
        };
        commit(&peeled)
            .or_else(|| commit(&wanted))
            .ok_or_else(|| HeadError::Missing {
                url: Box::new(self.url.clone()),
                reference: self.reference.clone(),
            })
    }

    /// The toolchain channel the source's branch or tag pins now, from its
    /// `rust-toolchain.toml`, or `None` when it pins none. Only that commit is fetched, into a
    /// bare repository of this call's own in `folder`, removed afterwards, so a fetch that was
    /// stopped can't leave a lock in the way of the next.
    pub(super) fn toolchain(
        &self,
        folder: &Path,
        environment: &Environment,
    ) -> Result<Option<String>, ToolchainError> {
        std::fs::create_dir_all(folder)
            .map_err(|error| ToolchainError::Folder(folder.to_owned(), error))?;
        let repository = tempfile::Builder::new()
            .prefix("source.")
            .suffix(".git")
            .tempdir_in(folder)
            .map_err(|error| ToolchainError::Folder(folder.to_owned(), error))?;
        // Named with `--git-dir`, since `safe.bareRepository=explicit` refuses to find a bare
        // repository from the folder it runs in.
        let git_dir = format!("--git-dir={}", repository.path().display());
        let git = |arguments: &[Argument<'_>], limit| {
            let mut named = vec![Argument::plain(&git_dir)];
            named.extend(arguments);
            environment
                .run(repository.path(), &named, limit)
                .map_err(ToolchainError::Git)
        };
        git(
            &["init", "--quiet", "--bare", "--template="].map(Argument::plain),
            LIST,
        )?;
        let wanted = self.reference.full_name();
        git(
            &[
                Argument::plain("fetch"),
                Argument::plain("--quiet"),
                Argument::plain("--depth=1"),
                Argument::plain("--no-tags"),
                Argument::plain("--"),
                Argument::Url(&self.url),
                Argument::plain(&wanted),
            ],
            FETCH,
        )?;
        let commit = String::from_utf8_lossy(&git(
            &["rev-parse", "FETCH_HEAD"].map(Argument::plain),
            LIST,
        )?)
        .trim()
        .to_owned();
        let names = git(
            &[
                "ls-tree",
                "--name-only",
                "FETCH_HEAD",
                "rust-toolchain.toml",
            ]
            .map(Argument::plain),
            LIST,
        )?;
        if names.is_empty() {
            return Ok(None);
        }
        let text = git(
            &["show", "FETCH_HEAD:rust-toolchain.toml"].map(Argument::plain),
            LIST,
        )?;
        let file: ToolchainFile =
            toml::from_str(&String::from_utf8_lossy(&text)).map_err(|source| {
                ToolchainError::Parse {
                    commit,
                    source: Box::new(source),
                }
            })?;
        Ok(Some(file.toolchain.channel))
    }
}

impl Reference {
    /// The name `git` lists it by.
    fn full_name(&self) -> String {
        match self {
            Self::Branch(name) => format!("refs/heads/{name}"),
            Self::Tag(name) => format!("refs/tags/{name}"),
            Self::Head => "HEAD".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run `git` in `folder` with a fixed identity, panicking on failure.
    fn git(folder: &Path, arguments: &[&str]) -> String {
        let output = Environment::git(folder)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// A repository with a commit on `main`, a branch `x/main` past it, an annotated tag `v1`
    /// and a lightweight tag `light`. Returns `main`'s commit and `x/main`'s.
    fn repository(folder: &Path) -> (String, String) {
        git(folder, &["init", "--quiet", "--initial-branch=main"]);
        std::fs::write(
            folder.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.95.0\"\n",
        )
        .unwrap();
        git(folder, &["add", "."]);
        git(folder, &["commit", "--quiet", "-m", "A"]);
        let main = git(folder, &["rev-parse", "HEAD"]);
        git(folder, &["tag", "-a", "v1", "-m", "v1"]);
        git(folder, &["tag", "light"]);
        git(folder, &["checkout", "--quiet", "-b", "x/main"]);
        git(folder, &["commit", "--quiet", "--allow-empty", "-m", "B"]);
        let other = git(folder, &["rev-parse", "HEAD"]);
        (main, other)
    }

    fn source(folder: &Path, reference: Reference) -> Source {
        Source {
            url: Url::parse(url::Url::from_directory_path(folder).unwrap().as_str()).unwrap(),
            reference,
        }
    }

    #[test]
    fn only_the_exact_branch_or_tag_matches() {
        let folder = tempfile::tempdir().unwrap();
        let (main, _) = repository(folder.path());
        let environment = Environment::new(folder.path());
        let head = |reference| {
            source(folder.path(), reference)
                .head(folder.path(), &environment)
                .map(|commit| commit.as_str().to_owned())
        };
        assert_eq!(head(Reference::Branch("main".to_owned())).unwrap(), main);
        assert_eq!(head(Reference::Tag("v1".to_owned())).unwrap(), main);
        assert_eq!(head(Reference::Tag("light".to_owned())).unwrap(), main);
        assert!(matches!(
            head(Reference::Branch("gone".to_owned())),
            Err(HeadError::Missing { .. })
        ));
    }

    #[test]
    fn an_unreachable_source_fails() {
        let folder = tempfile::tempdir().unwrap();
        let environment = Environment::new(folder.path());
        let missing = source(&folder.path().join("missing"), Reference::Head);
        assert!(matches!(
            missing.head(folder.path(), &environment),
            Err(HeadError::Git(CommandError::Failed { .. }))
        ));
    }

    #[test]
    fn the_toolchain_is_read_from_the_followed_commit() {
        let origin = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        repository(origin.path());
        let environment = Environment::new(cache.path());
        let main = source(origin.path(), Reference::Branch("main".to_owned()));
        assert_eq!(
            main.toolchain(cache.path(), &environment).unwrap(),
            Some("1.95.0".to_owned())
        );
        git(origin.path(), &["rm", "--quiet", "rust-toolchain.toml"]);
        git(origin.path(), &["commit", "--quiet", "-m", "C"]);
        let branch = source(origin.path(), Reference::Branch("x/main".to_owned()));
        assert_eq!(branch.toolchain(cache.path(), &environment).unwrap(), None);
        // Each read fetches into a repository of its own and removes it.
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
    }
}
