//! The memory notes a session starts with, through `tj claude` and `tj codex` on the Claude
//! rig's stand-ins, with a `gh` that serves each issue from a file.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Output,
};

use serde_json::Value;

use super::{
    Reaper,
    claude::{EXIT, Rig, after, git},
};

/// A stand-in `gh` that answers a REST request for `repos/…` with the file of that path under
/// `github` beside `bin`, GitHub's 404 when there is none, and nothing while `offline` exists.
const GH: &str = r#"#!/bin/sh
out="$(dirname "$0")/.."
for argument in "$@"; do
    case "$argument" in repos/*) path="$argument" ;; esac
done
if [ -z "$path" ]; then exit 1; fi
if [ -e "$out/offline" ]; then echo "error connecting to api.github.com" >&2; exit 1; fi
if [ -e "$out/github/$path" ]; then
    printf 'HTTP/2.0 200 OK\nContent-Type: application/json\n\n'
    cat "$out/github/$path"
else
    printf 'HTTP/2.0 404 Not Found\nContent-Type: application/json\n\n{"message":"Not Found"}'
    exit 1
fi
"#;

/// The Claude rig with [`GH`], and a repository `plain` that selects no plugin and no tracker.
fn rig() -> (Rig, PathBuf) {
    let rig = Rig::new();
    let gh = rig.path("bin/gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let plain = rig.path("plain");
    repository(&plain);
    (rig, plain)
}

fn repository(folder: &Path) {
    git(folder, &["init", "--quiet"]);
    git(
        folder,
        &["commit", "--quiet", "--allow-empty", "-m", "Start"],
    );
}

/// Have GitHub answer `state` for the issue or pull request `number` of `repository`.
fn answers(rig: &Rig, repository: &str, number: u32, state: &str) {
    let file = rig.path(&format!("github/repos/{repository}/issues/{number}"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, state).unwrap();
}

const OPEN: &str = r#"{"state":"open"}"#;
const MERGED: &str = r#"{"state":"closed","pull_request":{"merged_at":"2026-12-24T09:00:00Z"}}"#;
const NOT_PLANNED: &str = r#"{"state":"closed","state_reason":"not_planned"}"#;

fn memory(repository: &Path) -> PathBuf {
    repository.join(".git/tjentic/memory")
}

/// Write the note `name` in `repository`'s notes, as a script would, with its line in the index.
fn note(repository: &Path, name: &str, replaced_by: Option<&str>) {
    let notes = memory(repository).join("notes");
    fs::create_dir_all(&notes).unwrap();
    let replaced = replaced_by.map_or_else(String::new, |url| format!("  replaced_by: {url}\n"));
    fs::write(
        notes.join(format!("{name}.md")),
        format!("---\nname: {name}\nmetadata:\n  type: feedback\n{replaced}---\n\n{name}\n"),
    )
    .unwrap();
    let index = notes.join("MEMORY.md");
    let mut lines = fs::read_to_string(&index).unwrap_or_default();
    lines.push_str(&format!("- [{name}]({name}.md) — {name}\n"));
    fs::write(index, lines).unwrap();
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Start Claude in `folder`, and what TJ printed.
fn start(rig: &Rig, folder: &Path) -> String {
    let output = rig.claude(folder, None);
    assert_eq!(output.status.code(), Some(EXIT), "{}", stderr(&output));
    stderr(&output)
}

/// Every file under `folder`, by its path there, with its text.
fn files(folder: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = fs::read_to_string(&path).unwrap();
                found.insert(path.strip_prefix(folder).unwrap().to_path_buf(), text);
            }
        }
    }
    found
}

#[test]
fn a_note_whose_replacement_shipped_elsewhere_is_archived_before_the_client_starts() {
    let (rig, plain) = rig();
    let _reaper = Reaper(rig.root.path());
    answers(&rig, "other/place", 5, MERGED);
    answers(&rig, "other/place", 6, OPEN);
    answers(&rig, "other/place", 7, NOT_PLANNED);
    note(
        &plain,
        "shipped",
        Some("https://github.com/other/place/pull/5"),
    );
    note(
        &plain,
        "open",
        Some("https://github.com/other/place/issues/6"),
    );
    note(
        &plain,
        "dropped",
        Some("https://github.com/other/place/issues/7"),
    );
    note(&plain, "script", None);
    let before = files(&memory(&plain).join("notes"));

    let printed = start(&rig, &plain);

    let index = fs::read_to_string(rig.path("index")).unwrap();
    assert_eq!(
        index,
        "- [open](open.md) — open\n- [dropped](dropped.md) — dropped\n- [script](script.md) — script\n"
    );
    let archive = files(&memory(&plain).join("archive"));
    let (place, text) = archive.first_key_value().unwrap();
    assert_eq!(archive.len(), 1, "{archive:#?}");
    assert!(place.ends_with("shipped.md"), "{place:?}");
    assert_eq!(text, &before[Path::new("shipped.md")]);
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    for said in [&printed, &instructions] {
        assert!(
            said.contains("shipped.md was replaced by https://github.com/other/place/pull/5"),
            "{said}"
        );
        assert!(said.contains("dropped.md is to be replaced by"), "{said}");
        assert!(
            said.contains("script.md names nothing that replaces it"),
            "{said}"
        );
        assert!(!said.contains("open.md"), "{said}");
    }
}

#[test]
fn an_unreachable_github_flags_every_note_and_moves_none() {
    let (rig, plain) = rig();
    let _reaper = Reaper(rig.root.path());
    answers(&rig, "other/place", 5, MERGED);
    note(
        &plain,
        "shipped",
        Some("https://github.com/other/place/pull/5"),
    );
    fs::write(rig.path("offline"), "").unwrap();
    let before = files(&memory(&plain).join("notes"));

    let printed = start(&rig, &plain);

    assert!(
        printed.contains("shipped.md names a replacement TJ couldn't check"),
        "{printed}"
    );
    assert_eq!(files(&memory(&plain).join("notes")), before);
    assert!(!memory(&plain).join("archive").exists());
    // Asked again once GitHub answers.
    fs::remove_file(rig.path("offline")).unwrap();
    start(&rig, &plain);
    assert!(!memory(&plain).join("notes/shipped.md").exists());
}

#[test]
fn worktrees_of_a_clone_share_notes_and_two_repositories_do_not() {
    let (rig, plain) = rig();
    let _reaper = Reaper(rig.root.path());
    let linked = rig.path("linked");
    git(
        &plain,
        &["worktree", "add", "--quiet", linked.to_str().unwrap()],
    );
    let other = rig.path("other");
    repository(&other);
    let folder = |from: &Path| {
        start(&rig, from);
        let settings: Value = serde_json::from_str(after(&rig.arguments(), "--settings")).unwrap();
        settings["autoMemoryDirectory"].as_str().unwrap().to_owned()
    };

    let main = folder(&plain);

    assert_eq!(
        fs::canonicalize(&main).unwrap(),
        fs::canonicalize(memory(&plain).join("notes")).unwrap()
    );
    assert_eq!(folder(&linked), main);
    assert_ne!(folder(&other), main);
}

#[test]
fn claude_s_own_notes_are_copied_once_flagged_and_left_as_they_were() {
    let (rig, plain) = rig();
    let _reaper = Reaper(rig.root.path());
    let name: String = fs::canonicalize(&plain)
        .unwrap()
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let own = rig.path(&format!("claude/projects/{name}/memory"));
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("old.md"), "---\nname: old\n---\nOld.\n").unwrap();
    fs::write(own.join("MEMORY.md"), "- [Old](old.md) — old\n").unwrap();
    let before = files(&own);

    let printed = start(&rig, &plain);

    assert!(printed.contains("copied 2 files"), "{printed}");
    assert!(
        printed.contains("old.md names nothing that replaces it"),
        "{printed}"
    );
    assert_eq!(files(&own), before);
    assert_eq!(files(&memory(&plain).join("notes")), before);
    let again = start(&rig, &plain);
    assert!(!again.contains("copied"), "{again}");
}

#[test]
fn codex_is_given_the_index_and_the_flagged_notes() {
    let (rig, plain) = rig();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    note(&plain, "script", None);

    let output = rig.codex_command(&plain).output().unwrap();

    let arguments = rig.codex_arguments().join("\n");
    for said in [
        "write_note",
        "- [script](script.md) — script",
        "script.md names nothing that replaces it",
    ] {
        assert!(arguments.contains(said), "{said}: {}", stderr(&output));
    }
}
