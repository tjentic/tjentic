//! The rebuild: `cargo install` of the followed source into the running install's root.

use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use thiserror::Error;

use super::{PACKAGE, Reference, Source, git::Environment, remote::Argument};
use crate::{domain::forge::Oid, worktree::REPOSITORY_VARIABLES};

/// The rebuild failed.
#[derive(Debug, Error)]
pub enum BuildError {
    /// The build folder could not be made.
    #[error("cannot create {}", .0.display())]
    Folder(PathBuf, #[source] io::Error),
    /// Ctrl-C couldn't be handled, so it would end `tj` halfway.
    #[error("cannot handle Ctrl-C")]
    Signals(#[source] ctrlc::Error),
    /// `cargo` isn't on `PATH`.
    #[error("cargo isn't on PATH")]
    Missing,
    /// `cargo` or `rustup` could not be run.
    #[error("cannot run {program}")]
    Execute {
        /// The program.
        program: &'static str,
        /// Why it couldn't be run.
        #[source]
        source: io::Error,
    },
    /// rustup couldn't install the toolchain the source pins.
    #[error("rustup couldn't install toolchain {channel}: it exited with {status}")]
    Toolchain {
        /// The pinned toolchain.
        channel: String,
        /// How rustup exited.
        status: ExitStatus,
    },
    /// The build or install failed; its output went to the terminal.
    #[error("cargo exited with {0}; its output is above")]
    Failed(ExitStatus),
    /// Ctrl-C, or a signal to end, stopped it.
    #[error("it was stopped")]
    Stopped,
}

/// One `cargo install` of the followed source.
pub(super) struct Build<'a> {
    /// The install root to replace `tj` in: the folder above its `bin`.
    pub(super) root: &'a Path,
    /// What to build.
    pub(super) source: &'a Source,
    /// The commit the source names now, so the build names its own commit even when its files
    /// match the last build's.
    pub(super) commit: &'a Oid,
    /// The toolchain the source pins, when rustup is there to provide it.
    pub(super) channel: Option<&'a str>,
    /// Where the build's files and temporary files go, as `target` and `tmp`.
    pub(super) folder: &'a Path,
}

impl Build<'_> {
    /// Whether rustup is on `PATH`, so a build can use the toolchain the source pins. It runs in
    /// `folder`, TJ's own, never the caller's: `rustup --version` also resolves the active
    /// toolchain, which a `rust-toolchain.toml` in an untrusted checkout would name and rustup
    /// would install. Nor may it install one here.
    pub(super) fn has_rustup(folder: &Path) -> bool {
        Command::new("rustup")
            .arg("--version")
            .current_dir(folder)
            .env("RUSTUP_AUTO_INSTALL", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Install the source with `--locked`, so it builds exactly the dependencies CI tested,
    /// showing Cargo's output. Cargo replaces the program only once the build succeeds, and
    /// reinstalls only when the followed branch's commit moved. The build reuses its folder,
    /// so later builds compile only what changed, and its temporary files stay out of a small
    /// `/tmp`. Ctrl-C reaches Cargo too, and stops it.
    pub(super) fn run(&self, environment: &Environment) -> Result<(), BuildError> {
        let target = self.folder.join("target");
        let temporary = self.folder.join("tmp");
        for folder in [&target, &temporary] {
            std::fs::create_dir_all(folder)
                .map_err(|error| BuildError::Folder(folder.clone(), error))?;
        }
        let stopped = Arc::new(AtomicBool::new(false));
        // The first handler in this process, since the check runs before its command's own;
        // without it Ctrl-C would end `tj` before it could say the update stopped.
        let flag = Arc::clone(&stopped);
        ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))
            .map_err(BuildError::Signals)?;
        let command = |program: &str| {
            let mut command = Command::new(program);
            command
                .current_dir(self.folder)
                .env("CARGO_TARGET_DIR", &target)
                .env("TMPDIR", &temporary)
                .env("TJ_EXPECTED_COMMIT", self.commit.as_str())
                .stdin(Stdio::null());
            // A `tj` started from a Git hook would otherwise have `build.rs` read the hooked
            // repository's commit.
            for variable in REPOSITORY_VARIABLES {
                command.env_remove(variable);
            }
            environment.apply(&mut command);
            command
        };
        if let Some(channel) = self.channel {
            let status = command("rustup")
                .args(["toolchain", "install", channel, "--profile", "minimal"])
                .status()
                .map_err(|source| BuildError::Execute {
                    program: "rustup",
                    source,
                })?;
            if !status.success() && stopped.load(Ordering::SeqCst) {
                return Err(BuildError::Stopped);
            }
            if !status.success() {
                return Err(BuildError::Toolchain {
                    channel: channel.to_owned(),
                    status,
                });
            }
        }
        // A stop that came while rustup worked, which rustup itself may not have seen.
        if stopped.load(Ordering::SeqCst) {
            return Err(BuildError::Stopped);
        }
        // Through `rustup run`, since only rustup's own `cargo` reads `+<channel>`, and another,
        // such as a distribution's, may come first on `PATH`.
        let (program, mut cargo) = match self.channel {
            Some(channel) => {
                let mut rustup = command("rustup");
                rustup.args(["run", channel, "cargo"]);
                ("rustup", rustup)
            }
            None => ("cargo", command("cargo")),
        };
        let arguments = self.source.install_arguments(self.root, None);
        cargo.args(arguments.into_iter().map(Argument::expose));
        let status = cargo.status().map_err(|source| {
            if source.kind() == io::ErrorKind::NotFound && program == "cargo" {
                BuildError::Missing
            } else {
                BuildError::Execute { program, source }
            }
        })?;
        // A signal to `tj` alone leaves Cargo building, and a build that finished counts.
        if status.success() {
            Ok(())
        } else if stopped.load(Ordering::SeqCst) {
            Err(BuildError::Stopped)
        } else {
            Err(BuildError::Failed(status))
        }
    }
}

impl Source {
    /// The arguments with which `cargo` installs this source into `root`, following it, or pinned
    /// to `commit`.
    pub(super) fn install_arguments<'a>(
        &'a self,
        root: &'a Path,
        commit: Option<&'a Oid>,
    ) -> Vec<Argument<'a>> {
        let mut arguments = vec![
            Argument::plain("install"),
            Argument::plain("--locked"),
            Argument::plain("--root"),
            Argument::plain(root),
            Argument::plain("--git"),
            Argument::Url(&self.url),
        ];
        let named = match (commit, &self.reference) {
            (Some(commit), _) => Some(("--rev", commit.as_str())),
            (None, Reference::Branch(name)) => Some(("--branch", name.as_str())),
            (None, Reference::Tag(name)) => Some(("--tag", name.as_str())),
            (None, Reference::Head) => None,
        };
        if let Some((flag, name)) = named {
            arguments.extend([Argument::plain(flag), Argument::plain(name)]);
        }
        arguments.push(Argument::plain(PACKAGE));
        arguments
    }
}
