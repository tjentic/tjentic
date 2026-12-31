use std::{
    env,
    ffi::OsString,
    fs::DirBuilder,
    io,
    path::{Path, PathBuf},
};

use strum::Display;
use thiserror::Error;

use crate::{development, escape::StrExt as _, update::program};

/// TJ's own folders and the clients' profiles, as this process's environment names them. `main`
/// resolves them once, from the variables a scratch profile sets, so no command takes a folder
/// as a flag. A [development build](development) names its own folders `tjentic-development` where
/// an installed `tj` names them `tjentic`, and its clients' profiles are in its state folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Folders {
    state: Option<PathBuf>,
    config: Option<PathBuf>,
    cache: Option<PathBuf>,
    claude: Option<PathBuf>,
    claude_answers: Option<PathBuf>,
    codex: Option<PathBuf>,
    home: Option<PathBuf>,
    development_profiles: Vec<(&'static str, PathBuf)>,
    usual_claude: Option<PathBuf>,
}

/// One of the folders [`Folders`] resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
pub enum Folder {
    /// TJ's state folder, holding its store.
    #[strum(to_string = "TJ's state folder")]
    State,
    /// TJ's settings folder.
    #[strum(to_string = "TJ's settings folder")]
    Config,
    /// TJ's cache folder.
    #[strum(to_string = "TJ's cache folder")]
    Cache,
    /// Claude Code's profile.
    #[strum(to_string = "Claude Code's profile folder")]
    Claude,
    /// Codex's profile.
    #[strum(to_string = "Codex's profile folder")]
    Codex,
}

/// No variable names the folder as an absolute one, and no absolute home folder is known.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{folder} isn't known: set {variable} to an absolute folder, or leave it unset with an \
     absolute HOME"
)]
pub struct UnknownError {
    folder: Folder,
    variable: &'static str,
}

impl Folders {
    /// Every variable that decides the folders, on any platform, apart from the home folder's
    /// own: a client that passes a process only the variables it is told to, as Codex does with
    /// its MCP servers, passes these so that process finds the same folders.
    pub const VARIABLES: [&str; 7] = [
        "XDG_STATE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "LOCALAPPDATA",
        "APPDATA",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
    ];

    /// The folders this process's environment names.
    ///
    /// # Errors
    ///
    /// [`program::UnknownError`] when this can't be told to be a development build or not, since
    /// one must never use the installed `tj`'s folders.
    pub fn from_environment() -> Result<Self, program::UnknownError> {
        Ok(Environment::current()?.folders())
    }

    /// TJ's state folder: `$XDG_STATE_HOME/tjentic`, or `~/.local/state/tjentic` when that is
    /// unset, and `%LOCALAPPDATA%\tjentic` on Windows.
    pub fn state(&self) -> Result<&Path, UnknownError> {
        Self::known(self.state.as_deref(), Folder::State)
    }

    /// TJ's settings folder: `$XDG_CONFIG_HOME/tjentic`, or `~/.config/tjentic` when that is
    /// unset, and `%APPDATA%\tjentic` on Windows.
    pub fn config(&self) -> Result<&Path, UnknownError> {
        Self::known(self.config.as_deref(), Folder::Config)
    }

    /// TJ's cache folder: `$XDG_CACHE_HOME/tjentic`, or `~/.cache/tjentic` when that is unset,
    /// and `%LOCALAPPDATA%\tjentic\cache` on Windows.
    pub fn cache(&self) -> Result<&Path, UnknownError> {
        Self::known(self.cache.as_deref(), Folder::Cache)
    }

    /// Claude Code's profile: `$CLAUDE_CONFIG_DIR`, or `~/.claude`.
    pub fn claude(&self) -> Result<&Path, UnknownError> {
        Self::known(self.claude.as_deref(), Folder::Claude)
    }

    /// The file where Claude Code records the user's answers, such as the folders they trust:
    /// `.claude.json` in `$CLAUDE_CONFIG_DIR`, or in the home folder, beside `~/.claude`, when
    /// that is unset.
    pub fn claude_answers(&self) -> Result<&Path, UnknownError> {
        Self::known(self.claude_answers.as_deref(), Folder::Claude)
    }

    /// Codex's profile: `$CODEX_HOME`, or `~/.codex`.
    pub fn codex(&self) -> Result<&Path, UnknownError> {
        Self::known(self.codex.as_deref(), Folder::Codex)
    }

    /// The Claude profile the installed `tj` uses, which holds the notes Claude itself kept: in a
    /// development build that runs on its own profile, the user's.
    pub fn usual_claude(&self) -> Result<&Path, UnknownError> {
        Self::known(self.usual_claude.as_deref(), Folder::Claude)
    }

    /// The profiles that stand in for the user's own in a development build, each by the variable
    /// that names it, or its database: those the environment names no other
    /// profile for. Always empty in an installed `tj`.
    pub fn development_profiles(&self) -> &[(&'static str, PathBuf)] {
        &self.development_profiles
    }

    /// The user's home folder, when it is known and absolute.
    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    fn known(folder: Option<&Path>, which: Folder) -> Result<&Path, UnknownError> {
        folder.ok_or(UnknownError {
            folder: which,
            variable: which.variable(),
        })
    }
}

impl Folder {
    /// The variable that names this folder, or its parent, on this platform.
    fn variable(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Self::State | Self::Cache, true) => "LOCALAPPDATA",
            (Self::Config, true) => "APPDATA",
            (Self::State, false) => "XDG_STATE_HOME",
            (Self::Config, false) => "XDG_CONFIG_HOME",
            (Self::Cache, false) => "XDG_CACHE_HOME",
            (Self::Claude, _) => "CLAUDE_CONFIG_DIR",
            (Self::Codex, _) => "CODEX_HOME",
        }
    }
}

/// What decides the folders: the platform, whether this is a development build, the environment's
/// variables and the home folder.
struct Environment<F> {
    windows: bool,
    development: bool,
    variable: F,
    home: Option<PathBuf>,
}

impl Environment<fn(&str) -> Option<OsString>> {
    /// This process's.
    fn current() -> Result<Self, program::UnknownError> {
        Ok(Self {
            windows: cfg!(windows),
            development: development::is_running()?,
            variable: |name| env::var_os(name),
            home: env::home_dir(),
        })
    }
}

impl<F: Fn(&str) -> Option<OsString>> Environment<F> {
    fn folders(&self) -> Folders {
        Folders {
            state: self.state(),
            config: self.config(),
            cache: self.cache(),
            claude: self.profile("CLAUDE_CONFIG_DIR", ".claude"),
            claude_answers: self
                .profile(
                    "CLAUDE_CONFIG_DIR",
                    if self.development { ".claude" } else { "" },
                )
                .map(|folder| folder.join(".claude.json")),
            codex: self.profile("CODEX_HOME", ".codex"),
            home: self.home().map(Path::to_path_buf),
            usual_claude: self.usual_claude(),
            development_profiles: [
                ("CLAUDE_CONFIG_DIR", ".claude", "CLAUDE_CONFIG_DIR"),
                ("CODEX_HOME", ".codex", "CODEX_HOME"),
                // Codex keeps its database in this folder rather than its profile when it is set.
                ("CODEX_HOME", ".codex", "CODEX_SQLITE_HOME"),
            ]
            .into_iter()
            .filter(|(profile, default, _)| {
                // A session this build started names the stand-in, and its shell may name the
                // user's own database.
                self.development && self.profile(profile, default) == self.stand_in(default)
            })
            .filter_map(|(_, default, variable)| Some((variable, self.stand_in(default)?)))
            .collect(),
        }
    }

    /// The user's own Claude profile where a development build uses the one that stands in for it,
    /// which its variable names in a session that build started.
    fn usual_claude(&self) -> Option<PathBuf> {
        let used = self.profile("CLAUDE_CONFIG_DIR", ".claude");
        if self.development && used == self.stand_in(".claude") {
            return Some(self.home()?.join(".claude"));
        }
        used
    }

    /// The profile a development build uses in place of the user's `default` one.
    fn stand_in(&self, default: &str) -> Option<PathBuf> {
        Some(self.state()?.join("profiles").join(default))
    }

    /// What TJ names each of its own folders. A session of the installed `tj` hands its variables
    /// to every program run in it, so a development build can't rely on them to keep it apart.
    fn name(&self) -> &'static str {
        if self.development {
            "tjentic-development"
        } else {
            "tjentic"
        }
    }

    fn state(&self) -> Option<PathBuf> {
        let base = if self.windows {
            self.local()
        } else {
            self.folder("XDG_STATE_HOME")
                .or_else(|| Some(self.home()?.join(".local").join("state")))
        };
        Some(base?.join(self.name()))
    }

    fn config(&self) -> Option<PathBuf> {
        let base = if self.windows {
            self.folder("APPDATA")
                .or_else(|| Some(self.home()?.join("AppData").join("Roaming")))
        } else {
            self.folder("XDG_CONFIG_HOME")
                .or_else(|| Some(self.home()?.join(".config")))
        };
        Some(base?.join(self.name()))
    }

    fn cache(&self) -> Option<PathBuf> {
        if self.windows {
            Some(self.local()?.join(self.name()).join("cache"))
        } else {
            let base = self
                .folder("XDG_CACHE_HOME")
                .or_else(|| Some(self.home()?.join(".cache")))?;
            Some(base.join(self.name()))
        }
    }

    /// `%LOCALAPPDATA%`, or its usual place under the home folder.
    fn local(&self) -> Option<PathBuf> {
        self.folder("LOCALAPPDATA")
            .or_else(|| Some(self.home()?.join("AppData").join("Local")))
    }

    /// A client's profile: the folder `variable` names, or `default` under the home folder, and
    /// for a development build under its state folder. A
    /// leading `~/` is the home folder, as a shell would expand it. A relative one names none:
    /// the client resolved it against the folder it started in, which TJ can't know, and two
    /// commands run from different folders would each find another profile.
    fn profile(&self, variable: &str, default: &str) -> Option<PathBuf> {
        match self.named(variable) {
            Some(value) => {
                let value = PathBuf::from(value);
                match value.strip_prefix("~") {
                    Ok(rest) => Some(self.home()?.join(rest)),
                    Err(_) => Some(value).filter(|path| path.is_absolute()),
                }
            }
            None if self.development => self.stand_in(default),
            None => Some(self.home()?.join(default)),
        }
    }

    /// What the variable `name` holds, ignoring an empty one.
    fn named(&self, name: &str) -> Option<OsString> {
        (self.variable)(name).filter(|value| !value.is_empty())
    }

    /// The absolute folder the variable `name` names, ignoring an empty or relative one as the
    /// XDG specification asks.
    fn folder(&self, name: &str) -> Option<PathBuf> {
        (self.variable)(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    /// The home folder, when it is absolute: a relative one would name a folder of whatever
    /// project TJ runs in, whose files TJ would then trust as the user's.
    fn home(&self) -> Option<&Path> {
        self.home.as_deref().filter(|home| home.is_absolute())
    }
}

/// Paths as TJ creates and records them.
///
/// The binary calls it, so it is exported, and sealed so that only `Path` implements it.
pub trait PathExt: sealed::Sealed {
    /// This path as text, which TJ's store, frames and Codex's settings hold paths as.
    ///
    /// # Errors
    ///
    /// [`NotUnicodeError`] for a path that isn't Unicode.
    fn text(&self) -> Result<&str, NotUnicodeError>;

    /// This path as a message shows it, as [`StrExt::visible`] gives text, since its name may be
    /// anyone's and could otherwise add lines of its own.
    fn visible(&self) -> String;

    /// Create this folder and any missing parents, on Unix readable only by their owner, since
    /// TJ's state holds sessions, messages and reports. An existing folder keeps its mode.
    fn create_private(&self) -> io::Result<()>;
}

impl PathExt for Path {
    fn text(&self) -> Result<&str, NotUnicodeError> {
        self.to_str()
            .ok_or_else(|| NotUnicodeError(self.to_path_buf()))
    }

    fn visible(&self) -> String {
        self.to_string_lossy().visible()
    }

    fn create_private(&self) -> io::Result<()> {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(self)
    }
}

mod sealed {
    pub trait Sealed {}

    impl Sealed for std::path::Path {}
}

/// A path isn't Unicode, so it can't be held as text.
#[derive(Debug, Error)]
#[error("{} isn't Unicode text", .0.display())]
pub struct NotUnicodeError(PathBuf);

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(
        windows: bool,
        variables: &[(&str, &str)],
        home: &str,
    ) -> Environment<impl Fn(&str) -> Option<OsString>> {
        let variables: Vec<(String, OsString)> = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        Environment {
            windows,
            development: false,
            variable: move |name: &str| {
                variables
                    .iter()
                    .find(|(each, _)| each == name)
                    .map(|(_, value)| value.clone())
            },
            home: Some(PathBuf::from(home)),
        }
    }

    fn path(text: &str) -> &Path {
        Path::new(text)
    }

    #[cfg(unix)]
    #[test]
    fn unix_folders_follow_xdg_and_fall_back_to_the_home_folder() {
        let set = environment(
            false,
            &[
                ("XDG_STATE_HOME", "/state"),
                ("XDG_CONFIG_HOME", "/config"),
                ("XDG_CACHE_HOME", "/cache"),
                ("CLAUDE_CONFIG_DIR", "/claude"),
                ("CODEX_HOME", "/codex"),
            ],
            "/home/me",
        )
        .folders();
        assert_eq!(set.state(), Ok(path("/state/tjentic")));
        assert_eq!(set.config(), Ok(path("/config/tjentic")));
        assert_eq!(set.cache(), Ok(path("/cache/tjentic")));
        assert_eq!(set.claude(), Ok(path("/claude")));
        assert_eq!(set.claude_answers(), Ok(path("/claude/.claude.json")));
        assert_eq!(set.codex(), Ok(path("/codex")));
        // Relative or empty variables count as unset.
        let unset = environment(
            false,
            &[
                ("XDG_STATE_HOME", "state"),
                ("XDG_CONFIG_HOME", ""),
                ("XDG_CACHE_HOME", "cache"),
                ("CODEX_HOME", ""),
            ],
            "/home/me",
        )
        .folders();
        assert_eq!(unset.state(), Ok(path("/home/me/.local/state/tjentic")));
        assert_eq!(unset.config(), Ok(path("/home/me/.config/tjentic")));
        assert_eq!(unset.cache(), Ok(path("/home/me/.cache/tjentic")));
        assert_eq!(unset.claude(), Ok(path("/home/me/.claude")));
        assert_eq!(unset.claude_answers(), Ok(path("/home/me/.claude.json")));
        assert_eq!(unset.codex(), Ok(path("/home/me/.codex")));
        let tilde = environment(
            false,
            &[
                ("CLAUDE_CONFIG_DIR", "~/profiles/work"),
                ("CODEX_HOME", "~/profiles/codex"),
            ],
            "/home/me",
        )
        .folders();
        assert_eq!(tilde.claude(), Ok(path("/home/me/profiles/work")));
        assert_eq!(tilde.codex(), Ok(path("/home/me/profiles/codex")));
    }

    #[test]
    fn a_relative_profile_gives_no_profile_and_names_its_variable() {
        let relative = environment(
            cfg!(windows),
            &[("CLAUDE_CONFIG_DIR", "work"), ("CODEX_HOME", "./codex")],
            if cfg!(windows) {
                r"C:\Users\me"
            } else {
                "/home/me"
            },
        )
        .folders();
        for (found, variable) in [
            (relative.claude(), "CLAUDE_CONFIG_DIR"),
            (relative.codex(), "CODEX_HOME"),
        ] {
            assert_eq!(
                found.unwrap_err().to_string(),
                format!(
                    "{}'s profile folder isn't known: set {variable} to an absolute folder, or \
                     leave it unset with an absolute HOME",
                    if variable == "CODEX_HOME" {
                        "Codex"
                    } else {
                        "Claude Code"
                    }
                )
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_folders_follow_its_application_data_folders() {
        let set = environment(
            true,
            &[("LOCALAPPDATA", r"C:\Local"), ("APPDATA", r"C:\Roaming")],
            r"C:\Users\me",
        )
        .folders();
        assert_eq!(set.state(), Ok(path(r"C:\Local\tjentic")));
        assert_eq!(set.config(), Ok(path(r"C:\Roaming\tjentic")));
        assert_eq!(set.cache(), Ok(path(r"C:\Local\tjentic\cache")));
        assert_eq!(set.codex(), Ok(path(r"C:\Users\me\.codex")));
        let unset = environment(true, &[], r"C:\Users\me").folders();
        assert_eq!(
            unset.state(),
            Ok(path(r"C:\Users\me\AppData\Local\tjentic"))
        );
        assert_eq!(
            unset.config(),
            Ok(path(r"C:\Users\me\AppData\Roaming\tjentic"))
        );
        assert_eq!(
            unset.cache(),
            Ok(path(r"C:\Users\me\AppData\Local\tjentic\cache"))
        );
    }

    #[test]
    fn a_development_build_shares_no_folder_with_an_installed_tj() {
        let home = if cfg!(windows) {
            r"C:\Users\me"
        } else {
            "/home/me"
        };
        let folder = |name: &str| Path::new(home).join(name);
        let (base, claude) = (folder("base"), folder("work"));
        let (base, claude) = (base.to_str().unwrap(), claude.to_str().unwrap());
        // An installed `tj` and a build started in one of its sessions see the same variables.
        for variables in [
            &[][..],
            &[
                ("XDG_STATE_HOME", base),
                ("XDG_CONFIG_HOME", base),
                ("XDG_CACHE_HOME", base),
                ("LOCALAPPDATA", base),
                ("APPDATA", base),
            ],
        ] {
            let mut environment = environment(cfg!(windows), variables, home);
            let installed = environment.folders();
            environment.development = true;
            let development = environment.folders();

            for own in [Folders::state, Folders::config, Folders::cache] {
                let (theirs, own) = (own(&installed).unwrap(), own(&development).unwrap());
                assert!(
                    !own.starts_with(theirs),
                    "{} is in {}",
                    own.display(),
                    theirs.display()
                );
            }
            let profiles = development.state().unwrap().join("profiles");
            assert_eq!(development.claude(), Ok(&*profiles.join(".claude")));
            assert_eq!(
                development.claude_answers(),
                Ok(&*profiles.join(".claude").join(".claude.json"))
            );
            assert_eq!(development.codex(), Ok(&*profiles.join(".codex")));
            assert_eq!(installed.development_profiles(), []);
            assert_eq!(
                development.development_profiles(),
                [
                    ("CLAUDE_CONFIG_DIR", profiles.join(".claude")),
                    ("CODEX_HOME", profiles.join(".codex")),
                    ("CODEX_SQLITE_HOME", profiles.join(".codex")),
                ]
            );
            // The notes Claude kept for the user are still found, in the session it starts too.
            assert_eq!(development.usual_claude(), installed.claude());
            let (stand_in, codex) = (profiles.join(".claude"), profiles.join(".codex"));
            let started = [
                variables,
                &[
                    ("CLAUDE_CONFIG_DIR", stand_in.to_str().unwrap()),
                    ("CODEX_HOME", codex.to_str().unwrap()),
                ],
            ]
            .concat();
            let mut environment = self::environment(cfg!(windows), &started, home);
            environment.development = true;
            let session = environment.folders();
            assert_eq!(session.usual_claude(), installed.claude());
            assert_eq!(
                session.development_profiles(),
                development.development_profiles()
            );
        }

        let variables = [("CLAUDE_CONFIG_DIR", claude)];
        let mut named = environment(cfg!(windows), &variables, home);
        named.development = true;
        let named = named.folders();
        assert_eq!(named.claude(), Ok(Path::new(claude)));
        let made: Vec<_> = named
            .development_profiles()
            .iter()
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(made, ["CODEX_HOME", "CODEX_SQLITE_HOME"]);
        assert_eq!(named.usual_claude(), named.claude());
    }

    #[test]
    fn a_relative_home_folder_gives_no_folder_and_names_the_variable_that_would() {
        let relative = environment(cfg!(windows), &[], "project").folders();
        for (found, folder) in [
            (relative.state(), Folder::State),
            (relative.config(), Folder::Config),
            (relative.cache(), Folder::Cache),
            (relative.claude(), Folder::Claude),
            (relative.codex(), Folder::Codex),
        ] {
            let error = found.unwrap_err();

            assert_eq!(
                error.to_string(),
                format!(
                    "{folder} isn't known: set {} to an absolute folder, or leave it unset with \
                     an absolute HOME",
                    folder.variable()
                )
            );
        }
    }

    #[test]
    fn the_folders_are_decided_by_the_listed_variables_alone() {
        for (windows, development) in [(false, false), (false, true), (true, false), (true, true)] {
            let read = std::cell::RefCell::new(Vec::new());
            Environment {
                windows,
                development,
                variable: |name: &str| {
                    read.borrow_mut().push(name.to_owned());
                    None
                },
                home: Some(PathBuf::from("/home/me")),
            }
            .folders();

            for name in read.into_inner() {
                assert!(Folders::VARIABLES.contains(&name.as_str()), "{name}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_new_folder_and_its_new_parents_are_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("state").join("tjentic");
        folder.create_private().unwrap();
        for path in [folder.as_path(), folder.parent().unwrap()] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", path.display());
        }
        folder.create_private().unwrap();
    }
}
