//! Judging work before it starts: each way an agent starts work asks first, then acts once on the
//! answer.

mod items;
mod listing;

use std::{
    fs::{self, File},
    path::Path,
    process::{Command, Output},
    thread,
};

use chrono::Utc;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde_json::{Value, json};
use tj::{
    domain::{
        client::Client,
        item::handoff::TabTitle,
        lane::{
            Ladder, Lane, Reason,
            judgement::{Answer, Context, Place},
            ports::Judgements,
        },
    },
    sqlite::Store,
};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXAMPLE, EXIT, Rig, eventually, exists, git, in_kitty},
    mcp::Server,
    settings, state,
};

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// What `output` printed, as JSON.
fn said(output: &Output) -> Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_slice(&output.stdout).unwrap()
}

/// How many tabs the stand-in `kitten` opened since the last look.
fn tabs(rig: &Rig) -> usize {
    let opened = rig.path("kitten-args");
    let found = usize::from(opened.exists());
    let _ = fs::remove_file(opened);
    found
}

const TASK: [&str; 3] = ["Read the parser", "--title", "Parser review"];

/// The Claude session `id`, as `tj` sees it from its agent's shell.
fn session(id: &str) -> [(&str, &str); 2] {
    [("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", id)]
}

/// [`TASK`] handed off by the session `id`, answering `judgement` with `lane`.
fn answer(rig: &Rig, id: &str, task: &[&str], judgement: &str, lane: &str) -> Output {
    let answer = ["--judgement", judgement, "--lane", lane, "--reason", "r"];
    rig.hand_off(&session(id), &[task, &answer].concat())
}

#[test]
fn a_session_s_handoff_asks_first_then_acts_once_on_its_answer() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let (sender, other) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());

    // A lane given before the question doesn't count.
    let early = [&TASK[..], &["--lane", "L1", "--reason", "r"]].concat();
    let asked = said(&rig.hand_off(&session(&sender), &early));

    let judgement = asked["judgement"].as_str().unwrap();
    assert!(
        asked["skill"].as_str().unwrap().contains("L6 for clerical"),
        "{asked}"
    );
    assert!(asked["next"].as_str().unwrap().contains(judgement));
    assert_eq!(tabs(&rig), 0);

    for (who, task, why) in [
        (&other, &TASK[..], "another session asked"),
        (
            &sender,
            &["Read it all", "--title", "Parser review"],
            "repeat that call",
        ),
    ] {
        let refused = answer(&rig, who, task, judgement, "L6");
        assert!(!refused.status.success(), "{why}");
        assert!(stderr(&refused).contains(why), "{}", stderr(&refused));
    }
    let unknown = answer(&rig, &sender, &TASK, &Uuid::new_v4().to_string(), "L6");
    assert!(
        stderr(&unknown).contains("no judgement"),
        "{}",
        stderr(&unknown)
    );
    assert_eq!(tabs(&rig), 0);

    let offered = said(&answer(&rig, &sender, &TASK, judgement, "L6"));

    assert_eq!(offered["lane"]["lane"], "L6");
    assert_eq!(tabs(&rig), 1);
    assert_eq!(
        said(&answer(&rig, &sender, &TASK, judgement, "L6")),
        offered
    );
    let changed = answer(&rig, &sender, &TASK, judgement, "L1");
    assert!(
        stderr(&changed).contains("answered differently"),
        "{}",
        stderr(&changed)
    );
    assert_eq!(tabs(&rig), 0, "the same work got a second tab");
    let status = rig.status(TASK[0]);
    assert_eq!(status["transfers"].as_array().unwrap().len(), 1, "{status}");
}

#[test]
fn work_that_had_a_tab_keeps_its_title_so_the_answer_needs_none() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let asks = |task: &[&str]| {
        let asked = said(&rig.hand_off(&session(&sender), task));
        asked["judgement"].as_str().unwrap().to_owned()
    };
    let first = said(&answer(&rig, &sender, &TASK, &asks(&TASK), "L6"));
    let offer = first["transfer"].as_str().unwrap();
    let cancelled = rig.hand_off(&session(&sender), &["--cancel", offer]);
    assert!(cancelled.status.success(), "{}", stderr(&cancelled));

    let untitled = &TASK[..1];
    let second = said(&answer(&rig, &sender, untitled, &asks(untitled), "L6"));

    assert_eq!(second["title"], first["title"]);
    assert_ne!(second["transfer"], first["transfer"]);
}

#[test]
fn one_answer_given_twice_at_once_makes_one_offer() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let asked = said(&rig.hand_off(&session(&sender), &TASK));
    let judgement = asked["judgement"].as_str().unwrap();

    let offers = thread::scope(|scope| {
        [(); 2]
            .map(|()| scope.spawn(|| said(&answer(&rig, &sender, &TASK, judgement, "L6"))))
            .map(|offer| offer.join().unwrap())
    });

    assert_eq!(offers[0], offers[1]);
    let status = rig.status(TASK[0]);
    assert_eq!(status["transfers"].as_array().unwrap().len(), 1, "{status}");
}

#[test]
fn an_answer_tj_stopped_after_saving_is_acted_on_when_it_is_given_again() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let asked = said(&rig.hand_off(&session(&sender), &TASK));
    let judgement = asked["judgement"].as_str().unwrap();
    // Only what `tj` saves first, as when it was ended right after.
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let id = TypedUuid::from_untyped_uuid(judgement.parse().unwrap());
    let mut found = Judgements::find(&mut store, id).unwrap().unwrap();
    let given = Answer {
        place: Place::Tab {
            title: TabTitle::new(TASK[2]).unwrap(),
            context: Context::Task,
        },
        lane: Lane::L6,
        reason: Reason::new("r").unwrap(),
    };
    let setting = Ladder::default().setting(Lane::L6, Client::Claude).clone();
    let (by, call) = (found.asker(), found.call().clone());
    found
        .answer(by, &call, given, None, &setting, Utc::now())
        .unwrap();
    assert!(Judgements::answer(&mut store, &found).unwrap());
    drop(store);

    for opened in [1, 0] {
        let offered = said(&answer(&rig, &sender, &TASK, judgement, "L6"));
        assert_eq!(offered["lane"]["lane"], "L6");
        assert_eq!(tabs(&rig), opened);
    }
    let status = rig.status(TASK[0]);
    assert_eq!(status["transfers"].as_array().unwrap().len(), 1, "{status}");
}

/// `tj claude` in `folder`, whose agent runs `script` with `$TJ` as this build's `tj`: what
/// that printed.
fn agent(rig: &Rig, folder: &Path, script: &str) -> String {
    let ran = agent_command(rig, folder, script).output().unwrap();
    assert_eq!(ran.status.code(), Some(EXIT), "{}", stderr(&ran));
    fs::read_to_string(rig.path("agent")).unwrap()
}

fn agent_command(rig: &Rig, folder: &Path, script: &str) -> Command {
    let mut command = rig.command(folder, None);
    command
        .env("TJ", env!("CARGO_BIN_EXE_tj"))
        .env("STAND_IN_AGENT", script);
    command
}

/// Commit `.tjentic/config.toml` in `folder` with `text`.
fn configure(folder: &Path, text: &str) {
    fs::create_dir_all(folder.join(".tjentic")).unwrap();
    fs::write(folder.join(".tjentic/config.toml"), text).unwrap();
    git(folder, &["add", "."]);
    git(folder, &["commit", "--quiet", "-m", "Configure"]);
}

#[test]
fn an_agent_judges_by_the_skill_its_main_branch_names_as_its_session_loaded_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let asks = r#""$TJ" lane 'Read the parser'"#;

    let own: Value = serde_json::from_str(&agent(&rig, &rig.project, asks)).unwrap();
    assert!(
        own["skill"].as_str().unwrap().contains("L1 for critical"),
        "{own}"
    );

    configure(&rig.project, "[lanes]\nskill = \"example:guide\"\n");
    // A session's own branch can't change what it is judged by.
    let mine = rig.path("mine");
    let folder = mine.to_str().unwrap();
    git(
        &rig.project,
        &["worktree", "add", "--quiet", "-b", "mine", folder],
    );
    configure(&mine, "[lanes]\nskill = \"example:rules\"\n");
    let named: Value = serde_json::from_str(&agent(&rig, &mine, asks)).unwrap();
    assert_eq!(
        named["skill"].as_str().unwrap().trim(),
        format!("example's guide at {EXAMPLE}.")
    );
}

#[test]
fn a_session_whose_project_names_a_skill_it_lacks_does_not_start() {
    for (setting, why) in [
        ("skill = \"example:missing\"", "example:missing"),
        ("skill = \"acme:guide\"", "holds no plugin acme at a pin"),
        ("skill = \"guide\"", "names no skill"),
        ("skil = \"example:guide\"", "holds only `skill`"),
    ] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        configure(&rig.project, &format!("[lanes]\n{setting}\n"));

        let refused = rig.claude(&rig.project, None);

        assert_eq!(refused.status.code(), Some(1), "{setting}");
        assert!(
            stderr(&refused).contains(why),
            "{setting}: {}",
            stderr(&refused)
        );
        assert!(!rig.path("args").exists(), "{setting}: Claude started");
    }
}

#[test]
fn work_judged_with_lane_opens_a_tab_on_that_lane_for_the_conversation_open_now() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let now = Uuid::new_v4();
    // As after `/clear`: Claude's record names another conversation than the shell's variable.
    let record = json!({"pid": 0, "sessionId": now, "startedAt": 32_503_680_000_000_u64});
    let script = format!(
        r#"
        mkdir -p "$CLAUDE_CONFIG_DIR/sessions"
        printf '%s' '{record}' | sed "s/\"pid\":0/\"pid\":$CLIENT/" > "$CLAUDE_CONFIG_DIR/sessions/$CLIENT.json"
        asked="$("$TJ" lane 'Read the parser')"
        judgement="$(printf '%s' "$asked" | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
        "$TJ" lane --judgement "$judgement" --place tab --lane L6 --reason 'an inventory' --tab-title 'Parser review'
        "#
    );
    rig.kitten();

    let mut command = agent_command(&rig, &rig.project, &script);
    in_kitty(&mut command);
    let ran = command.output().unwrap();

    assert_eq!(ran.status.code(), Some(EXIT), "{}", stderr(&ran));
    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert!(
        told.contains("Opened \"Parser review\" on L6 · Sonnet, low."),
        "{told}"
    );
    assert_eq!(tabs(&rig), 1);
    let status = rig.status("Read the parser");
    assert_eq!(
        status["transfers"][0]["sender"],
        now.to_string(),
        "{status}"
    );
    assert_eq!(status["transfers"][0]["reason"], "an inventory");
}

/// The user's own terminal command, which is the terminal itself, opened by the tool server that
/// runs for as long as the client does.
#[test]
fn a_tab_opened_by_a_session_s_tool_outlives_that_session() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let path = rig.path_with(
        &["my-terminal"],
        "#!/bin/sh\necho \"$$\" > \"$(dirname \"$0\")/../terminal\"\nexec sleep 600\n",
    );
    let config = settings(rig.root.path());
    fs::create_dir_all(&config).unwrap();
    let command = "[terminal]\ncommand = [\"my-terminal\", \"{command}\"]\n";
    fs::write(config.join("config.toml"), command).unwrap();
    let serves = r#"
        mkfifo "$out/asks" "$out/answers"
        "$TJ" mcp < "$out/asks" > "$out/answers" &
        : > "$out/serving"
        until [ -e "$out/closed" ]; do sleep 0.1; done
    "#;
    let mut session = agent_command(&rig, &rig.project, serves)
        .env("PATH", path)
        .spawn()
        .unwrap();
    eventually("the session never started", || rig.path("serving").exists());
    let asks = File::options().write(true).open(rig.path("asks")).unwrap();
    let mut server = Server::over(asks, File::open(rig.path("answers")).unwrap());
    let mut lane = |arguments: Value| {
        let (failed, said) = server.call("lane", &arguments, None);
        assert!(!failed, "{said}");
        said
    };

    let asked: Value = serde_json::from_str(&lane(json!({"work": "Read the parser"}))).unwrap();
    let opened = lane(json!({
        "judgement": asked["judgement"],
        "place": "tab",
        "lane": "L6",
        "reason": "an inventory",
        "tab_title": "Parser review",
    }));
    assert!(opened.contains("Opened \"Parser review\""), "{opened}");
    let read = || fs::read_to_string(rig.path("terminal")).unwrap_or_default();
    eventually("the terminal never started", || !read().is_empty());

    fs::write(rig.path("closed"), "").unwrap();
    assert_eq!(session.wait().unwrap().code(), Some(EXIT));
    assert!(
        exists(read().trim()),
        "the terminal closed with the session"
    );
}
