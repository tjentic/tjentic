//! Copies of a conversation, made for one task: in a tab of their own, or as a subagent.

use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXIT, Rig, after},
    restarts::Open,
};

const ITEM: &str = "https://github.com/acme/widgets/issues/12";

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The Claude session `id`, as `tj` sees it from its agent's shell.
fn session(id: &str) -> [(&str, &str); 2] {
    [("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", id)]
}

/// Save a conversation as Claude does: in `folder`, on Opus at high effort, accepting edits.
pub(super) fn saved(rig: &Rig, folder: &Path) -> String {
    let id = Uuid::new_v4().to_string();
    let path = rig.path(&format!("claude/projects/saved/{id}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let entries = [
        json!({"type": "user", "sessionId": id, "cwd": folder, "permissionMode": "acceptEdits",
            "message": {"content": "hi"}}),
        json!({"type": "assistant", "sessionId": id, "effort": "high",
            "message": {"model": "claude-opus-5-6", "content": []}}),
    ];
    fs::write(path, entries.map(|entry| format!("{entry}\n")).concat()).unwrap();
    id
}

/// The transfer of the tab opened last.
fn transfer(rig: &Rig) -> String {
    let tab = fs::read_to_string(rig.path("kitten-args")).unwrap();
    let script = fs::read_to_string(tab.lines().last().unwrap()).unwrap();
    let (_, id) = script.split_once("--handoff ").unwrap();
    id.split_whitespace().next().unwrap().to_owned()
}

/// Run the tab opened last, whose agent runs `script`: the ID of its conversation.
pub(super) fn open(rig: &Rig, script: &str) -> String {
    fs::create_dir_all(rig.path("home")).unwrap();
    let ran = rig
        .command(&rig.path("home"), None)
        .args(["--handoff", &transfer(rig)])
        .env("TJ", env!("CARGO_BIN_EXE_tj"))
        .env("STAND_IN_AGENT", script)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(EXIT), "{}", stderr(&ran));
    after(&rig.arguments(), "--session-id").to_owned()
}

/// The first message in `arguments`, which holds one line of it to an argument.
fn message(arguments: &[String]) -> String {
    let start = arguments.iter().position(|argument| argument == "--");
    arguments[start.unwrap() + 1..].join("\n")
}

const FORK: [&str; 4] = ["fork", "Read the parser", "--title", "Parser review"];

#[test]
fn an_agent_s_fork_asks_first_then_opens_a_copy_of_its_conversation_in_a_tab() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let original = saved(&rig, &rig.project);
    let markers = session(&original);

    let asked = stdout(&rig.tj_in_kitty(&markers, &FORK));

    let asked: Value = serde_json::from_str(&asked).unwrap();
    let judgement = asked["judgement"].as_str().unwrap();
    assert!(asked["skill"].as_str().unwrap().contains("L6 for clerical"));
    assert!(!rig.path("kitten-args").exists(), "it opened before asking");

    let answer = [
        "--judgement",
        judgement,
        "--lane",
        "L6",
        "--reason",
        "an inventory",
    ];
    let elsewhere = rig.hand_off(&markers, &[&FORK[1..], &answer].concat());
    assert!(
        stderr(&elsewhere).contains("`tj fork`"),
        "{}",
        stderr(&elsewhere)
    );
    let told = stdout(&rig.tj_in_kitty(&markers, &[&FORK[..], &answer].concat()));
    assert_eq!(
        told,
        "Opened \"Parser review\" on L6 · Sonnet, low, as a copy of this conversation. It may do \
         without asking what this one may: acceptEdits.\n"
    );

    let copy = open(&rig, "");

    let arguments = rig.arguments();
    assert_ne!(copy, original);
    assert_eq!(after(&arguments, "--resume"), original);
    assert!(arguments.contains(&"--fork-session".to_owned()));
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(after(&arguments, "--effort"), "low");
    assert!(
        arguments.contains(&"--permission-mode=acceptEdits".to_owned()),
        "{arguments:#?}"
    );
    let first = message(&arguments);
    assert!(
        first.starts_with("You are a copy of another conversation"),
        "{first}"
    );
    assert!(first.contains("only in a worktree of your own"), "{first}");
    assert!(first.contains("Assignment:\nRead the parser"), "{first}");
    assert_eq!(rig.status("Read the parser")["owner"], copy.as_str());
}

#[test]
fn a_copy_never_takes_an_item_of_a_conversation_it_descends_from() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let original = saved(&rig, &rig.project);
    let handle = format!("claude:{original}");
    let own = ["sessions", "link", "--item", ITEM, "--session"];
    stdout(&rig.tj_in_kitty(&[], &[&own[..], &[&handle]].concat()));
    let takes = format!(
        r#"
        "$TJ" sessions link --item {ITEM} --session "claude:$CLAUDE_CODE_SESSION_ID"
        "$TJ" register --item widgets-12 --issue {ITEM}
        "#
    );

    let mut from = original.clone();
    for copy in ["the copy", "a copy of the copy"] {
        let fork = ["fork", copy, "--title", "Reading it", "--from", &from];
        stdout(&rig.tj_in_kitty(&[], &fork));

        from = open(&rig, &takes);

        let told = fs::read_to_string(rig.path("agent")).unwrap();
        let refused = format!("session {original} owns github:github.com/acme/widgets:12");
        assert_eq!(told.matches(&refused).count(), 2, "{copy}: {told}");
    }

    // The user may still give it the item.
    let copy = format!("claude:{from}");
    stdout(&rig.tj_in_kitty(&[], &[&own[..], &[&copy]].concat()));
}

#[test]
fn a_copy_that_is_a_subagent_does_its_task_with_its_original_s_history_and_permissions() {
    for ask in [
        r"lane 'Read the parser' / lane --place agents:l6 --fork",
        r"fork 'Read the parser' --subagent / fork 'Read the parser' --subagent --lane L6",
    ] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        let (first, second) = ask.split_once(" / ").unwrap();
        let script = format!(
            r#"
            [ -e "$out/asked" ] && exit
            : > "$out/asked"
            printf '{{"type":"user","sessionId":"%s","permissionMode":"acceptEdits","message":{{"content":"go"}}}}\n' \
                "$CLAUDE_CODE_SESSION_ID" >> "$(ls "$CLAUDE_CONFIG_DIR"/projects/*/"$CLAUDE_CODE_SESSION_ID.jsonl")"
            judgement="$("$TJ" {first} | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
            "$TJ" {second} --judgement "$judgement" --reason 'an inventory'
            "#
        );
        let answers = r#"printf '{"subtype":"success","is_error":false,"result":"3 parts","permission_denials":[]}\n'"#;
        let session = Open::with_subagent(&rig, &script, answers);

        let told = fs::read_to_string(rig.path("agent")).unwrap();

        assert!(
            told.contains("Started agents:l6 on Sonnet, low, as a copy of this conversation"),
            "{told}"
        );
        super::claude::eventually("the copy never started", || {
            rig.path("subagent-instructions").exists()
        });
        let arguments = fs::read_to_string(rig.path("subagent-args")).unwrap();
        let arguments: Vec<String> = arguments.lines().map(str::to_owned).collect();
        assert_eq!(after(&arguments, "--resume"), session.id);
        assert_ne!(after(&arguments, "--session-id"), session.id);
        assert!(arguments.contains(&"--fork-session".to_owned()));
        assert!(
            arguments.contains(&"--permission-mode=acceptEdits".to_owned()),
            "{arguments:#?}"
        );
        let first = message(&arguments);
        assert!(first.starts_with("You are a copy"), "{first}");
        assert!(
            first.contains("report back when the task is done"),
            "{first}"
        );
        assert!(first.ends_with("\n\nRead the parser"), "{first}");
        session.end();
    }
}

#[test]
fn a_person_copies_the_session_they_name_onto_its_own_model_in_its_own_folder() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let folder = rig.project.join("src");
    fs::create_dir_all(&folder).unwrap();
    let original = saved(&rig, &folder);
    // A shell offered the same task from Codex first, which doesn't make the copy Codex's.
    rig.with_codex();
    let asked = [&FORK[1..], &["--lane=L4", "--reason=Specified"]].concat();
    let offered = rig.handoff_as(&[], &[&asked[..], &["--host=codex"]].concat());
    let receipt: Value = serde_json::from_str(&stdout(&offered)).unwrap();
    let offer = receipt["transfer"].as_str().unwrap();
    stdout(&rig.handoff_as(&[], &["--cancel", offer]));

    // A person may be anywhere, such as in no project at all.
    let elsewhere = rig.path("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let told = stdout(&rig.tj_from(
        &elsewhere,
        &[],
        &[&FORK[..], &["--from", &original]].concat(),
    ));

    assert!(
        told.ends_with(&format!(
            "It may do without asking what session {original} may: acceptEdits.\n"
        )),
        "{told}"
    );
    open(&rig, "");
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--resume"), original);
    assert_eq!(after(&arguments, "--model"), "opus");
    assert_eq!(after(&arguments, "--effort"), "high");
    assert_eq!(
        fs::canonicalize(fs::read_to_string(rig.path("cwd")).unwrap().trim()).unwrap(),
        fs::canonicalize(&folder).unwrap()
    );

    let laned = [
        "fork",
        "Read the lexer",
        "--title",
        "Lexer review",
        "--from",
        &original,
        "--lane",
        "L5",
    ];
    stdout(&rig.tj_in_kitty(&[], &laned));
    open(&rig, "");
    assert_eq!(after(&rig.arguments(), "--model"), "sonnet");
}

#[test]
fn a_fork_that_copies_the_wrong_conversation_or_has_nobody_to_report_to_is_refused() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let original = saved(&rig, &rig.project);
    let other = saved(&rig, &rig.project);
    let own = session(&original);
    let handle = format!("claude:{original}");
    let link = ["sessions", "link", "--item", ITEM, "--session", &handle];
    stdout(&rig.tj_in_kitty(&[], &link));
    let subagent = ["fork", "Read the parser", "--subagent"];
    let owned = ["fork", ITEM, "--next", "fix it", "--title", "Parser review"];

    for (markers, arguments, why) in [
        (
            &own[..],
            [&FORK[..], &["--from", &other]].concat(),
            "copies only its own conversation",
        ),
        (&own[..], owned.to_vec(), "this session owns"),
        (
            &own[..],
            subagent.to_vec(),
            "TJ didn't open this session's tab",
        ),
        (
            &[],
            [&subagent[..], &["--from", &original]].concat(),
            "only a session's agent can start one",
        ),
        (&[], FORK.to_vec(), "--from"),
    ] {
        let refused = rig.tj_in_kitty(markers, &arguments);

        assert!(!refused.status.success(), "{why}");
        assert!(
            stderr(&refused).contains(why),
            "{why}: {}",
            stderr(&refused)
        );
        assert!(!rig.path("kitten-args").exists(), "{why}: a tab opened");
    }
}
