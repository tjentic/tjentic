//! `tj usage`, and the tool that answers the same, with stand-in clients that say what their
//! accounts have left.

use std::{fs, process::Output};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{claude::Rig, mcp::Server};

/// A rig whose clients each have a plan, in a time zone five and a half hours ahead of UTC.
fn with_plans() -> Rig {
    let rig = Rig::new();
    rig.with_codex();
    let claude = json!({"type": "control_response", "response": {
        "subtype": "success",
        "response": {"rate_limits": {"limits": [
            {"kind": "session", "percent": 12, "resets_at": null, "scope": null},
            {"kind": "weekly_all", "percent": 41, "resets_at": "2026-12-30T02:00:00+00:00", "scope": null},
            {"kind": "weekly_scoped", "percent": 100, "resets_at": "2026-12-30T22:00:00+00:00",
             "scope": {"model": {"display_name": "Fable"}}},
        ]}},
    }});
    fs::write(rig.path("usage.json"), format!("{claude}\n")).unwrap();
    let codex = json!({"rateLimits": {
        "primary": {"usedPercent": 3, "windowDurationMins": 300, "resetsAt": 1_798_596_000},
        "secondary": {"usedPercent": 60, "windowDurationMins": 10080, "resetsAt": null},
    }});
    fs::write(rig.path("codex-usage.json"), codex.to_string()).unwrap();
    rig
}

fn usage(rig: &Rig, arguments: &[&str]) -> Output {
    let output = rig
        .tj(&rig.project)
        .arg("usage")
        .args(arguments)
        .env("TZ", "Asia/Kolkata")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    output
}

fn printed(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn each_plan_s_windows_show_what_is_left_and_when_they_reset_in_the_user_s_time() {
    let rig = with_plans();

    let text = printed(&usage(&rig, &[]));

    assert_eq!(
        text,
        "\
client  counts       window   used  left  resets
claude  every model  5 hours   12%   88%  not given
claude  every model  1 week    41%   59%  Wed 30 Dec, 07:30
claude  Fable        1 week   100%    0%  Thu 31 Dec, 03:30
codex   every model  5 hours    3%   97%  Wed 30 Dec, 07:30
codex   every model  1 week    60%   40%  not given
"
    );
}

#[test]
fn an_agent_s_tool_answers_what_the_command_prints_for_a_program() {
    let rig = with_plans();
    let window = |counts: &str, window: &str, used: u8, resets: Option<&str>| json!({"counts": counts, "window": window, "used": used, "left": 100 - used, "resets": resets});
    let (morning, night) = ("2026-12-30T07:30:00+05:30", "2026-12-31T03:30:00+05:30");
    let every = "every model";
    let expected = json!([
        {"client": "claude", "windows": [
            window(every, "5 hours", 12, None),
            window(every, "1 week", 41, Some(morning)),
            window("Fable", "1 week", 100, Some(night)),
        ]},
        {"client": "codex", "windows": [
            window(every, "5 hours", 3, Some(morning)),
            window(every, "1 week", 60, None),
        ]},
    ]);

    let output = usage(&rig, &["--json"]);

    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer, expected);

    let session = Uuid::new_v4().to_string();
    let mut server = Server::start(
        rig.tj(&rig.project)
            .arg("mcp")
            .env("TZ", "Asia/Kolkata")
            .env("CLAUDECODE", "1")
            .env("CLAUDE_CODE_SESSION_ID", session),
    );
    let (failed, text) = server.call("usage", &json!({}), None);

    assert!(!failed, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected);
}

#[test]
fn a_client_without_a_plan_to_read_says_why_beside_the_other_s() {
    let rig = with_plans();
    let signed_out = json!({"type": "control_response", "response": {
        "subtype": "success",
        "response": {"rate_limits": null},
    }});
    fs::write(rig.path("usage.json"), signed_out.to_string()).unwrap();
    let why = "Claude Code isn't signed in with a plan whose limits it can read";

    let text = printed(&usage(&rig, &[]));
    let answer: Value = serde_json::from_slice(&usage(&rig, &["--json"]).stdout).unwrap();

    assert!(text.contains("codex   every model  1 week"), "{text}");
    assert!(text.ends_with(&format!("\n\nclaude: {why}\n")), "{text}");
    assert_eq!(answer[0], json!({"client": "claude", "error": why}));
    assert_eq!(answer[1]["windows"].as_array().unwrap().len(), 2);
}

#[test]
fn a_client_that_isn_t_installed_says_so_beside_the_other_s() {
    let rig = with_plans();
    fs::remove_file(rig.path("bin/codex")).unwrap();

    let output = rig
        .tj(&rig.project)
        .arg("usage")
        // Nothing else, so that no client of the developer's is found.
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", rig.path("bin").display()),
        )
        .output()
        .unwrap();

    let text = printed(&output);
    assert!(text.contains("claude  Fable"), "{text}");
    let why = "codex: Install the native Codex CLI and put it on PATH";
    assert!(text.contains(why), "{text}");
}
