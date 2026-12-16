//! `tj review` on a pull request whose files Git lists in a form TJ can't read, with `git` and
//! `gh` stand-ins on PATH.

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use url::Url;

const PULL: &str = "https://github.com/tjentic/demo/pull/7";

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test"])
        .args(["-c", "user.email=test@example.invalid"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// What `tj review` says of a pull request that adds one binary file, when `git` prints
/// `printed`, as `printf` writes it, for a command naming `step`.
fn review(step: &str, printed: &str) -> String {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    for folder in ["demo", "bin", "gh"] {
        fs::create_dir(path.join(folder)).unwrap();
    }
    let demo = path.join("demo");
    git(&demo, &["init", "--quiet"]);
    git(&demo, &["commit", "--quiet", "--allow-empty", "-m", "Base"]);
    let base = git(&demo, &["rev-parse", "HEAD"]);
    fs::write(demo.join("app.bin"), "x\0y").unwrap();
    git(&demo, &["add", "--all"]);
    git(&demo, &["commit", "--quiet", "-m", "Change"]);
    let head = git(&demo, &["rev-parse", "HEAD"]);
    git(&demo, &["update-ref", "refs/pull/7/head", &head]);

    let compiled = Command::new("rustc")
        .arg("--edition=2024")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/review_gh.rs"))
        .arg("-o")
        .arg(path.join("bin/gh"))
        .status()
        .unwrap();
    assert!(compiled.success());
    fs::write(path.join("gh/repository"), "tjentic/demo").unwrap();
    fs::write(path.join("gh/pull"), format!("{PULL}\n{base}\n{head}\n")).unwrap();

    let real = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let git = format!(
        "case \" $* \" in *\" {step} \"*) printf '{printed}'; exit;; esac\n\
         exec '{real}' \"$@\""
    );
    // A review that goes on finds no real client either.
    for (program, script) in [("git", git.as_str()), ("claude", "exit 1")] {
        let file = path.join("bin").join(program);
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let mut programs = vec![path.join("bin")];
    programs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let output = super::tj(path)
        // Nothing answers there, so a review that goes on reaches no real GitHub.
        .args(["review", "--github-api", "http://127.0.0.1:9"])
        .args(["7", "--host", "claude", "--lane", "L4"])
        .args(["--reason", "Ordinary review"])
        .current_dir(&demo)
        .env("PATH", env::join_paths(programs).unwrap())
        .env("FAKE_GH", path.join("gh"))
        .env("GIT_CONFIG_COUNT", "1")
        .env(
            "GIT_CONFIG_KEY_0",
            format!("url.{}.insteadOf", Url::from_file_path(&demo).unwrap()),
        )
        .env("GIT_CONFIG_VALUE_0", "https://github.com/tjentic/demo.git")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn a_changed_file_git_lists_in_an_unknown_form_stops_the_review() {
    for (step, printed, said) in [
        ("--numstat", r"garbled\0", r#""garbled""#),
        (
            "--raw",
            r":100644 garbled\0app.bin\0",
            r#"":100644 garbled""#,
        ),
        ("-s", r"many\n", "isn't a size"),
    ] {
        let error = review(step, printed);

        assert!(error.contains(said), "{step}: {error}");
    }
}
