//! Subagents: a task another agent does without a screen, for the tab whose agent asked for it.

use std::{fs, process::Command, thread, time::Duration};

use diesel::connection::SimpleConnection as _;
use serde_json::json;
use tj::{domain::session::Handle, sqlite::Store};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXAMPLE, Rig, after, eventually, exists},
    limits::claude_at_limit,
    mcp::Server,
    restarts::Open,
    scratch, sql, state,
};

/// Starts a subagent on L6, once, whose judgement it answers twice, from a session that Claude
/// recorded in `acceptEdits`.
pub(super) const ASKS: &str = r#"
    [ -e "$out/asked" ] && exit
    : > "$out/asked"
    printf '{"type":"user","sessionId":"%s","permissionMode":"acceptEdits","message":{"content":"go"}}\n' \
        "$CLAUDE_CODE_SESSION_ID" >> "$(ls "$CLAUDE_CONFIG_DIR"/projects/*/"$CLAUDE_CODE_SESSION_ID.jsonl")"
    judgement="$("$TJ" lane 'Read the parser' | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
    "$TJ" lane --judgement "$judgement" --place agents:l6 --lane L1 --reason 'an inventory'
    "$TJ" lane --judgement "$judgement" --place agents:l6 --reason 'an inventory'
    "$TJ" lane --judgement "$judgement" --place agents:l6 --reason 'an inventory'
"#;

/// Answers as Claude prints a run's result.
const ANSWERS: &str = r#"
    printf '{"subtype":"success","is_error":false,"result":"It has 3 parts.","permission_denials":[{"tool_name":"Bash","tool_input":{"command":"touch b"}}]}\n'
"#;

/// Works until the file `go` is there, then answers.
pub(super) fn working() -> String {
    format!(
        r#"echo "$$" > "$out/subagent-pid"; while [ ! -e "$out/go" ]; do sleep 0.1; done; {ANSWERS}"#
    )
}

/// The subagent the agent of `rig`'s tab started.
fn started(rig: &Rig) -> String {
    let told = fs::read_to_string(rig.path("agent")).unwrap();
    let (_, rest) = told
        .split_once("subagent ")
        .unwrap_or_else(|| panic!("{told}"));
    let (id, _) = rest.split_once('.').unwrap();
    id.parse::<Uuid>().unwrap_or_else(|_| panic!("{told}"));
    id.to_owned()
}

/// The tool server of the conversation `caller`.
fn server(rig: &Rig, caller: &str) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut command, rig.root.path());
    command
        .arg("mcp")
        .current_dir(&rig.project)
        .env("HOME", rig.path("home"))
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", caller);
    Server::start(&mut command)
}

/// What `tool` answers the conversation `caller` about `agent`.
fn call(rig: &Rig, caller: &str, tool: &str, agent: &str) -> (bool, String) {
    let mut arguments = json!({ "agent": agent });
    if tool == "wait" {
        arguments["seconds"] = json!(30);
    }
    server(rig, caller).call(tool, &arguments, None)
}

/// The process of the subagent's client, once it works.
pub(super) fn worker(rig: &Rig) -> String {
    let pid = rig.path("subagent-pid");
    let read = || fs::read_to_string(&pid).unwrap_or_default();
    eventually("the subagent never started", || !read().trim().is_empty());
    read().trim().to_owned()
}

#[test]
fn a_subagent_does_its_task_on_its_lane_with_its_session_s_permissions_and_wait_reads_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_subagent(&rig, ASKS, ANSWERS);
    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert!(told.contains("`agents:l6` is on L6"), "{told}");
    assert_eq!(
        told.matches("Started agents:l6 on Sonnet, low").count(),
        2,
        "{told}"
    );
    let agent = started(&rig);
    assert_eq!(told.matches(&agent).count(), 2, "{told}");

    let (failed, said) = call(&rig, &session.id, "wait", &agent);

    assert!(!failed, "{said}");
    assert_eq!(
        said,
        "It has 3 parts.\n\nThese calls of the subagent needed the user's yes, so they were \
         refused:\n- Bash: touch b"
    );
    let arguments = fs::read_to_string(rig.path("subagent-args")).unwrap();
    let arguments: Vec<String> = arguments.lines().map(str::to_owned).collect();
    assert_eq!(after(&arguments, "--output-format"), "json");
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(after(&arguments, "--effort"), "low");
    assert!(
        arguments.contains(&"--permission-mode=acceptEdits".to_owned()),
        "{arguments:#?}"
    );
    assert_eq!(arguments.last().unwrap(), "Read the parser");
    let instructions = fs::read_to_string(rig.path("subagent-instructions")).unwrap();
    assert!(
        instructions.starts_with("You are a subagent"),
        "{instructions}"
    );
    let rule = format!("example's rule at {EXAMPLE}.");
    assert!(instructions.contains(&rule), "{instructions}");

    let stranger = Uuid::new_v4().to_string();
    for tool in ["wait", "stop"] {
        let (failed, said) = call(&rig, &stranger, tool, &agent);
        assert!(failed && said.contains("has no subagent"), "{said}");
    }
    session.end();
}

#[test]
fn an_answer_repeated_after_its_subagent_ended_starts_nothing_and_says_where_its_result_is() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let repeats = r#"
        judgement="$("$TJ" lane 'Read the parser' | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
        answer() { "$TJ" lane --judgement "$judgement" --place agents:l6 --reason 'an inventory'; }
        answer
        for _ in $(seq 100); do
            answer > "$out/again"
            grep -q 'did this before' "$out/again" && exit
            sleep 0.1
        done
    "#;
    let session = Open::with_subagent(&rig, repeats, ANSWERS);

    let again = fs::read_to_string(rig.path("again")).unwrap();

    let agent = started(&rig);
    assert!(
        again.contains("did this before") && again.contains(&agent),
        "{again}"
    );
    let (failed, said) = call(&rig, &session.id, "wait", &agent);
    assert!(!failed && said.contains("3 parts"), "{said}");
    session.end();
}

#[test]
fn a_session_hears_of_a_subagent_that_ended_while_nothing_waited() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_subagent(&rig, ASKS, "echo 'no usage left' >&2; exit 1");
    let agent = started(&rig);

    let watch = ["watch", "--once", "--host", "claude", "--thread"];
    let heard = session
        .tj(&[&watch[..], &[session.id.as_str()]].concat())
        .output()
        .unwrap();

    let heard = String::from_utf8_lossy(&heard.stdout).into_owned();
    assert!(
        heard.contains(&format!("Subagent {agent} failed")),
        "{heard}"
    );
    let (failed, why) = call(&rig, &session.id, "wait", &agent);
    assert!(failed && why.contains("no usage left"), "{why}");
    session.end();
}

#[test]
fn a_wait_ends_unread_once_it_is_cancelled_or_its_session_closes() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_subagent(&rig, ASKS, &working());
    let agent = started(&rig);
    worker(&rig);
    let mut server = server(&rig, &session.id);
    let wait = json!({ "agent": agent, "seconds": 600 });

    let call = server.begin("wait", &wait);
    eventually("the wait never started", || server.is_answering());
    server.cancel(call);
    eventually("the cancelled wait went on", || !server.is_answering());

    server.begin("wait", &wait);
    eventually("the wait never started", || server.is_answering());
    server.close();
    eventually("the server outlived its session", || !server.is_running());

    fs::write(rig.path("go"), "").unwrap();
    let watch = ["watch", "--once", "--host", "claude", "--thread"];
    let heard = session
        .tj(&[&watch[..], &[session.id.as_str()]].concat())
        .output()
        .unwrap();
    let heard = String::from_utf8_lossy(&heard.stdout);
    assert!(heard.contains(&format!("Subagent {agent} ")), "{heard}");
    session.end();
}

#[test]
fn what_a_subagent_said_outlasts_a_store_that_another_process_holds() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_subagent(&rig, ASKS, &working());
    let agent = started(&rig);
    let client = worker(&rig);
    let mut held = sql(&state(rig.root.path()));
    held.batch_execute("PRAGMA busy_timeout=20000; BEGIN IMMEDIATE")
        .unwrap();
    fs::write(rig.path("go"), "").unwrap();
    eventually("its client still works", || !exists(&client));

    // Longer than one write waits.
    thread::sleep(Duration::from_secs(12));
    held.batch_execute("COMMIT").unwrap();

    let (failed, said) = call(&rig, &session.id, "wait", &agent);
    assert!(!failed && said.contains("3 parts"), "{said}");
    session.end();
}

#[test]
fn a_subagent_starts_no_work_and_restarts_nothing() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let tries = format!(
        r#"
        {{ "$TJ" lane 'Read the lexer'; "$TJ" handoff 'Read the lexer' --title Lexer
           "$TJ" restart; }} > "$out/tried" 2>&1
        {ANSWERS}
        "#
    );
    let session = Open::with_subagent(&rig, ASKS, &tries);

    call(&rig, &session.id, "wait", &started(&rig));

    let tried = fs::read_to_string(rig.path("tried")).unwrap();
    assert_eq!(
        tried.matches("a subagent starts no other work").count(),
        2,
        "{tried}"
    );
    assert!(tried.contains("a subagent can't be restarted"), "{tried}");
    session.end();
}

#[test]
fn a_subagent_works_on_through_its_session_s_restart() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_subagent(&rig, ASKS, &working());
    let agent = started(&rig);
    let worker = worker(&rig);
    session.ran("claude-opus-5-6", "high", "default");
    session.is("idle");

    let restarted = session.tj(&["restart", &session.id]).output().unwrap();

    assert!(restarted.status.success());
    eventually("the session never restarted", || session.restarted());
    assert!(exists(&worker), "the restart ended its subagent");
    fs::write(rig.path("go"), "").unwrap();
    let (failed, said) = call(&rig, &session.id, "wait", &agent);
    assert!(!failed && said.contains("3 parts"), "{said}");
    session.end();
}

#[test]
fn a_subagent_ends_when_it_is_stopped_or_its_tab_closes_or_is_killed() {
    for how in ["stop", "close", "kill"] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        let mut session = Open::with_subagent(&rig, ASKS, &working());
        let agent = started(&rig);
        let worker = worker(&rig);
        let id = session.id.clone();

        match how {
            "stop" => {
                let (failed, said) = call(&rig, &id, "stop", &agent);
                assert!(!failed, "{said}");
                eventually("its client still works", || !exists(&worker));
                // Longer than its tab takes to see that it ended.
                thread::sleep(Duration::from_secs(3));
                session.end();
            }
            "close" => session.end(),
            _ => {
                session.tab.kill().unwrap();
                session.tab.wait().unwrap();
            }
        }

        eventually("its client still works", || !exists(&worker));
        // The conversation that asked can still ask, wherever it is open again.
        let (failed, said) = call(&rig, &id, "wait", &agent);
        assert!(failed && said.contains("was stopped"), "{how}: {said}");
        let asker = Handle::parse(&format!("claude:{id}")).unwrap();
        let mut store = Store::open(&state(rig.root.path())).unwrap();
        assert!(
            store.pending_messages(asker).unwrap().is_empty(),
            "{how}: the end you asked for is no news"
        );
    }
}

#[test]
fn a_crashed_subagent_with_nobody_left_to_record_it_is_read_by_its_last_words() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let mut session = Open::with_subagent(&rig, ASKS, &working());
    let agent = started(&rig);
    worker(&rig);
    let own = Command::new("pgrep")
        .args(["-f", &format!("subagent {agent}")])
        .output()
        .unwrap();
    let own = String::from_utf8(own.stdout).unwrap();
    let signal = |name: &str| {
        for process in own.split_whitespace() {
            Command::new("kill").args([name, process]).status().unwrap();
        }
    };

    signal("-STOP");
    session.tab.kill().unwrap();
    session.tab.wait().unwrap();
    signal("-KILL");
    let printed = state(rig.root.path()).join(format!("subagents/{agent}.log"));
    fs::write(&printed, "thread 'main' panicked\n").unwrap();

    let (failed, said) = call(&rig, &session.id, "wait", &agent);

    assert!(failed && said.contains("'main' panicked"), "{said}");
    assert!(!printed.exists());
    // Ends its client, which nothing looks after now.
    fs::write(rig.path("go"), "").unwrap();
}

#[test]
fn work_judged_onto_a_lane_whose_model_is_at_its_limit_gets_the_next_model() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    claude_at_limit(&rig, &["Fable"]);
    let judged = r#"
        [ -e "$out/asked" ] && exit
        : > "$out/asked"
        judged() {
            judgement="$("$TJ" lane "$1" | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
            shift
            "$TJ" lane --judgement "$judgement" --lane L1 --reason 'Critical design' --place "$@"
        }
        judged 'Design the checker' tab --tab-title Checker 2> /dev/null
        judged 'Design the parser' agents:l1
        judged 'Design the lexer' here
    "#;
    let session = Open::with_subagent(&rig, judged, ANSWERS);

    let told = fs::read_to_string(rig.path("agent")).unwrap();

    assert!(told.contains("Started agents:l1 on Opus, xhigh"), "{told}");
    assert!(
        told.contains("this conversation restarts on L1 · Opus, xhigh"),
        "{told}"
    );
    let why = "claude opus (L2), because claude fable is at its limit until 30 Dec";
    for (how, times) in [("TJ chose", 2), ("opening on", 1)] {
        let said = told.matches(&format!("{how} {why}")).count();
        assert_eq!(said, times, "{told}");
    }
    call(&rig, &session.id, "wait", &started(&rig));
    let arguments = fs::read_to_string(rig.path("subagent-args")).unwrap();
    let arguments: Vec<String> = arguments.lines().map(str::to_owned).collect();
    assert_eq!(after(&arguments, "--model"), "opus");
    session.end();
}
