//! `install.sh`'s PATH step and the source URL it takes, through the real script with a stand-in `cargo` that installs a
//! stand-in `tj`, so no test builds, reaches the network or touches a real profile: each run's
//! `HOME` is a scratch folder, and a login shell is started there to see what a new terminal sees.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use easy_ext::ext;
use tempfile::TempDir;

/// The system folders the script's own tools come from, and the only ones a run's `PATH` holds
/// besides the stand-in `cargo`'s and the ones a test names.
const SYSTEM: [&str; 2] = ["/usr/bin", "/bin"];

/// A `cargo` that reports a version and, asked to install, writes a `tj` that names the
/// commit the script expected to build.
const STAND_IN_CARGO: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then
    echo "cargo 99.0.0"
    exit 0
fi
while [ $# -gt 0 ]; do
    if [ "$1" = --root ]; then
        root=$2
    fi
    shift
done
mkdir -p "$root/bin"
printf '#!/bin/sh\necho "tj 0.1.0 %s"\n' "$TJ_EXPECTED_COMMIT" >"$root/bin/tj"
chmod +x "$root/bin/tj"
"#;

/// A scratch home, a stand-in `cargo` and a checkout for `install.sh --path` to install.
struct Machine {
    folder: TempDir,
}

impl Machine {
    fn new() -> Self {
        let machine = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        for name in ["home", "stand-in", "checkout"] {
            fs::create_dir(machine.path(name)).unwrap();
        }
        let cargo = machine.path("stand-in/cargo");
        fs::write(&cargo, STAND_IN_CARGO).unwrap();
        cargo.make_executable();
        fs::write(
            machine.path("checkout/Cargo.toml"),
            "[package]\nname = \"tj\"\n",
        )
        .unwrap();
        for arguments in [
            &["init", "--quiet"][..],
            &["add", "Cargo.toml"],
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                "A checkout",
            ],
        ] {
            let mut git = Command::new("git");
            git.args(arguments)
                .current_dir(machine.path("checkout"))
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
            // What a hook sets, which would make this the developer's repository.
            for variable in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_COMMON_DIR",
                "GIT_INDEX_FILE",
            ] {
                git.env_remove(variable);
            }
            let status = git.status().unwrap();
            assert!(status.success(), "git {arguments:?}");
        }
        machine
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    /// Cargo's bin folder under the scratch home, where `install.sh` installs by default.
    fn cargo_bin(&self) -> PathBuf {
        self.home().join(".cargo/bin")
    }

    /// `install.sh --path` the checkout, from a caller whose `PATH` starts with `caller`, then
    /// the stand-in `cargo` and the system folders, and whose environment has nothing else of
    /// the developer's, `root` being where it sets `CARGO_INSTALL_ROOT`, if anywhere.
    fn install(&self, caller: &[&Path], root: Option<&Path>) -> Output {
        let mut command = self.script(caller);
        command.arg("--path").arg(self.path("checkout"));
        if let Some(root) = root {
            command.env("CARGO_INSTALL_ROOT", root);
        }
        command.output().unwrap()
    }

    /// `install.sh`, in the environment [`Self::install`] says.
    fn script(&self, caller: &[&Path]) -> Command {
        let stand_in = self.path("stand-in");
        let path = std::env::join_paths(
            caller
                .iter()
                .copied()
                .chain([stand_in.as_path()])
                .chain(SYSTEM.iter().map(Path::new)),
        )
        .unwrap();
        let mut command = Command::new("sh");
        command
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh"))
            .env_clear()
            .env("HOME", self.home())
            .env("PATH", path);
        command
    }

    /// What a new terminal finds as `tj`: a login `bash` on this home, as a user opens one.
    fn new_terminal_finds_tj(&self) -> String {
        let output = Command::new("bash")
            .args(["-lc", "command -v tj"])
            .env_clear()
            .env("HOME", self.home())
            .env("PATH", std::env::join_paths(SYSTEM).unwrap())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn profile(&self) -> String {
        fs::read_to_string(self.home().join(".profile")).unwrap_or_default()
    }
}

#[ext(PathExt)]
impl Path {
    /// Make this file one the owner may run.
    fn make_executable(&self) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(self, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[ext(OutputExt)]
impl Output {
    /// Fail the test with what the command printed, unless it succeeded.
    fn succeeded(&self) {
        assert!(
            self.status.success(),
            "{}",
            String::from_utf8_lossy(&self.stderr)
        );
    }
}

/// The profile line for the folder `bin`, as `install.sh` writes it.
fn line(bin: &Path) -> String {
    format!(
        "case \":$PATH:\" in *\":{0}:\"*) ;; *) export PATH=\"{0}:$PATH\" ;; esac",
        bin.display()
    )
}

#[test]
fn a_new_terminal_finds_tj_whatever_the_installing_callers_path_held() {
    // What the caller's PATH holds, as a folder under the scratch machine, and whether the
    // installation root is another than Cargo's.
    let cases = [
        (
            "Cargo's bin folder is on it",
            Some("home/.cargo/bin"),
            false,
        ),
        ("it lacks the folder", None, false),
        (
            "the install root's bin folder is on it",
            Some("root/bin"),
            true,
        ),
    ];
    for (case, held, custom_root) in cases {
        let machine = Machine::new();
        let folders: Vec<PathBuf> = held
            .map(|folder| machine.path(folder))
            .into_iter()
            .collect();
        let held: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
        let root = machine.path("root");
        let bin = if custom_root {
            root.join("bin")
        } else {
            machine.cargo_bin()
        };

        machine
            .install(&held, custom_root.then_some(root.as_path()))
            .succeeded();

        assert!(
            machine.profile().lines().any(|found| found == line(&bin)),
            "{case}"
        );
        assert_eq!(
            machine.new_terminal_finds_tj(),
            bin.join("tj").to_str().unwrap(),
            "{case}"
        );
    }
}

#[test]
fn installing_twice_writes_the_profile_line_once() {
    let machine = Machine::new();
    let bin = machine.cargo_bin();

    machine.install(&[&bin], None).succeeded();
    machine.install(&[&bin], None).succeeded();

    let written = machine.profile();
    assert_eq!(
        written.lines().filter(|found| *found == line(&bin)).count(),
        1,
        "{written}"
    );
}

#[test]
fn a_profile_already_holding_what_an_earlier_install_wrote_is_left_alone() {
    let machine = Machine::new();
    let bin = machine.cargo_bin();
    let earlier = format!("export PATH=\"{}:$PATH\"\n", bin.display());
    fs::write(machine.home().join(".profile"), &earlier).unwrap();

    machine.install(&[&bin], None).succeeded();

    assert_eq!(machine.profile(), earlier);
}

#[test]
fn a_shell_that_already_holds_the_folder_keeps_its_order() {
    let machine = Machine::new();
    let bin = machine.cargo_bin();
    machine.install(&[], None).succeeded();

    // Another folder ahead of Cargo's, as a toolchain shim's environment puts it.
    let output = Command::new("bash")
        .args(["-c", ". \"$HOME/.profile\"; printf %s \"$PATH\""])
        .env_clear()
        .env("HOME", machine.home())
        .env("PATH", format!("/shim:{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("/shim:{}:/usr/bin:/bin", bin.display())
    );
}

#[test]
fn a_tj_ahead_of_the_install_on_the_callers_path_fails_the_install() {
    let machine = Machine::new();
    let stale = machine.path("stale");
    fs::create_dir(&stale).unwrap();
    fs::write(stale.join("tj"), "#!/bin/sh\n").unwrap();
    stale.join("tj").make_executable();

    let output = machine.install(&[&stale, &machine.cargo_bin()], None);

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("comes before"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_profile_that_cannot_be_written_is_reported_and_the_install_goes_on() {
    use std::os::unix::fs::PermissionsExt;

    let machine = Machine::new();
    let profile = machine.home().join(".profile");
    fs::write(&profile, "").unwrap();
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o444)).unwrap();

    let output = machine.install(&[&machine.cargo_bin()], None);

    output.succeeded();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("can't write"), "{said}");
    assert!(said.contains(&line(&machine.cargo_bin())), "{said}");
}

#[test]
fn rolling_back_to_a_build_without_app_programs_says_so_and_succeeds() {
    let machine = Machine::new();
    let cargo = machine.path("stand-in/cargo");
    // An earlier build knows no `agents` command.
    let earlier = STAND_IN_CARGO.replace(
        r"#!/bin/sh\necho",
        r#"#!/bin/sh\n[ "$1" = agents ] && exit 2\necho"#,
    );
    assert_ne!(earlier, STAND_IN_CARGO);
    fs::write(&cargo, earlier).unwrap();
    let said = |output: Output| {
        output.succeeded();
        String::from_utf8(output.stderr).unwrap()
    };
    let bin = machine.cargo_bin();
    let warning = "doesn't run chats in apps";

    // A machine that never had the app programs has nothing to put back.
    let fresh = said(machine.install(&[&bin], None));
    assert!(!fresh.contains(warning), "{fresh}");

    fs::write(bin.join("tj-codex"), "").unwrap();
    let rolled_back = said(machine.install(&[&bin], None));
    assert!(rolled_back.contains(warning), "{rolled_back}");
}

#[test]
fn a_repository_url_holding_a_credential_is_refused_before_anything_runs() {
    let machine = Machine::new();
    let git = machine.path("stand-in/git");
    let log = machine.path("git.log");
    // It fetches nothing, so an accepted URL ends at the fetch, which repeats the URL as Git does.
    fs::write(
        &git,
        format!(
            "#!/bin/sh\necho \"$*\" >>'{}'\n[ \"$1\" = init ] && exit 0\n\
             echo \"fatal: unable to access $*\" >&2; exit 128\n",
            log.display()
        ),
    )
    .unwrap();
    git.make_executable();
    // Whether the script runs Git, and then whether it shows the URL.
    for (url, accepted, shown) in [
        ("ssh://git@git.example/tj.git", true, true),
        ("git+ssh://git@git.example:22/tj.git", true, true),
        ("ssh+git://git@git.example/tj.git", true, true),
        // An @ after the address may end a password holding an unencoded /, ? or #.
        ("https://git.example/@a/tj.git", true, false),
        ("https://me:s3/cret@git.example/tj.git", true, false),
        ("https://me:s3?cret@git.example/tj.git", true, false),
        ("https://me:s3#cret@git.example/tj.git", true, false),
        ("https://s3cret@git.example/tj.git", false, false),
        ("https://me:s3cret@git.example/tj.git", false, false),
        ("ssh://git:s3cret@git.example/tj.git", false, false),
        ("ssh+git://git:s3cret@git.example/tj.git", false, false),
    ] {
        let output = machine
            .script(&[])
            .args(["--repository", url])
            .output()
            .unwrap();

        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{url}");
        assert_eq!(output.stdout, b"", "{url}");
        assert_eq!(log.exists(), accepted, "{url}: {said}");
        if accepted {
            fs::remove_file(&log).unwrap();
        } else {
            assert!(said.contains("holds a credential"), "{url}: {said}");
        }
        if shown {
            assert!(said.contains(&format!("from {url}")), "{url}: {said}");
            assert!(said.contains("unable to access"), "{url}: {said}");
        } else {
            assert!(!said.contains("git.example"), "{url}: {said}");
        }
        if accepted && !shown {
            assert!(
                said.contains("not shown since it may hold"),
                "{url}: {said}"
            );
        }
    }
}
