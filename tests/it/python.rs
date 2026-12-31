//! Python is gone: no Python file, packaging or tool versions, no `tj-listener`, and nothing
//! under `src/`, `tests/` or `.github/` that installs or runs Python or uv, as the Rust-only
//! design's case 3 asks. The native and install jobs prove the rest at run time, with `python`,
//! `python3` and `uv` programs that fail.

use std::{fs, path::Path, process::Command};

/// The folders whose text is searched.
const SEARCHED: [&str; 3] = ["src/", "tests/", ".github/"];
/// Files only Python's packaging or tools read.
const PACKAGING: [&str; 5] = [
    "pyproject.toml",
    "uv.lock",
    "MANIFEST.in",
    ".python-version",
    "requirements.txt",
];
/// Text that installs or runs Python or uv, or names Python's launcher.
const RUNS_PYTHON: &[&str] = &[
    "setup-python",
    "shell: python",
    "#!/usr/bin/env python",
    "Command::new(\"python",
    "Command::new(\"py\"",
    "Command::new(\"uv",
    "python3 scripts/",
    "setup-uv",
    "uv run",
    "uv tool",
    "uv pip",
    "uv sync",
    "uv venv",
    "uv build",
    "uv add",
    "uvx ",
    "pip install",
    "pip3 install",
    "install python",
    "uv init",
    "python -",
    "python3 -",
    "python -m",
    "tj-listener",
];
/// Lines that may run uv until the Rust-only design's question 5 decides the docs check: the
/// documentation standards publish their checker only as a Python package.
const DOCS_CHECK: [(&str, &str); 2] = [
    (".github/workflows/ci.yml", "astral-sh/setup-uv@"),
    (
        ".github/workflows/ci.yml",
        "uv tool run --from \"git+https://github.com/tommystandards/documentation.git@",
    ),
];

/// The reader of an agent's Bash commands: its tests' text is commands TJ reads and never runs.
const READS_COMMANDS: &str = "src/shell.rs";

fn tracked() -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "git ls-files failed");
    String::from_utf8(output.stdout)
        .unwrap()
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn no_python_file_or_packaging_is_tracked() {
    let python: Vec<String> = tracked()
        .into_iter()
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            Path::new(path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("py"))
                || PACKAGING.contains(&name)
                || path.starts_with("scripts/")
        })
        .collect();

    assert_eq!(python, Vec::<String>::new());
}

#[test]
fn nothing_installs_or_runs_python_or_uv() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // This file names what it searches for.
    let this = file!().replace('\\', "/");
    let mut found = Vec::new();
    for path in tracked() {
        if !SEARCHED.iter().any(|folder| path.starts_with(folder))
            || path == this
            || path == READS_COMMANDS
        {
            continue;
        }
        // A binary fixture holds no command.
        let Ok(text) = fs::read_to_string(root.join(&path)) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            let allowed = DOCS_CHECK
                .iter()
                .any(|(file, text)| path == *file && line.contains(text));
            if !allowed && RUNS_PYTHON.iter().any(|text| line.contains(text)) {
                found.push(format!("{path}:{}: {}", number + 1, line.trim()));
            }
        }
    }

    assert_eq!(found, Vec::<String>::new());
}
