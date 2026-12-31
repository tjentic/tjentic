//! `tj handoff` while a model is at its usage limit, with stand-in clients that say what their
//! accounts have left.

use std::{fs, os::unix::fs::PermissionsExt as _, process::Output};

use diesel::{RunQueryDsl as _, connection::SimpleConnection as _, sql_types::Text};
use newtype_uuid::TypedUuid;
use serde_json::{Value, json};
use tj::{
    domain::item::handoff::Transfer,
    sqlite::{
        Store,
        handoffs::{Offer, OfferError},
    },
};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXIT, Rig},
    launch::{forge, register, trust_codex},
    sql, state, trust_every_project,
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
    fs::remove_file(state(rig.root.path()).join("trust.json")).unwrap();
}

/// Have Codex's account be offered every model but Astra.
fn no_astra(rig: &Rig) {
    fs::write(rig.path("codex-models"), "sol terra luna").unwrap();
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
    // No yes for the project itself, only for every project.
    fs::remove_file(state(rig.root.path()).join("trust.json")).unwrap();
    trust_every_project(&state(rig.root.path()));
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
        (no_astra, "codex offers no astra"),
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
        // Both clients now require the same consent before the recipient starts.
        rig.trust(&rig.project);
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

    // Claude has no file yet, so it would ask about the folder first, and every Codex model is at
    // the limit.
    let refused = hand_off(TASK);
    assert!(!refused.status.success());
    let why = "claude would first ask whether you trust";
    assert!(said(&refused).contains(why), "{}", said(&refused));

    // Nor can TJ answer where Claude reads its older file.
    fs::create_dir_all(rig.path("claude")).unwrap();
    fs::write(rig.path("claude/.claude.json"), "{}").unwrap();
    let older = rig.path("claude/.config.json");
    fs::write(&older, r#"{"theme": "dark"}"#).unwrap();
    let refused = hand_off(TASK);
    assert!(said(&refused).contains(why), "{}", said(&refused));
    fs::remove_file(older).unwrap();

    // With the newer one alone, TJ gives Claude the user's yes.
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
        assert!(said.contains("nothing was started"), "{said}");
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

#[test]
fn a_fault_in_the_other_client_s_folders_stops_no_handoff() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let markers = [
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_SESSION_ID", sender.as_str()),
        ("CODEX_HOME", "relative"),
    ];
    let asked = [TASK, "--title=Parser", "--lane=L1", "--reason=Critical"];

    let (receipt, _) = opened(&rig, &rig.handoff_as(&markers, &asked));

    assert_eq!(receipt["lane"]["model"], "fable");
}

#[test]
fn claude_says_its_limits_in_the_user_s_environment_and_outside_the_sender_s_session() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let settings = |settings: &Value| {
        fs::create_dir_all(rig.path("claude")).unwrap();
        fs::write(rig.path("claude/settings.json"), settings.to_string()).unwrap();
    };
    settings(&json!({"env": {"TJ_TEST_SETTING": "from the settings"}}));
    let sender = Uuid::new_v4().to_string();
    let markers = [
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_SESSION_ID", sender.as_str()),
        ("GIT_INDEX_FILE", "elsewhere"),
    ];
    let hand_off = |task: &str| {
        let asked = [task, "--title=Parser", "--lane=L1", "--reason=Critical"];
        rig.handoff_as(&markers, &asked)
    };

    opened(&rig, &hand_off(TASK));

    let given = fs::read_to_string(rig.path("usage-env")).unwrap();
    assert_eq!(given, "from the settings|||\n");

    // An API key has no plan whose limits could be read.
    settings(&json!({"apiKeyHelper": "print-key"}));
    let output = hand_off("Review the parser");
    opened(&rig, &output);
    let why = "isn't signed in with a plan";
    assert!(said(&output).contains(why), "{}", said(&output));
}

#[test]
fn an_offer_leaves_its_item_as_it_was_until_a_recipient_takes_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let sender = Uuid::new_v4().to_string();
    let asked = [TASK, "--title=Parser", "--lane=L4", "--reason=Specified"];
    let codex = [("CODEX_THREAD_ID", sender.as_str())];
    let (first, _) = opened(&rig, &hand_off(&rig, &[]));
    let cancel = |receipt: &Value| {
        [
            "--cancel".to_owned(),
            receipt["transfer"].as_str().unwrap().to_owned(),
        ]
    };
    let cancelled = rig.handoff_as(&[], &cancel(&first).each_ref().map(String::as_str));
    assert!(cancelled.status.success(), "{}", said(&cancelled));
    let mut db = sql(&state(rig.root.path()));
    db.batch_execute(
        "INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
            SELECT id,'issue','pr','revision',host,'profile',thread FROM items",
    )
    .unwrap();

    // Codex offers what a Claude session offered before, and takes that back.
    let (second, _) = opened(&rig, &rig.handoff_as(&codex, &asked));
    let cancelled = rig.handoff_as(&codex, &cancel(&second).each_ref().map(String::as_str));

    assert!(cancelled.status.success(), "{}", said(&cancelled));
    let status = rig.status(TASK);
    assert_eq!(status["client"], "claude");
    assert_eq!(status["waits"][0]["state"], "pending", "{status}");
    assert_eq!(status["transfers"][1]["sender"], sender.as_str());
}

#[test]
fn an_item_a_session_took_while_it_was_offered_stays_that_session_s() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let (first, _) = opened(&rig, &hand_off(&rig, &[]));
    let state = state(rig.root.path());
    let mut store = Store::open(&state).unwrap();
    let id = first["transfer"].as_str().unwrap().parse().unwrap();
    let offered = store.handoff(id).unwrap().unwrap();
    store.cancel_transfer(id).unwrap();
    let transfer =
        Transfer::offer(TypedUuid::new_v4(), &offered.item, None, "go", None, None).unwrap();
    let taker = Uuid::new_v4().to_string();
    diesel::sql_query("UPDATE items SET host = 'codex', thread = ?")
        .bind::<Text, _>(&taker)
        .execute(&mut sql(&state))
        .unwrap();

    let refused = store.record_offer(&Offer {
        item: &offered.item,
        new_item: None,
        transfer: &transfer,
        decision: offered.decision.as_ref().map(|decision| (decision, "")),
        title: None,
        prompt: "",
        directory: &rig.project,
        copy_of: None,
    });

    assert!(matches!(refused, Err(OfferError::OwnerChanged(_))));
    let status = rig.status(TASK);
    assert_eq!(status["client"], "codex");
    assert_eq!(status["transfers"].as_array().unwrap().len(), 1);
}

#[test]
fn a_shell_s_retry_starts_from_the_client_it_offered_from() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let transfer = |receipt: &Value| receipt["transfer"].as_str().unwrap().to_owned();
    let (first, _) = opened(&rig, &hand_off(&rig, &[]));
    let cancelled = rig.handoff_as(&[], &["--cancel", &transfer(&first)]);
    assert!(cancelled.status.success(), "{}", said(&cancelled));
    let asked = [TASK, "--title=Parser", "--lane=L1", "--reason=Critical"];
    // A Claude session had the item last, and this one is Codex's.
    let from_codex = [&asked[..], &["--host=codex", "--own-model"]].concat();
    let (second, _) = opened(&rig, &rig.handoff_as(&[], &from_codex));
    let second = transfer(&second);

    for again in [&from_codex[..], &["--retry", &second]] {
        let (receipt, script) = opened(&rig, &rig.handoff_as(&[], again));

        assert_eq!(transfer(&receipt), second);
        assert!(script.contains(" codex --handoff "), "{script}");
        assert_eq!(receipt["lane"]["model"], "astra");
    }
    // It keeps to its own model there.
    codex_at_limit(&rig);
    let refused = rig.handoff_as(&[], &["--retry", &second]);
    assert!(
        said(&refused).contains("nothing was started"),
        "{}",
        said(&refused)
    );
}

#[test]
fn an_item_on_offer_takes_no_pull_request_wait_from_the_session_that_had_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    forge(&rig, "https://github.com/paper/widget/pull/17");
    let sender = Uuid::new_v4().to_string();
    let asked = [TASK, "--title=Parser", "--lane=L4", "--reason=Specified"];
    let offered = rig.handoff_as(&[("CODEX_THREAD_ID", &sender)], &asked);
    let (receipt, _) = opened(&rig, &offered);

    let refused = register(&rig, &sender, TASK);

    assert!(!refused.status.success());
    let why = format!(
        "has an offer waiting, transfer {}",
        receipt["transfer"].as_str().unwrap()
    );
    assert!(said(&refused).contains(&why), "{}", said(&refused));
    assert_eq!(rig.status(TASK)["waits"], json!([]));
}
