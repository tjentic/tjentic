//! Codex, as TJ starts it: the program on `PATH`, the settings that make it load TJ's plugins
//! and tools, its app-server's calls, and the thread a launch started.

/// Which thread a new launch started.
pub mod binding;
/// Codex, driven by TJ through the session port.
pub mod driver;
/// The developer instructions TJ gives a thread.
pub mod instructions;
/// Codex's part.
pub mod part;
/// Which conversations the running Codex processes have open.
pub mod screens;
/// A `codex app-server` TJ talks to.
pub mod server;
/// The `-c` settings TJ passes.
pub mod settings;
/// A session's notices and messages through `codex queue`.
pub mod watch;
/// The app-server calls TJ makes, written by hand.
pub mod wire;

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    process::Command,
};

use thiserror::Error;

use crate::{
    domain::agent::{Agent, Ids, Known, Marker, Profile},
    worktree::CommandExt as _,
};

/// Codex's name.
pub const AGENT: Agent = Agent::named("codex");

/// Codex's own folder.
pub const PROFILE: Profile = Profile {
    product: "Codex",
    variable: "CODEX_HOME",
    folder: ".codex",
};

/// What TJ knows of Codex before it starts it.
pub static KNOWN: Known = Known {
    agent: AGENT,
    product: Cow::Borrowed(PROFILE.product),
    profile: Some(PROFILE),
    has_settings: false,
    ids: Ids::Uuid,
    files: &[".codex", ".agents", "AGENTS.md", "AGENTS.override.md"],
    markers: &[Marker::Conversation("CODEX_THREAD_ID")],
    variables: &["CODEX_"],
    models: &["astra", "sol", "terra", "luna"],
    lanes: Some([
        ("astra", "xhigh"),
        ("sol", "xhigh"),
        ("sol", "high"),
        ("terra", "high"),
        ("luna", "high"),
        ("luna", "medium"),
    ]),
};

/// Codex couldn't be found.
#[derive(Debug, Error)]
pub enum FindError {
    /// Nothing named `codex` is on `PATH`.
    #[error("Install the native Codex CLI and put it on PATH")]
    Missing,
    /// `PATH` couldn't be searched.
    #[error("cannot search PATH for Codex")]
    Search(#[source] which::Error),
    /// npm's `codex.cmd` is on `PATH`, but not the program its package installs.
    #[error(
        "{} is npm's Codex, but its package has no {}: reinstall it with npm install -g @openai/codex",
        shim.display(),
        NpmTarget::WINDOWS.map_or("program", |target| target.package)
    )]
    NoProgram {
        /// The `codex.cmd` found.
        shim: PathBuf,
    },
}

/// The npm package that holds Codex's program for one system, and the folder in it, named by
/// Rust's target triple, as the package's own `bin/codex.js` finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NpmTarget {
    package: &'static str,
    triple: &'static str,
}

impl NpmTarget {
    /// This machine's, when it runs Windows on a processor Codex's npm package supports.
    const WINDOWS: Option<Self> = if cfg!(target_arch = "x86_64") {
        Some(Self {
            package: "codex-win32-x64",
            triple: "x86_64-pc-windows-msvc",
        })
    } else if cfg!(target_arch = "aarch64") {
        Some(Self {
            package: "codex-win32-arm64",
            triple: "aarch64-pc-windows-msvc",
        })
    } else {
        None
    };

    /// The program that the `@openai/codex` package beside npm's shim at `shim` installs: in the
    /// system's package nested in it, or beside it where npm hoisted that, or in its own
    /// `vendor` folder, as `bin/codex.js` looks. npm puts a global install's shim beside its
    /// `node_modules`, and a project's in `node_modules/.bin`.
    fn program(self, shim: &Path) -> Option<PathBuf> {
        let folder = shim.parent()?;
        let packages = [folder.join("node_modules"), folder.join("..")];
        packages
            .iter()
            .map(|modules| modules.join("@openai").join("codex"))
            .filter_map(|package| std::fs::canonicalize(package).ok())
            .flat_map(|package| {
                [
                    package
                        .join("node_modules")
                        .join("@openai")
                        .join(self.package),
                    package.join("..").join(self.package),
                    package.clone(),
                ]
            })
            .map(|root| {
                root.join("vendor")
                    .join(self.triple)
                    .join("bin")
                    .join("codex.exe")
            })
            .find(|program| program.is_file())
    }
}

/// The Codex program on `PATH`, run by its resolved path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program(PathBuf);

impl Program {
    /// The program `codex` first on `PATH`, run without a shell. On Windows that is `codex.exe`,
    /// or else, behind npm's `codex.cmd`, the program its package installs, so TJ starts and
    /// ends Codex itself rather than `cmd.exe` and Node.
    pub fn find() -> Result<Self, FindError> {
        let found = if cfg!(windows) {
            if let Some(program) = Self::search("codex.exe")? {
                program
            } else {
                let shim = Self::search("codex.cmd")?.ok_or(FindError::Missing)?;
                NpmTarget::WINDOWS
                    .and_then(|target| target.program(&shim))
                    .ok_or(FindError::NoProgram { shim })?
            }
        } else {
            Self::search("codex")?.ok_or(FindError::Missing)?
        };
        Ok(Self(std::fs::canonicalize(&found).unwrap_or(found)))
    }

    /// The first program named `name` on `PATH`, if any.
    fn search(name: &str) -> Result<Option<PathBuf>, FindError> {
        match which::which(name) {
            Ok(path) => Ok(Some(path)),
            Err(which::Error::CannotFindBinaryPath) => Ok(None),
            Err(error) => Err(FindError::Search(error)),
        }
    }

    /// The program at `path`.
    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A command running it with this process's environment, but without a parent session's
    /// markers, so it carries only its own, nor a hook's variables that would point Git at
    /// another repository than its folder's. The user's own `CODEX_*` settings, such as
    /// `CODEX_SQLITE_HOME` and `CODEX_CA_CERTIFICATE`, stay, since the screen keeps them and
    /// the app-server must read the same history and trust the same certificates.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.0);
        for marker in super::markers() {
            command.env_remove(marker);
        }
        command.without_repository();
        command
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    const TARGET: NpmTarget = NpmTarget {
        package: "codex-win32-x64",
        triple: "x86_64-pc-windows-msvc",
    };

    /// An npm prefix at `root` with `@openai/codex` and its program at `program`, under the
    /// package's folder; returns the program's path.
    fn install(root: &Path, program: &str) -> PathBuf {
        let package = root.join("node_modules/@openai/codex");
        fs::create_dir_all(package.join("bin")).unwrap();
        let path = package.join(program);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        fs::canonicalize(path).unwrap()
    }

    #[test]
    fn a_global_install_s_program_is_found_beside_the_shim() {
        let root = TempDir::new().unwrap();
        let program = install(
            root.path(),
            "node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe",
        );

        let found = TARGET.program(&root.path().join("codex.cmd"));

        assert_eq!(
            found.map(|path| fs::canonicalize(path).unwrap()),
            Some(program)
        );
    }

    #[test]
    fn a_hoisted_package_is_found_from_a_project_s_bin_folder() {
        let root = TempDir::new().unwrap();
        install(root.path(), "bin/codex.js");
        let hoisted = root
            .path()
            .join("node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin");
        fs::create_dir_all(&hoisted).unwrap();
        fs::write(hoisted.join("codex.exe"), "").unwrap();
        fs::create_dir_all(root.path().join("node_modules/.bin")).unwrap();

        let found = TARGET.program(&root.path().join("node_modules/.bin/codex.cmd"));

        assert_eq!(
            found.map(|path| fs::canonicalize(path).unwrap()),
            Some(fs::canonicalize(hoisted.join("codex.exe")).unwrap())
        );
    }

    #[test]
    fn a_package_without_the_system_s_program_has_none() {
        let root = TempDir::new().unwrap();
        install(root.path(), "bin/codex.js");

        assert_eq!(TARGET.program(&root.path().join("codex.cmd")), None);
    }
}
