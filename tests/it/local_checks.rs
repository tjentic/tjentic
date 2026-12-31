//! `check.sh`, the command a contributor runs before a push, through the real script and the
//! workflow it reads CI's checker commit from, with a stand-in `cargo`, so no test builds,
//! reaches the network or installs anything.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use tempfile::TempDir;

/// A checkout holding the real script and workflow, and a home whose Cargo has no checker yet.
struct Checkout {
    folder: TempDir,
}

impl Checkout {
    /// `install` is what the stand-in `cargo` does when asked to install the checker.
    fn new(install: &str) -> Self {
        let checkout = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        let root = checkout.folder.path();
        let real = Path::new(env!("CARGO_MANIFEST_DIR"));
        fs::create_dir_all(root.join(".github/workflows")).unwrap();
        fs::create_dir_all(root.join(".cargo/bin")).unwrap();
        for file in ["check.sh", ".github/workflows/ci.yml"] {
            fs::copy(real.join(file), root.join(file)).unwrap();
        }
        let cargo = root.join(".cargo/bin/cargo");
        fs::write(
            &cargo,
            format!(
                "#!/bin/sh\necho \"$*\" >>\"$HOME/calls\"\n\
                 case \"$*\" in 'install --list') ;; install*) {install} ;; esac\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
        for arguments in [
            &["init", "--quiet"][..],
            &["add", "."],
            &["commit", "--quiet", "--message", "A checkout"],
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        ] {
            let output = checkout
                .isolated(Command::new("git"))
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {arguments:?}: {output:?}");
        }
        checkout
    }

    /// `command` in the checkout, with nothing of the developer's own in its environment.
    fn isolated(&self, mut command: Command) -> Command {
        let root = self.folder.path();
        command
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join(".cargo/bin").display()),
            )
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for role in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{role}_NAME"), "Test")
                .env(format!("GIT_{role}_EMAIL"), "test@example.invalid");
        }
        command
    }

    fn check(&self) -> Output {
        self.isolated(Command::new("./check.sh"))
            .args(["--lib", "github::"])
            .output()
            .unwrap()
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.folder.path().join("calls")).unwrap()
    }
}

#[test]
fn a_missing_checker_is_installed_and_run() {
    let checkout = Checkout::new(
        r#"printf '#!/bin/sh\necho "$*" >"$HOME/checked"\n' >"$HOME/.cargo/bin/check-rust-standards"
           chmod +x "$HOME/.cargo/bin/check-rust-standards""#,
    );

    let output = checkout.check();

    assert!(output.status.success(), "{output:?}");
    let checked = fs::read_to_string(checkout.folder.path().join("checked")).unwrap();
    assert_eq!(checked, "--root .\n");
    assert!(
        checkout
            .calls()
            .contains("test --locked --all-features --no-fail-fast --lib github::\n"),
        "{}",
        checkout.calls()
    );
}

#[test]
fn a_checker_that_cannot_be_installed_fails_the_run_by_name() {
    let checkout = Checkout::new("exit 101");

    let output = checkout.check();

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        said.ends_with("failed or could not run:\n  Rust standards\n"),
        "{said}"
    );
    // The other checks still ran.
    assert!(
        checkout.calls().contains("test --locked"),
        "{}",
        checkout.calls()
    );
}
