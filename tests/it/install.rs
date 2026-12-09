//! `install.sh`'s PATH step, through the real script with a stand-in `cargo` that installs a
//! stand-in `tj`, so no test builds, reaches the network or touches a real profile: each run's
//! `HOME` is a scratch folder, and a login shell is started there to see what a new terminal sees.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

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
        make_executable(&cargo);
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
            let status = Command::new("git")
                .args(arguments)
                .current_dir(machine.path("checkout"))
                .status()
                .unwrap();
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
            .arg("--path")
            .arg(self.path("checkout"))
            .env_clear()
            .env("HOME", self.home())
            .env("PATH", path);
        if let Some(root) = root {
            command.env("CARGO_INSTALL_ROOT", root);
        }
        command.output().unwrap()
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

fn make_executable(file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_caller_whose_path_already_holds_cargos_bin_folder_still_gets_the_profile_line() {
    let machine = Machine::new();
    let bin = machine.cargo_bin();

    succeeded(&machine.install(&[&bin], None));

    assert!(
        machine
            .profile()
            .lines()
            .any(|line| line == format!("export PATH=\"{}:$PATH\"", bin.display())),
        "{}",
        machine.profile()
    );
    assert_eq!(
        machine.new_terminal_finds_tj(),
        bin.join("tj").to_str().unwrap()
    );
}

#[test]
fn a_caller_whose_path_lacks_cargos_bin_folder_gets_the_profile_line() {
    let machine = Machine::new();

    succeeded(&machine.install(&[], None));

    assert_eq!(
        machine.new_terminal_finds_tj(),
        machine.cargo_bin().join("tj").to_str().unwrap()
    );
}

#[test]
fn a_caller_whose_path_holds_the_install_root_folder_still_gets_the_profile_line() {
    let machine = Machine::new();
    let root = machine.path("root");
    let bin = root.join("bin");

    succeeded(&machine.install(&[&bin], Some(&root)));

    assert_eq!(
        machine.new_terminal_finds_tj(),
        bin.join("tj").to_str().unwrap()
    );
}

#[test]
fn installing_twice_writes_the_profile_line_once() {
    let machine = Machine::new();
    let bin = machine.cargo_bin();

    succeeded(&machine.install(&[&bin], None));
    succeeded(&machine.install(&[&bin], None));

    let line = format!("export PATH=\"{}:$PATH\"", bin.display());
    let written = machine.profile();
    assert_eq!(
        written.lines().filter(|found| *found == line).count(),
        1,
        "{written}"
    );
}
