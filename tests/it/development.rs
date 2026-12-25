//! A development build, the `tj` in Cargo's build folder, started with none of the variables that
//! name TJ's folders or the clients' profiles, in a home folder where an installed `tj` has data.

use std::{
    collections::BTreeMap,
    env::{self, consts::EXE_SUFFIX},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::TempDir;
use tj::folders::Folders;

use super::{Caller, OWN, Reaper, output_of_a_copy, store_file, stores};

/// A scratch home folder, with a stand-in `claude` first on `PATH`.
struct Home {
    root: TempDir,
}

impl Home {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let home = Self { root };
        for folder in ["bin", "home", "project", "installed/bin"] {
            fs::create_dir_all(home.path(folder)).unwrap();
        }
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/profiles.rs");
        let built = Command::new("rustc")
            .args(["--edition", "2024"])
            .arg(source)
            .arg("-o")
            .arg(home.path("bin").join(format!("claude{EXE_SUFFIX}")))
            .status()
            .unwrap();
        assert!(built.success());
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// The state folder called `name` that this home gives a `tj` with no variable set.
    fn state(&self, name: &str) -> PathBuf {
        let states = if cfg!(windows) {
            "home/AppData/Local"
        } else {
            "home/.local/state"
        };
        self.path(states).join(name)
    }

    /// `program` run with `arguments` from a plain shell in a folder outside Git, with only
    /// `variables` set of those that decide the folders.
    fn run(&self, program: &Path, arguments: &[&str], variables: &[(&str, &Path)]) -> Output {
        let path = env::join_paths(
            [self.path("bin")]
                .into_iter()
                .chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = Command::new(program);
        for name in Folders::VARIABLES.into_iter().chain(Caller::MARKERS) {
            command.env_remove(name);
        }
        command
            .args(arguments)
            .current_dir(self.path("project"))
            .env_remove("KITTY_LISTEN_ON")
            .env_remove("TMUX")
            .env_remove("CODEX_SQLITE_HOME")
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("USERPROFILE", self.path("home"))
            .envs(variables.iter().copied());
        let output = output_of_a_copy(&mut command);
        assert!(output.status.success(), "{output:?}");
        output
    }

    /// The Claude and Codex profiles, Codex's database folder and the first folder on `PATH` that
    /// the stand-in client was started with.
    fn started(&self) -> Vec<PathBuf> {
        let recorded = fs::read_to_string(self.path("bin/profiles")).unwrap();
        recorded.lines().map(PathBuf::from).collect()
    }
}

/// What each file in `folder` holds, by its name.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|file| (file.clone(), fs::read(file).unwrap()))
        .collect()
}

#[test]
fn a_development_build_with_no_variable_set_leaves_the_installed_tj_and_the_profiles_alone() {
    let home = Home::new();
    let _reaper = Reaper(home.root.path());
    let built = Path::new(env!("CARGO_BIN_EXE_tj"));
    // A store that a newer build updates and seals as soon as it opens it.
    let installed = home.state("tjentic");
    drop(stores::Older::december_5(&installed));
    let before = files(&installed);

    // A command that starts no client makes nothing.
    home.run(built, &["lanes"], &[]);
    assert!(!home.state(OWN).exists());

    home.run(built, &["claude"], &[]);

    assert_eq!(files(&installed), before);
    let own = home.state(OWN);
    assert!(store_file(&own).is_file());
    let scratch = own.join("profiles");
    let codex = scratch.join(".codex");
    let own_tj = built.parent().unwrap();
    assert_eq!(
        home.started(),
        [&scratch.join(".claude"), &codex, &codex, own_tj]
    );
    assert!(!home.path("home/.claude").exists() && !home.path("home/.codex").exists());

    let named = home.path("named");
    home.run(built, &["claude"], &[("CLAUDE_CONFIG_DIR", &named)]);

    assert_eq!(home.started(), [&named, &codex, &codex, own_tj]);

    // The same program opens that store once it is installed.
    let program = home.path("installed/bin").join(format!("tj{EXE_SUFFIX}"));
    fs::copy(built, &program).unwrap();
    home.run(&program, &["init"], &[]);

    assert!(stores::is_sealed(&installed));
}
