//! `check.sh`, the command a contributor runs before a push, through the real script and the
//! workflow it reads CI's checker commit from, with a stand-in `cargo`, so no test builds,
//! reaches the network or installs anything.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// An `install` that leaves a checker which records how it was run.
const INSTALLS: &str = r#"printf '#!/bin/sh\necho "$*" >"$HOME/checked"\n' >"$HOME/.cargo/bin/check-rust-standards"
    chmod +x "$HOME/.cargo/bin/check-rust-standards""#;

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
        fs::copy(real.join(WORKFLOW), root.join(WORKFLOW)).unwrap();
        checkout.place(&real.join("check.sh"), "check.sh");
        checkout.stand_in(
            "cargo",
            &format!(
                "echo \"$*\" >>\"$HOME/calls\"\n\
                 case \"$*\" in\n\
                 'install --list'*) ;;\n\
                 install*) {install} ;;\n\
                 *nothing::*) ;;\n\
                 *native::*--list*) echo 'native::a: test' ;;\n\
                 *--ignored*) ;;\n\
                 *--list*) echo 'a: test' ;;\n\
                 *broken::*) exit 101 ;;\n\
                 esac"
            ),
        );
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

    /// The program `name`, first on the checkout's `PATH`, as a shell script of `body`.
    fn stand_in(&self, name: &str, body: &str) {
        let source = self.folder.path().join("source");
        fs::write(&source, format!("#!/bin/sh\n{body}\n")).unwrap();
        self.place(&source, &format!(".cargo/bin/{name}"));
        fs::remove_file(source).unwrap();
    }

    /// Copies a program from a process of its own: Linux doesn't run a file this one may still
    /// have open for writing in a child another test just forked.
    fn place(&self, source: &Path, file: &str) {
        let status = Command::new("install")
            .args(["-m", "755"])
            .args([source, &self.folder.path().join(file)])
            .status()
            .unwrap();
        assert!(status.success(), "install {file}: {status}");
    }

    fn check(&self, arguments: &[&str]) -> Output {
        self.isolated(Command::new("./check.sh"))
            .args(arguments)
            .output()
            .unwrap()
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.folder.path().join("calls")).unwrap()
    }
}

#[test]
fn a_missing_checker_is_installed_and_run() {
    let checkout = Checkout::new(INSTALLS);

    let output = checkout.check(&["--lib", "github::"]);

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
fn the_unit_tests_include_the_programs_own() {
    let checkout = Checkout::new(INSTALLS);

    let output = checkout.check(&[]);

    assert!(output.status.success(), "{output:?}");
    assert!(
        checkout.calls().contains(" --lib --bins\n"),
        "{}",
        checkout.calls()
    );
}

#[test]
fn the_checker_is_found_in_a_workflow_with_windows_line_endings() {
    let checkout = Checkout::new(INSTALLS);
    // Stops the workflow lint, which the change below asks for, before it reaches the network.
    checkout.stand_in("gh", "exit 1");
    let workflow = checkout.folder.path().join(WORKFLOW);
    let text = fs::read_to_string(&workflow).unwrap();
    fs::write(&workflow, text.replace('\n', "\r\n")).unwrap();

    checkout.check(&[]);

    assert!(checkout.folder.path().join("checked").exists());
}

/// Each run ends with the name of the one check that failed or couldn't run, after the others ran.
#[test]
fn a_check_that_fails_or_cannot_run_fails_the_run_by_name() {
    for (install, tests, named) in [
        ("exit 101", "github::", "Rust standards"),
        (INSTALLS, "nothing::", "Tests"),
        // Every native case is ignored unless the run asks for them.
        (INSTALLS, "native::", "Tests"),
        (INSTALLS, "broken::", "Tests"),
    ] {
        let checkout = Checkout::new(install);

        let output = checkout.check(&["--lib", tests]);

        assert_eq!(output.status.code(), Some(1), "{named}: {output:?}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(
            said.ends_with(&format!("failed or could not run:\n  {named}\n")),
            "{said}"
        );
        assert!(
            checkout.calls().contains("test --locked"),
            "{}",
            checkout.calls()
        );
    }
}

#[test]
fn the_workflow_lint_does_not_pass_without_a_github_login() {
    let checkout = Checkout::new(INSTALLS);
    for (program, body) in [
        ("uv", "exit 0"),
        ("curl", "exit 0"),
        ("shellcheck", "exit 0"),
        ("gh", "exit 1"),
    ] {
        checkout.stand_in(program, body);
    }
    fs::write(checkout.folder.path().join(".github/new.yml"), "").unwrap();

    let output = checkout.check(&[]);

    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        said.ends_with("failed or could not run:\n  Workflow lint\n"),
        "{said}"
    );
}
