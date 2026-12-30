//! The command module: who is calling, and the flags and commands the switch removed.

use std::process::Output;

use tempfile::TempDir;

use super::THREAD;

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The markers of a Claude session, of a Codex session, and of a client started inside the
/// other without TJ.
const CLAUDE: &[(&str, &str)] = &[("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", THREAD)];
const CODEX: &[(&str, &str)] = &[("CODEX_THREAD_ID", THREAD)];
const NESTED: &[(&str, &str)] = &[
    ("CLAUDECODE", "1"),
    ("CLAUDE_CODE_SESSION_ID", THREAD),
    ("CODEX_THREAD_ID", THREAD),
];

#[test]
fn every_removed_flag_and_command_is_refused_as_unknown_and_reads_nothing() {
    let root = TempDir::new().unwrap();
    let folder = root.path().to_str().unwrap();
    let removed: &[&[&str]] = &[
        // Folders, profiles, interpreters, listeners and marketplaces TJ finds itself.
        &["--state", folder, "lanes"],
        &["--config", folder, "lanes"],
        &["--python", folder, "lanes"],
        &["--listener", folder, "lanes"],
        &["--profile", folder, "lanes"],
        &["--claude-profile", folder, "lanes"],
        &["--codex", folder, "lanes"],
        &["selection", "--marketplace", folder],
        &["selection", "--directory", folder],
        &["item", "--config", folder, "create", "--title", "A"],
        &["item", "create", "--directory", folder, "--title", "A"],
        &["review", "7", "--host", "claude", "--config", folder],
        &[
            "review",
            "7",
            "--host",
            "claude",
            "--plugin",
            "alpha@tommystandards=a=b",
        ],
        &["recover", "--claude-profile", folder],
        &["recover", "--codex", "[\"codex\"]"],
        &[
            "sessions",
            "link",
            "--session",
            "x",
            "--item",
            "y",
            "--codex",
            "z",
        ],
        &[
            "watch",
            "--host",
            "claude",
            "--thread",
            THREAD,
            "--profile",
            folder,
        ],
        &[
            "register",
            "--item",
            "a",
            "--issue",
            "b",
            "--profile",
            folder,
        ],
        &[
            "register",
            "--item",
            "a",
            "--issue",
            "b",
            "--directory",
            folder,
        ],
        &[
            "register", "--item", "a", "--issue", "b", "--device", "1", "--inode", "2",
        ],
        // Resume is `tj recover <session id>` alone.
        &["recover", "--resume", THREAD],
        &["recover", "--resolve", THREAD],
        &["recover", "--project", folder],
        &["claude", "--resume", THREAD],
        &["codex", "--resume", THREAD],
        // Commands only Python called, and those redesigned elsewhere.
        &["worktree", "--directory", folder],
        &["worktree"],
        &["workflow", "status", "a"],
        &["workflow", "hold", "a"],
        &["plugins", "update"],
        &["plugins", "check"],
        &["sessions", "open", "--launch-id", THREAD],
        &[
            "sessions",
            "bind",
            "--launch-id",
            THREAD,
            "--session",
            THREAD,
        ],
        &[
            "sessions",
            "end",
            "--launch-id",
            THREAD,
            "--reason",
            "closed",
        ],
    ];
    for arguments in removed {
        let output = super::tj(root.path()).args(*arguments).output().unwrap();

        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        let error = stderr(&output);
        assert!(
            error.contains("unexpected argument") || error.contains("unrecognized subcommand"),
            "{arguments:?}: {error}"
        );
    }
    assert!(!super::state(root.path()).exists());
}

#[test]
fn a_command_means_the_same_from_either_clients_session_and_a_shell() {
    let root = TempDir::new().unwrap();
    for arguments in [&["lanes"][..], &["report"], &["sessions", "items"]] {
        let shell = super::tj(root.path()).args(arguments).output().unwrap();
        assert!(shell.status.success(), "{arguments:?}: {}", stderr(&shell));
        for markers in [CLAUDE, CODEX] {
            let output = super::tj(root.path())
                .args(arguments)
                .envs(markers.iter().copied())
                .output()
                .unwrap();

            assert!(
                output.status.success(),
                "{arguments:?}: {}",
                stderr(&output)
            );
            assert_eq!(output.stdout, shell.stdout, "{arguments:?} {markers:?}");
        }
    }
}

#[test]
fn a_client_started_inside_the_other_without_tj_is_refused_naming_both_markers() {
    let root = TempDir::new().unwrap();
    for arguments in [&["lanes"][..], &["report"], &["sessions", "items"]] {
        let output = super::tj(root.path())
            .args(arguments)
            .envs(NESTED.iter().copied())
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        assert!(
            stderr(&output).starts_with(
                "tj: both CLAUDE_CODE_SESSION_ID and CODEX_THREAD_ID are set, so a client was \
                 started inside the other without TJ"
            ),
            "{arguments:?}: {}",
            stderr(&output)
        );
    }
}

/// The desktop starts the command on Windows, and over SSH there is none.
#[cfg(windows)]
#[test]
fn a_handoff_over_ssh_on_windows_is_refused_even_with_a_terminal_command() {
    let root = TempDir::new().unwrap();
    let settings = super::settings(root.path());
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("config.toml"),
        "[terminal]\ncommand = [\"my-terminal\", \"{command}\"]\n",
    )
    .unwrap();

    let output = super::tj(root.path())
        .args([
            "handoff", "Task", "--title", "A task", "--lane", "L4", "--reason", "r", "--host",
            "claude",
        ])
        .current_dir(root.path())
        .env("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("no screen to open a window on over SSH"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_watch_is_for_the_calling_session_and_a_shell_names_one() {
    let root = TempDir::new().unwrap();
    let refused = |arguments: &[&str], markers: &[(&str, &str)], reason: &str| {
        let output = super::tj(root.path())
            .arg("watch")
            .args(arguments)
            .arg("--once")
            .envs(markers.iter().copied())
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        assert!(
            stderr(&output).contains(reason),
            "{arguments:?}: {}",
            stderr(&output)
        );
    };

    refused(&[], &[], "no client's session runs tj, so pass --host");
    refused(
        &["--host", "claude"],
        &[],
        "no claude conversation runs tj, so pass --thread",
    );
    refused(
        &["--host", "codex"],
        CLAUDE,
        "tj runs in a Claude Code session, so --host codex names another client",
    );
    refused(
        &["--thread", super::NEXT],
        CODEX,
        &format!(
            "tj runs in codex conversation {THREAD}, so --thread {} names another",
            super::NEXT
        ),
    );
}

#[test]
fn an_old_relay_is_told_to_restart_before_its_request_is_read() {
    let root = TempDir::new().unwrap();
    for version in ["1", "2", "3"] {
        for extra in [vec!["--prepare"], Vec::new()] {
            let output = super::tj(root.path())
                .args(["relay", "--protocol", version])
                .args(extra)
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(stderr(&output).contains("restart the app"), "{output:?}");
        }
    }
}
