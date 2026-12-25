//! `tj handoff` while a model is at its usage limit, with stand-in clients that say what their
//! accounts have left.

use std::{fs, os::unix::fs::PermissionsExt as _, process::Output};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXIT, Rig},
    launch::trust_codex,
};

const TASK: &str = "Design the parser";

/// Have Claude's account be at the limit of each model `stopped` names, until 30 December.
pub(super) fn claude_at_limit(rig: &Rig, stopped: &[&str]) {
    let limits: Vec<Value> = stopped
        .iter()
        .map(|model| {
            json!({
                "percent": 100,
                "resets_at": "2026-12-30T12:00:00+00:00",
                "scope": {"model": {"display_name": model}},
            })
        })
        .collect();
    let answer = json!({"type": "control_response", "response": {
        "subtype": "success",
        "response": {"rate_limits": {"limits": limits, "extra_usage": {"is_enabled": false}}},
    }});
    fs::write(rig.path("usage.json"), format!("{answer}\n")).unwrap();
}

/// Have Codex's account be at the limit of every model.
fn codex_at_limit(rig: &Rig) {
    let limit = json!({"rateLimits": {"primary": {"usedPercent": 100}}});
    fs::write(rig.path("codex-usage.json"), limit.to_string()).unwrap();
}

/// Have `codex` fail, as one that can't be used does.
fn broken_codex(rig: &Rig) {
    let codex = rig.path("bin/codex");
    // Removed first, since tests share a stand-in's file.
    fs::remove_file(&codex).unwrap();
    fs::write(&codex, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Have Codex know no folder, so that it would ask about the project's first.
fn untrusted_codex(rig: &Rig) {
    fs::remove_file(rig.path("codex/config.toml")).unwrap();
}

/// Hand off [`TASK`] on L1 from a new Claude session, with `more` arguments.
fn hand_off(rig: &Rig, more: &[&str]) -> Output {
    let task = [TASK, "--title", "Parser design", "--lane", "L1"];
    let reason = ["--reason", "Critical design"];
    rig.handoff(
        &Uuid::new_v4().to_string(),
        &[&task[..], &reason, more].concat(),
    )
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// What an offer that opened a tab reported, and the command its tab runs.
fn opened(rig: &Rig, output: &Output) -> (Value, String) {
    assert!(output.status.success(), "{}", said(output));
    let receipt = serde_json::from_slice(&output.stdout).unwrap();
    let tab = fs::read_to_string(rig.path("kitten-args")).unwrap();
    let script = fs::read_to_string(tab.lines().last().unwrap()).unwrap();
    (receipt, script)
}

#[test]
fn a_tab_opens_on_the_other_client_while_the_lane_s_model_is_at_its_limit() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    trust_codex(&rig);
    claude_at_limit(&rig, &["Fable"]);

    let output = hand_off(&rig, &[]);

    let (receipt, script) = opened(&rig, &output);
    let transfer = receipt["transfer"].as_str().unwrap();
    let run = format!(" codex --handoff {transfer}\n");
    assert!(script.contains(&run), "{script}");
    assert_eq!(receipt["lane"]["lane"], "L1");
    assert_eq!(receipt["lane"]["client"], "codex");
    assert_eq!(receipt["lane"]["model"], "astra");
    let notice = "opening on codex astra (L1), because claude fable is at its limit until 30 Dec";
    assert!(said(&output).contains(notice), "{}", said(&output));

    // The tab runs this.
    let recipient = rig
        .codex_command(&rig.project)
        .args(["--handoff", transfer])
        .output()
        .unwrap();

    assert!(recipient.status.success(), "{}", said(&recipient));
    let arguments = rig.codex_arguments().join("\n");
    assert!(arguments.contains("gpt-6.1-astra"), "{arguments}");
    assert!(arguments.contains(TASK), "{arguments}");
    let told = "TJ opened this on codex astra (L1), because claude fable is at its limit";
    assert!(arguments.contains(told), "{arguments}");
    assert_eq!(rig.status(TASK)["transfers"][0]["model"], "astra");
}

#[test]
fn a_tab_opens_on_the_next_lane_down_when_the_other_client_has_no_room() {
    for (codex, why) in [
        (codex_at_limit as fn(&Rig), "codex astra is at its limit"),
        (broken_codex, "codex can't be used now"),
        (untrusted_codex, "codex can't be used now"),
    ] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        rig.with_codex();
        trust_codex(&rig);
        claude_at_limit(&rig, &["Fable"]);
        codex(&rig);

        let output = hand_off(&rig, &[]);

        let (receipt, script) = opened(&rig, &output);
        assert!(script.contains(" claude --handoff "), "{script}");
        assert_eq!(receipt["lane"]["model"], "opus");
        let transfer = receipt["transfer"].as_str().unwrap();
        rig.command(&rig.project, None)
            .args(["--handoff", transfer])
            .output()
            .unwrap();
        for text in [said(&output), rig.arguments().join("\n")] {
            assert!(text.contains("claude opus (L2), because"), "{text}");
            assert!(text.contains(why), "{text}");
        }
    }
}

#[test]
fn a_codex_session_s_tab_opens_on_claude_while_its_model_is_at_its_limit() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    codex_at_limit(&rig);
    let hand_off = |task: &str| {
        let sender = Uuid::new_v4().to_string();
        let asked = [task, "--title=Parser", "--lane=L1", "--reason=Critical"];
        rig.handoff_as(&[("CODEX_THREAD_ID", &sender)], &asked)
    };

    // Claude would ask about the folder first, and every Codex model is at the limit.
    let refused = hand_off(TASK);
    assert!(!refused.status.success());
    let why = "claude would first ask whether you trust";
    assert!(said(&refused).contains(why), "{}", said(&refused));

    let trusted = fs::canonicalize(&rig.project).unwrap();
    let record = json!({"projects": {trusted.to_str().unwrap(): {"hasTrustDialogAccepted": true}}});
    fs::create_dir_all(rig.path("claude")).unwrap();
    fs::write(rig.path("claude/.claude.json"), record.to_string()).unwrap();
    let (receipt, script) = opened(&rig, &hand_off(TASK));

    assert!(script.contains(" claude --handoff "), "{script}");
    assert_eq!(receipt["lane"]["model"], "fable");
    let recipient = rig
        .command(&rig.project, None)
        .args(["--handoff", receipt["transfer"].as_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(recipient.status.code(), Some(EXIT), "{}", said(&recipient));
    let status = rig.status(TASK);
    assert_eq!(status["transfers"][0]["state"], "accepted");
    assert_eq!(status["client"], "claude");
}

#[test]
fn a_retry_opens_the_lane_s_own_model_once_its_limit_resets() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    trust_codex(&rig);
    let sender = Uuid::new_v4().to_string();
    let task = [TASK, "--title", "Parser design", "--lane", "L1"];
    let asked = [&task[..], &["--reason", "Critical design"]].concat();
    claude_at_limit(&rig, &["Fable"]);
    let (receipt, _) = opened(&rig, &rig.handoff(&sender, &asked));
    assert_eq!(receipt["lane"]["model"], "astra");
    let transfer = receipt["transfer"].as_str().unwrap();
    claude_at_limit(&rig, &[]);

    let output = rig.handoff(&sender, &["--retry", transfer]);

    let (receipt, script) = opened(&rig, &output);
    assert!(script.contains(" claude --handoff "), "{script}");
    assert_eq!(receipt["lane"]["model"], "fable");
    assert_eq!(rig.status(TASK)["transfers"][0]["model"], "fable");
}

#[test]
fn work_that_keeps_its_own_model_waits_for_it_also_on_a_retry() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    trust_codex(&rig);
    let refused = |output: &Output| {
        assert!(!output.status.success());
        let said = said(output);
        assert!(said.contains("no tab was opened"), "{said}");
        assert!(
            said.contains("claude fable is at its limit until 30 Dec"),
            "{said}"
        );
    };
    claude_at_limit(&rig, &["Fable"]);

    refused(&hand_off(&rig, &["--own-model"]));

    assert!(!rig.path("kitten-args").exists(), "a tab was opened");
    claude_at_limit(&rig, &[]);
    // Offered again under the same name, so nothing of the refused one was recorded.
    let sender = Uuid::new_v4().to_string();
    let task = [TASK, "--title", "Parser design", "--lane", "L1"];
    let asked = [&task[..], &["--reason", "Critical design", "--own-model"]].concat();
    let (receipt, _) = opened(&rig, &rig.handoff(&sender, &asked));
    assert_eq!(receipt["lane"]["model"], "fable");
    claude_at_limit(&rig, &["Fable"]);
    refused(&rig.handoff(&sender, &["--retry", receipt["transfer"].as_str().unwrap()]));
}

#[test]
fn a_client_that_can_t_say_its_limits_is_used_as_usual() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    fs::remove_file(rig.path("usage.json")).unwrap();

    let output = hand_off(&rig, &[]);

    let (receipt, _) = opened(&rig, &output);
    assert_eq!(receipt["lane"]["model"], "fable");
    let why = "claude can't say which of its models are at a limit";
    assert!(said(&output).contains(why), "{}", said(&output));
}
