//! Rebuilds when a migration is added or renamed, so `embed_migrations!` embeds the store's
//! current baseline, and names the commit `tj` is built from, so `tj --version` and the update
//! check can tell builds apart, and the toolchain it pins, for the commands the update check
//! prints.

use std::{fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=rust-toolchain.toml");
    let pinned =
        fs::read_to_string("rust-toolchain.toml").expect("rust-toolchain.toml is beside this file");
    let channel = pinned
        .lines()
        .find_map(|line| {
            let value = line
                .trim()
                .strip_prefix("channel")?
                .trim()
                .strip_prefix('=')?;
            Some(value.trim().trim_matches('"'))
        })
        .expect("rust-toolchain.toml names a channel");
    println!("cargo:rustc-env=TJ_TOOLCHAIN={channel}");
    // Cargo's checkout of a Git source keeps its `.git`, as a clone does, so an install from
    // either knows its commit. A source without one, such as a packaged crate, doesn't.
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "(commit unknown)".to_owned());
    println!("cargo:rustc-env=TJ_COMMIT={commit}");
    // In the target folder the installers and the update share, Cargo didn't run this script
    // again for the checkout of a new, empty commit, so the program kept the previous commit.
    // They set this to the commit they expect, which makes Cargo run it again; the commit is
    // still read from Git.
    println!("cargo:rerun-if-env-changed=TJ_EXPECTED_COMMIT");
    // A new commit moves `HEAD` or the branch it names, loose or packed, and adds to `HEAD`'s
    // log, which covers a packed branch whose loose file doesn't exist yet.
    let mut watched = vec![
        "HEAD".to_owned(),
        "packed-refs".to_owned(),
        "logs/HEAD".to_owned(),
    ];
    watched.extend(git(&["symbolic-ref", "--quiet", "HEAD"]));
    for name in watched {
        // A path that doesn't exist would rebuild every time.
        if let Some(path) = git(&["rev-parse", "--git-path", &name])
            && Path::new(&path).exists()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// What `git` prints for `arguments` in the package's folder, or `None` when it fails. A build
/// started from a Git hook inherits the hooked repository's variables, such as `GIT_DIR`, which
/// would name that repository's commit, so they are removed.
fn git(arguments: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    let local = Command::new("git")
        .args(["rev-parse", "--local-env-vars"])
        .output()
        .ok()?;
    for variable in String::from_utf8_lossy(&local.stdout).lines() {
        git.env_remove(variable);
    }
    let output = git.args(arguments).output().ok()?;
    let printed = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !printed.is_empty()).then_some(printed)
}
