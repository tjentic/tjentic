//! The update check that gates the commands that start or resume a session: an installed `tj`
//! whose branch has moved rebuilds itself first, and starts nothing, saying why, when it can't.

pub mod cargo;
pub mod gate;
pub mod git;
pub mod outdated;
pub mod program;
pub mod record;
pub mod remote;

use std::{
    borrow::Cow,
    ffi::OsStr,
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use chrono::{DateTime, Utc};
use thiserror::Error;

use crate::{
    awake::{self, Awake},
    command::Group,
    domain::forge::Oid,
    folders::PathExt,
    sqlite::{CopyError, Store},
};

use cargo::BuildError;
use git::{CommandError, HeadError, ToolchainError};
use record::ReadError;

/// The repository a person installs `tj` from to keep it current.
const REPOSITORY: &str = "https://github.com/tjentic/tjentic.git";

/// The lock, beside Cargo's record, that every `tj` updating one install takes.
const LOCK: &str = ".tj-update.lock";

/// The package `tj` is built from and installed as.
const PACKAGE: &str = "tj";

/// How long the new build gets to name its commit.
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// The commit this build was built from, which `build.rs` reads from Git.
const COMMIT: &str = env!("TJ_COMMIT");

/// The toolchain this build's source pins, which `build.rs` reads from `rust-toolchain.toml`.
const TOOLCHAIN: Option<&str> = option_env!("TJ_TOOLCHAIN");

/// How `tj` was installed, from Cargo's record in the folder above its `bin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// No record lists this program, or it isn't in a `bin`: it runs where it was built, as
    /// `cargo run` and the tests run it, and is never checked.
    InPlace,
    /// Installed from a Git branch or tag, which it follows.
    Tracking {
        /// What it follows.
        source: Source,
        /// The commit it was built from.
        commit: Oid,
    },
    /// Installed from one commit, as a rollback is.
    Pinned {
        /// That commit.
        commit: Oid,
    },
    /// Installed from a folder or anything else that has no branch to follow.
    Untracked {
        /// Where it came from, as Cargo records it, without any credential.
        source: String,
    },
}

/// The Git repository and branch or tag an install follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    url: remote::Url,
    reference: Reference,
}

/// What an install follows in its repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reference {
    /// A branch, by name.
    Branch(String),
    /// A tag, by name.
    Tag(String),
    /// The repository's default branch.
    Head,
}

impl Reference {
    /// The branch's or tag's name, or `HEAD` for the default branch.
    pub fn name(&self) -> &str {
        match self {
            Self::Branch(name) | Self::Tag(name) => name,
            Self::Head => "HEAD",
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Branch(name) => write!(f, "branch named {name}"),
            Self::Tag(name) => write!(f, "tag named {name}"),
            Self::Head => f.write_str("default branch"),
        }
    }
}

/// Who reads a refusal, which decides what it advises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// A person at a plain shell.
    Person,
    /// An agent in a Claude or Codex session.
    Agent,
}

impl Audience {
    /// What a refusal tells this reader: that nothing started, and at a plain shell that the
    /// clients still run on their own. An agent is told to report it instead, since starting
    /// a client directly or pinning `tj` would work round the check.
    pub fn advice(self) -> &'static str {
        match self {
            Self::Person => "Nothing started.\nclaude and codex still run on their own.",
            Self::Agent => {
                "Nothing started. Report this to the user. Don't start claude or codex directly \
                 or reinstall tj to get round it."
            }
        }
    }
}

/// What the command does once the check passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// It goes on, in this process.
    Start,
    /// It runs again from this program, the new build, with the same arguments.
    Restart(PathBuf),
}

/// The check could not tell the build is current, or the update failed. Nothing started.
#[derive(Debug, Error)]
pub enum CheckError {
    /// Cargo's record of the install can't be read.
    #[error("can't read how tj was installed")]
    Record(#[source] ReadError),
    /// TJ's cache folder isn't known.
    #[error("TJ's cache folder isn't known: set XDG_CACHE_HOME or HOME")]
    CacheUnknown,
    /// TJ's cache folder can't be made.
    #[error("can't use TJ's cache folder {}", .0.display())]
    Cache(PathBuf, #[source] io::Error),
    /// The source can't be reached.
    #[error("can't tell whether this build ({}) is current", build.short())]
    Unreachable {
        /// The running build's commit.
        build: Oid,
        /// Why.
        #[source]
        source: CommandError,
    },
    /// The followed branch or tag is gone.
    #[error("this build ({}) follows a branch or tag its source no longer has", build.short())]
    Gone {
        /// The running build's commit.
        build: Oid,
        /// What's missing.
        #[source]
        source: HeadError,
    },
    /// Windows can't replace a running program.
    #[error(
        "this build ({}) is behind {}, and Windows can't replace tj while it runs. Close every \
         tj, then run: {command}",
        build.short(), head.short()
    )]
    Windows {
        /// The running build's commit.
        build: Oid,
        /// The source's commit.
        head: Oid,
        /// The command that installs the source's build.
        command: String,
    },
    /// The update lock can't be taken.
    #[error(transparent)]
    Lock(LockError),
    /// The store can't be copied, so the update has no restore point.
    #[error("can't copy TJ's store before updating, so it is as this build left it")]
    Copy(#[source] CopyError),
    /// The toolchain the source pins can't be read.
    #[error("can't read the toolchain {} pins", head.short())]
    Toolchain {
        /// The source's commit.
        head: Oid,
        /// Why.
        #[source]
        source: ToolchainError,
    },
    /// The rebuild failed, and the running build is still installed.
    #[error("the update from {} to {} failed, and {} is still installed", build.short(), head.short(), build.short())]
    Build {
        /// The running build's commit.
        build: Oid,
        /// The source's commit.
        head: Oid,
        /// The command that pins the running build, so it is no longer checked.
        pin: String,
        /// Why.
        #[source]
        source: BuildError,
    },
    /// Cargo finished, but the record names the same commit.
    #[error("cargo finished, but tj is still at {} instead of {}", build.short(), head.short())]
    Unchanged {
        /// The running build's commit.
        build: Oid,
        /// The source's commit.
        head: Oid,
    },
    /// The installed program can't be asked which commit it was built from.
    #[error("can't ask {} for its --version", program.display())]
    Unanswered {
        /// The new program.
        program: PathBuf,
        /// As in [`Self::Version`].
        reinstall: String,
        /// Why.
        #[source]
        source: VersionError,
    },
    /// The installed program doesn't name the commit Cargo recorded.
    #[error("{} doesn't name {} in its --version", program.display(), commit.as_str())]
    Version {
        /// The new program.
        program: PathBuf,
        /// The commit Cargo recorded.
        commit: Oid,
        /// The command that builds the followed source again over it, since Cargo sees nothing
        /// new to install without `--force`.
        reinstall: String,
    },
}

impl CheckError {
    /// What the reader is told after this refusal: [`Audience::advice`], and at a plain shell
    /// what to do about this cause.
    pub fn advice(&self, audience: Audience) -> String {
        match (audience, self) {
            (Audience::Person, Self::Build { pin, .. }) => format!(
                "Nothing started. Run the command again once the cause is fixed, or keep this \
                 build with: {pin}\nclaude and codex still run on their own."
            ),
            (Audience::Person, Self::Unreachable { .. }) => "Nothing started, because an old \
                build must not run. Check the network, then run the command again.\nclaude and \
                codex still run on their own."
                .to_owned(),
            (
                Audience::Person,
                Self::Version { reinstall, .. } | Self::Unanswered { reinstall, .. },
            ) => format!(
                "Nothing started. Install it again over this one with: {reinstall}\nclaude and \
                 codex still run on their own."
            ),
            (Audience::Person, Self::Record(ReadError::Credential)) => "Nothing started. Install \
                tj again from the URL without the credential, and keep the login in a Git \
                credential helper.\nclaude and codex still run on their own."
                .to_owned(),
            _ => audience.advice().to_owned(),
        }
    }
}

/// The update check for one command.
pub struct Check<'a> {
    /// The running program, where it is installed.
    pub program: &'a Path,
    /// TJ's cache folder, which holds the build, when known.
    pub cache: Option<&'a Path>,
    /// TJ's state folder, whose store is copied before an update, when known.
    pub state: Option<&'a Path>,
    /// The command, as `tj <command>`, for the messages.
    pub command: &'a str,
    /// Now, which names the store's copy.
    pub at: DateTime<Utc>,
}

impl Check<'_> {
    /// Check that this build is current before the command starts, and update it first when
    /// its branch has moved. Progress and notices go to `messages`.
    ///
    /// A build that runs in place starts as it is, and one installed from a folder or a commit
    /// starts with a notice, since none follows a branch. One that follows a branch or tag is
    /// compared with the commit it names now, with `git ls-remote`. When it is behind, every
    /// `tj` updating this install takes turns; the store is copied; the source is rebuilt into
    /// this install with the toolchain it pins; and the new build must name the new commit.
    pub fn require_current(&self, messages: &mut impl Write) -> Result<Next, CheckError> {
        let install = Install::find(self.program);
        let origin = match &install {
            None => Origin::InPlace,
            Some(install) => match install.origin() {
                Ok(origin) => origin,
                // Cargo rewrites its record as another `tj`'s update ends: read it again once
                // that update is done. What the record says can't change that way.
                Err(ReadError::Read(_) | ReadError::Json(_)) => {
                    drop(install.lock(messages).map_err(CheckError::Lock)?);
                    install.origin().map_err(CheckError::Record)?
                }
                Err(error) => return Err(CheckError::Record(error)),
            },
        };
        let (install, source, build) = match (install, origin) {
            (None, _) | (_, Origin::InPlace) => return Ok(Next::Start),
            (_, Origin::Pinned { commit }) => {
                messages.say(&format!(
                    "tj: this build is pinned to {}, so it isn't updated. Install it from a \
                         branch to follow it again.",
                    commit.short()
                ));
                return Ok(Next::Start);
            }
            (_, Origin::Untracked { source }) => {
                messages.say(&format!(
                    "tj: this build was installed from {source}, so it isn't kept up to date. \
                         Install it from {REPOSITORY} to keep it current."
                ));
                return Ok(Next::Start);
            }
            (Some(install), Origin::Tracking { source, commit }) => (install, source, commit),
        };
        let cache = self.cache.ok_or(CheckError::CacheUnknown)?;
        cache
            .create_private()
            .map_err(|error| CheckError::Cache(cache.to_owned(), error))?;
        let environment = git::Environment::new(cache);
        let head = source
            .head(cache, &environment)
            .map_err(|error| match error {
                HeadError::Git(source) => CheckError::Unreachable {
                    build: build.clone(),
                    source,
                },
                missing @ HeadError::Missing { .. } => CheckError::Gone {
                    build: build.clone(),
                    source: missing,
                },
            })?;
        if head == build {
            // A build the update rejected sits behind the same record, so only a program that
            // names the commit itself starts.
            if COMMIT != head.as_str() {
                // Another `tj` may just have updated this install: once it is done, start the
                // program it installed if that names the commit.
                let lock = install.lock(messages).map_err(CheckError::Lock)?;
                let named = install.names(&head);
                if matches!(named, Ok(true)) {
                    drop(lock);
                    messages.say(&format!(
                        "tj: another tj updated this install to {}. Starting {}.",
                        head.short(),
                        self.command
                    ));
                    return Ok(Next::Restart(self.program.to_owned()));
                }
                let channel = cargo::Build::has_rustup(cache)
                    .then_some(TOOLCHAIN)
                    .flatten();
                let program = self.program.to_owned();
                let reinstall = install.reinstall(&source, channel);
                return Err(match named {
                    Ok(_) => CheckError::Version {
                        program,
                        commit: head,
                        reinstall,
                    },
                    Err(source) => CheckError::Unanswered {
                        program,
                        reinstall,
                        source,
                    },
                });
            }
            return Ok(Next::Start);
        }
        if cfg!(windows) {
            // The toolchain the source pins, for the command; without it, Cargo's default builds.
            let channel = if cargo::Build::has_rustup(cache) {
                source
                    .toolchain(&cache.join("build"), &environment)
                    .ok()
                    .flatten()
            } else {
                None
            };
            return Err(CheckError::Windows {
                command: install.command(&source, None, channel.as_deref()),
                build,
                head,
            });
        }
        messages.say(&format!(
            "tj: this build ({}) is behind {} at {} ({}). Updating before {} starts; this \
                 usually takes about a minute, and up to ten for a first build.",
            build.short(),
            source.reference.name(),
            source.url,
            head.short(),
            self.command
        ));
        // Only while it builds: the new build that then starts holds for its own work.
        let _awake = Awake::quietly(
            awake::System {
                reason: "tj is updating",
            },
            &AtomicBool::new(false),
        );
        let lock = install.lock(messages).map_err(CheckError::Lock)?;
        // Another `tj` may have updated this install while this one waited.
        if let Origin::Tracking { commit, .. } = install.origin().map_err(CheckError::Record)?
            && commit != build
        {
            messages.say(&format!(
                "tj: another tj updated this install to {}. Starting {}.",
                commit.short(),
                self.command
            ));
            return Ok(Next::Restart(self.program.to_owned()));
        }
        if let Some(state) = self.state {
            Store::keep_before_update(state, &build, self.at).map_err(CheckError::Copy)?;
        }
        let folder = cache.join("build");
        let channel = if cargo::Build::has_rustup(cache) {
            source
                .toolchain(&folder, &environment)
                .map_err(|error| CheckError::Toolchain {
                    head: head.clone(),
                    source: error,
                })?
        } else {
            None
        };
        cargo::Build {
            root: &install.root,
            source: &source,
            commit: &head,
            channel: channel.as_deref(),
            folder: &folder,
            state: self.state,
        }
        .run(&environment)
        .map_err(|error| CheckError::Build {
            // The running build's own toolchain, through rustup as the update used it.
            pin: install.command(&source, Some(&build), channel.as_ref().and(TOOLCHAIN)),
            build: build.clone(),
            head: head.clone(),
            source: error,
        })?;
        let installed = match install.origin().map_err(CheckError::Record)? {
            Origin::Tracking { commit, .. } if commit != build => commit,
            _ => return Err(CheckError::Unchanged { build, head }),
        };
        let named = install
            .names(&installed)
            .map_err(|error| CheckError::Unanswered {
                program: self.program.to_owned(),
                reinstall: install.reinstall(&source, channel.as_deref()),
                source: error,
            })?;
        if !named {
            return Err(CheckError::Version {
                program: self.program.to_owned(),
                commit: installed,
                reinstall: install.reinstall(&source, channel.as_deref()),
            });
        }
        drop(lock);
        messages.say(&format!(
            "tj: updated to {}. Starting {}.",
            installed.short(),
            self.command
        ));
        Ok(Next::Restart(self.program.to_owned()))
    }
}

/// The lock every `tj` updating one install takes couldn't be taken.
#[derive(Debug, Error)]
#[error("can't lock {}", file.display())]
pub struct LockError {
    /// The lock's file.
    file: PathBuf,
    /// Why.
    #[source]
    source: io::Error,
}

/// A program couldn't be asked which commit it was built from.
#[derive(Debug, Error)]
pub enum VersionError {
    /// It couldn't be run.
    #[error("it couldn't be run")]
    Execute(#[source] io::Error),
    /// It didn't answer in time and was stopped.
    #[error("it didn't answer within {} seconds", VERSION_TIMEOUT.as_secs())]
    Timeout,
}

/// A program in an install root's `bin`.
struct Install {
    /// The program, where any link to it leads.
    program: PathBuf,
    /// The install root, the folder above the program's `bin`.
    root: PathBuf,
    /// The program's name in the `bin`.
    name: String,
}

impl Install {
    /// The install `program` is in, or `None` when it isn't in a `bin`.
    fn find(program: &Path) -> Option<Self> {
        // A link, such as one in `/usr/local/bin`, names no install; the program it leads to does.
        let linked = fs::symlink_metadata(program)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
            .then(|| fs::canonicalize(program).ok())
            .flatten();
        let program = linked.unwrap_or_else(|| program.to_owned());
        let folder = program.parent()?;
        let name = program.file_name()?.to_str()?.to_owned();
        let root = folder
            .file_name()
            .filter(|bin| *bin == "bin")
            .and(folder.parent())?
            .to_owned();
        Some(Self {
            program,
            root,
            name,
        })
    }

    /// Where Cargo's record says the program came from now.
    fn origin(&self) -> Result<Origin, ReadError> {
        Origin::read(&self.root, &self.name)
    }

    /// Take the lock every `tj` updating this install takes, saying so when another holds it,
    /// and wait for it. The operating system releases it when its holder ends, even on a
    /// crash.
    fn lock(&self, messages: &mut impl Write) -> Result<File, LockError> {
        let path = self.root.join(LOCK);
        let failed = |source| LockError {
            file: path.clone(),
            source,
        };
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(failed)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                messages.say("tj: another tj is updating this install. Waiting for it to finish.");
                file.lock().map_err(failed)?;
            }
            Err(TryLockError::Error(error)) => return Err(failed(error)),
        }
        Ok(file)
    }

    /// The `cargo install` that installs `source` into this root, following it, or pinned to
    /// `commit`, with rustup's toolchain `channel` when there is one, quoted for the shell the
    /// person runs it in.
    fn command(&self, source: &Source, commit: Option<&Oid>, channel: Option<&str>) -> String {
        // `rustup run`, since only rustup's own `cargo` reads `+<channel>`, and another may come
        // first on `PATH`.
        let mut words: Vec<Cow<str>> = Vec::new();
        if let Some(channel) = channel {
            words.extend(["rustup".into(), "run".into(), channel.into()]);
        }
        words.push("cargo".into());
        let arguments = source.install_arguments(&self.root, commit);
        words.extend(arguments.into_iter().map(OsStr::to_string_lossy));
        if cfg!(windows) {
            // PowerShell and cmd.exe both read double quotes, and neither reads POSIX quoting.
            let plain = |word: &str| {
                !word.is_empty()
                    && word
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_+.:/\\=".contains(c))
            };
            words
                .iter()
                .map(|word| {
                    if plain(word) {
                        word.to_string()
                    } else {
                        format!("\"{word}\"")
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            shlex::try_join(words.iter().map(AsRef::as_ref))
                .expect("a path, a Git name or a program's argument has no NUL byte")
        }
    }

    /// The `cargo install --force` that builds `source` again over this root's program.
    fn reinstall(&self, source: &Source, channel: Option<&str>) -> String {
        format!("{} --force", self.command(source, None, channel))
    }

    /// Whether the program, run with `--version`, names `commit`.
    fn names(&self, commit: &Oid) -> Result<bool, VersionError> {
        let mut command = Command::new(&self.program);
        command
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let never = AtomicBool::new(false);
        let output = Group::new(command)
            .spawn()
            .and_then(|mut child| child.output_until(VERSION_TIMEOUT, &never))
            .map_err(VersionError::Execute)?
            .ok_or(VersionError::Timeout)?;
        Ok(String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .any(|word| word == commit.as_str()))
    }
}

/// Lines for the person or agent running the command, on any writer: a blanket impl, which
/// `#[ext]` can't express.
trait WriteExt: Write {
    /// Write `line`. A failed write is ignored, because nothing is left to report it to.
    fn say(&mut self, line: &str) {
        let _ = writeln!(self, "{line}");
    }
}

impl<W: Write + ?Sized> WriteExt for W {}
