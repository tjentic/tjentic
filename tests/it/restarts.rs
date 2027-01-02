//! Restarting a session: its client closed between two turns and opened again in the same tab, on
//! the same conversation, with its project's plugins as they are now.

use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    process::{Child, Command, Output, Stdio},
    thread,
    time::Duration,
};

use chrono::Utc;
use diesel::connection::SimpleConnection as _;
use nix::sys::signal::Signal;
use serde_json::json;

use super::{
    Reaper,
    claude::{Rig, after, eventually, git, in_kitty},
    local_github::settings,
    scratch, signal, sql, state,
};

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `tj claude` with a stand-in that runs until it is ended, and what a test makes of it.
pub(super) struct Open<'a> {
    rig: &'a Rig,
    pub(super) tab: Child,
    /// The conversation it opened.
    pub(super) id: String,
    /// The stand-in's process.
    client: String,
}

impl<'a> Open<'a> {
    pub(super) fn new(rig: &'a Rig) -> Self {
        Self::with_agent(rig, "")
    }

    /// One whose agent runs `script` first, each time its client opens, with `$TJ` as `tj`.
    pub(super) fn with_agent(rig: &'a Rig, script: &str) -> Self {
        Self::with_subagent(rig, script, "")
    }

    /// One whose subagents run `subagent` in place of Claude too.
    pub(super) fn with_subagent(rig: &'a Rig, script: &str, subagent: &str) -> Self {
        Self::hosted(rig, script, subagent, |_| ())
    }

    /// One on a system that `hosts` sets up.
    pub(super) fn hosted(
        rig: &'a Rig,
        script: &str,
        subagent: &str,
        hosts: impl FnOnce(&mut Command),
    ) -> Self {
        rig.kitten();
        let mut tab = rig.command(&rig.project, None);
        in_kitty(&mut tab);
        hosts(&mut tab);
        let tab = tab
            .env("STAND_IN_WAIT", "1")
            .env("STAND_IN_SUBAGENT", subagent)
            .env("STAND_IN_AGENT", script)
            .env("TJ", env!("CARGO_BIN_EXE_tj"))
            .stdout(Stdio::null())
            .stderr(fs::File::create(rig.path("tab-said")).unwrap())
            .spawn()
            .unwrap();
        eventually("the stand-in never started", || rig.path("pid").exists());
        let id = after(&rig.arguments(), "--session-id").to_owned();
        let client = client(rig);
        Self {
            rig,
            tab,
            id,
            client,
        }
    }

    /// Record, as Claude does, that it is `status` with the conversation `id` open.
    pub(super) fn shows(&self, id: &str, status: &str) {
        let records = self.rig.path("claude/sessions");
        fs::create_dir_all(&records).unwrap();
        let record = json!({
            "pid": self.client.parse::<u32>().unwrap(),
            "sessionId": id,
            "startedAt": Utc::now().timestamp_millis(),
            "status": status,
        });
        // Whole at once, as one read while it is written says nothing.
        let part = records.join("part");
        fs::write(&part, record.to_string()).unwrap();
        fs::rename(part, records.join(format!("{}.json", self.client))).unwrap();
    }

    pub(super) fn is(&self, status: &str) {
        self.shows(&self.id, status);
    }

    /// Save a turn as Claude does: on this model and effort, in this permission mode.
    pub(super) fn ran(&self, model: &str, effort: &str, mode: &str) {
        let transcript = self
            .rig
            .path("claude/projects/stand-in")
            .join(format!("{}.jsonl", self.id));
        let mut transcript = OpenOptions::new().append(true).open(transcript).unwrap();
        for entry in [
            json!({"type": "user", "sessionId": self.id, "permissionMode": mode,
                "message": {"content": "go on"}}),
            json!({"type": "assistant", "sessionId": self.id, "effort": effort,
                "message": {"model": model, "content": []}}),
        ] {
            writeln!(transcript, "{entry}").unwrap();
        }
    }

    /// `tj` with `arguments`, from a shell outside the session.
    pub(super) fn tj(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.rig.root.path());
        command
            .args(arguments)
            .current_dir(&self.rig.project)
            .env("HOME", self.rig.path("home"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub(super) fn restarted(&self) -> bool {
        client(self.rig) != self.client
    }

    /// End the turn, and wait until the client it then restarts is open.
    pub(super) fn restarts(&mut self) {
        self.is("idle");
        eventually("the session never restarted", || self.restarted());
        self.client = client(self.rig);
    }

    /// What the tab's `tj` said.
    fn said(&self) -> String {
        fs::read_to_string(self.rig.path("tab-said")).unwrap()
    }

    /// End the tab, which ends the client.
    pub(super) fn end(mut self) {
        signal(self.tab.id(), Signal::SIGTERM);
        self.tab.wait().unwrap();
    }
}

/// The process of the stand-in that started last.
fn client(rig: &Rig) -> String {
    let pid = fs::read_to_string(rig.path("pid")).unwrap();
    pid.trim().to_owned()
}

/// Select `acme` beside `example` in the project, and commit it.
fn select_acme(rig: &Rig) {
    let settings = settings(&["acme@acme", "example@acme"]);
    let codex = "[plugins.\"acme@acme\"]\nenabled = true\n\n\
                 [plugins.\"example@acme\"]\nenabled = true\n";
    fs::write(rig.project.join(".claude/settings.json"), settings).unwrap();
    fs::write(rig.project.join(".codex/config.toml"), codex).unwrap();
    git(&rig.project, &["add", "."]);
    git(&rig.project, &["commit", "--quiet", "-m", "Select acme"]);
}

#[test]
fn a_person_s_restart_waits_for_the_turn_then_opens_the_same_conversation_with_what_changed() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::new(&rig);
    session.is("busy");
    session.ran("claude-sonnet-5-6", "medium", "acceptEdits");
    select_acme(&rig);

    let asked = session.tj(&["restart", &session.id]).spawn().unwrap();
    thread::sleep(Duration::from_secs(3));
    assert!(!session.restarted(), "it restarted in the middle of a turn");
    session.is("idle");
    let told = asked.wait_with_output().unwrap();

    assert!(told.status.success(), "{}", stderr(&told));
    assert_eq!(String::from_utf8_lossy(&told.stdout), "Restarted.\n");
    let on = "it restarts on Sonnet, medium once its turn ends";
    assert!(stderr(&told).contains(on), "{}", stderr(&told));
    eventually("the client never opened again", || session.restarted());
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--resume"), session.id);
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(after(&arguments, "--effort"), "medium");
    assert!(
        arguments.contains(&"--permission-mode=acceptEdits".to_owned()),
        "{arguments:#?}"
    );
    assert!(
        !arguments.iter().any(|argument| argument.contains("Go on")),
        "a person types next: {arguments:#?}"
    );
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    assert!(instructions.contains("acme's rule"), "{instructions}");
    session.end();
}

#[test]
fn an_agent_restarts_its_own_session_and_goes_on() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_agent(
        &rig,
        r#"
        [ -e "$out/asked" ] && exit
        "$TJ" restart 019a0000-0000-7000-8000-000000000009
        "$TJ" restart && : > "$out/asked"
        "#,
    );
    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert!(told.contains("restarts only itself"), "{told}");
    assert!(told.contains("once your turn ends"), "{told}");
    session.ran("claude-opus-5-6", "high", "plan");
    session.is("idle");
    eventually("the session never restarted", || session.restarted());
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--resume"), session.id);
    assert!(
        arguments.last().unwrap().contains("Go on with the work"),
        "{arguments:#?}"
    );
    session.end();
}

#[test]
fn a_restart_that_cannot_be_made_ready_leaves_the_client_open() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::new(&rig);
    session.ran("claude-opus-5-6", "high", "plan");
    session.is("idle");
    // A skill that no selected plugin holds, which stops any start.
    fs::create_dir_all(rig.project.join(".tjentic")).unwrap();
    let config = rig.project.join(".tjentic/config.toml");
    fs::write(config, "[lanes]\nskill = \"example:missing\"\n").unwrap();
    git(&rig.project, &["add", "."]);
    git(&rig.project, &["commit", "--quiet", "-m", "Configure"]);

    let said = session.said();

    let told = session.tj(&["restart", &session.id]).output().unwrap();

    assert_eq!(told.status.code(), Some(1));
    let why = stderr(&told);
    assert!(
        why.contains("it didn't restart") && why.contains("example:missing"),
        "{why}"
    );
    assert!(!session.restarted());
    assert_eq!(session.said(), said, "it wrote over the client's screen");
    session.end();
}

#[test]
fn a_restart_outlasts_a_store_that_another_process_holds() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    // What it runs takes a moment to end, in which its client is closed and the next isn't open.
    let session = Open::with_agent(
        &rig,
        r#"
        [ -e "$out/asked" ] && exit
        : > "$out/asked"
        sh -c 'trap ": > \"$out/closing\"; sleep 1; exit" TERM; while :; do sleep 0.1; done' &
        "#,
    );
    session.ran("claude-opus-5-6", "high", "plan");
    session.is("idle");
    let mut held = sql(&state(rig.root.path()));
    held.batch_execute("PRAGMA busy_timeout=20000").unwrap();

    let asked = session.tj(&["restart", &session.id]).spawn().unwrap();
    eventually("the client never closed", || rig.path("closing").exists());
    held.batch_execute("BEGIN IMMEDIATE").unwrap();
    // Longer than recording that one launch ended and the next one started each wait.
    thread::sleep(Duration::from_secs(23));
    assert!(!session.restarted(), "nothing held it up");
    held.batch_execute("COMMIT").unwrap();

    let told = asked.wait_with_output().unwrap();
    assert!(told.status.success(), "{}", stderr(&told));
    eventually("the session stayed closed", || session.restarted());
    session.end();
}

#[test]
fn a_restart_does_not_open_a_conversation_that_is_no_longer_on_the_screen() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::new(&rig);
    session.is("busy");

    let asked = session.tj(&["restart", &session.id]).spawn().unwrap();
    thread::sleep(Duration::from_secs(2));
    // As after `/clear`.
    session.shows("019a0000-0000-7000-8000-000000000009", "idle");
    let told = asked.wait_with_output().unwrap();

    assert_eq!(told.status.code(), Some(1));
    assert!(
        stderr(&told).contains("another conversation was opened in it since"),
        "{}",
        stderr(&told)
    );
    assert!(!session.restarted());
    session.end();
}

#[test]
fn closing_a_session_that_is_due_a_restart_ends_the_wait_for_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::new(&rig);
    session.is("busy");

    let asked = session.tj(&["restart", &session.id]).spawn().unwrap();
    thread::sleep(Duration::from_secs(2));
    let mut other = session.tj(&["restart", "019a0000-0000-7000-8000-000000000009"]);
    session.end();
    let told = asked.wait_with_output().unwrap();

    assert_eq!(told.status.code(), Some(1));
    assert!(
        stderr(&told).contains("closed before it restarted"),
        "{}",
        stderr(&told)
    );
    let unknown = other.output().unwrap();
    assert!(
        stderr(&unknown).contains("tj recover 019a0000-0000-7000-8000-000000000009"),
        "{}",
        stderr(&unknown)
    );
}

/// Asks to go on in this conversation on L6, once, whose judgement it answers twice.
const HERE: &str = r#"
    [ -e "$out/asked" ] && exit
    : > "$out/asked"
    asked="$("$TJ" lane 'Read the parser')"
    judgement="$(printf '%s' "$asked" | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
    other="$("$TJ" lane 'Read the lexer' | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
    here() { "$TJ" lane --judgement "$1" --place here --lane "$2" --reason 'an inventory'; }
    here "$judgement" L6
    here "$judgement" L6
    "$TJ" lane 'Read it all'
    here "$other" L5
"#;

#[test]
fn work_judged_here_on_another_lane_goes_on_in_the_conversation_on_that_lane_s_model() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());

    let session = Open::with_agent(&rig, HERE);

    let told = fs::read_to_string(rig.path("agent")).unwrap();
    let ends = "End your turn: this conversation restarts on L6 · Sonnet, low · an inventory";
    assert_eq!(told.matches(ends).count(), 2, "{told}");
    let refused = "nothing new starts before it";
    assert_eq!(told.matches(refused).count(), 2, "{told}");
    // A plain restart asked for meanwhile doesn't lose the lane.
    session.is("busy");
    session.ran("claude-opus-5-6", "high", "default");
    let asked = session.tj(&["restart", &session.id]).spawn().unwrap();
    session.is("idle");
    let restarted = asked.wait_with_output().unwrap();
    assert!(restarted.status.success(), "{}", stderr(&restarted));
    eventually("the session never restarted", || session.restarted());
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--resume"), session.id);
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(after(&arguments, "--effort"), "low");
    session.end();
}

#[test]
fn work_judged_here_on_the_lane_a_conversation_is_on_restarts_nothing() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::with_agent(
        &rig,
        r#"
        file="$(ls "$CLAUDE_CONFIG_DIR"/projects/*/"$CLAUDE_CODE_SESSION_ID.jsonl")"
        entry='{"type":"assistant","sessionId":"%s","effort":"low","message":{"model":"claude-sonnet-5-6"}}'
        printf "$entry\n" "$CLAUDE_CODE_SESSION_ID" >> "$file"
        judgement="$("$TJ" lane 'Read the parser' | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
        "$TJ" lane --judgement "$judgement" --place here --lane L6 --reason 'an inventory'
        "#,
    );

    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert_eq!(
        told,
        "Go on: this conversation is already on L6 · Sonnet, low · an inventory\n"
    );
    session.is("idle");
    thread::sleep(Duration::from_secs(3));
    assert!(!session.restarted());
    session.end();
}

#[test]
fn a_session_tj_did_not_open_is_sent_to_tj_recover_and_can_still_answer_otherwise() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let id = "019a0000-0000-7000-8000-000000000001";
    let tj = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, rig.root.path());
        command
            .args(arguments)
            .current_dir(&rig.project)
            .env("HOME", rig.path("home"))
            .env("CLAUDECODE", "1")
            .env("CLAUDE_CODE_SESSION_ID", id)
            .output()
            .unwrap()
    };
    let recover = format!("tj recover {id}");
    assert!(stderr(&tj(&["restart"])).contains(&recover));
    // An agent whose client doesn't say which session it is restarts none, not even one it names.
    let unnamed = rig.tj_in_kitty(&[("CLAUDECODE", "1")], &["restart", id]);
    assert!(
        stderr(&unnamed).contains("session's ID is missing"),
        "{}",
        stderr(&unnamed)
    );
    let asked: serde_json::Value =
        serde_json::from_slice(&tj(&["lane", "Read the parser"]).stdout).unwrap();
    let judgement = asked["judgement"].as_str().unwrap();
    let answer = |place, lane| {
        [
            "lane",
            "--judgement",
            judgement,
            "--place",
            place,
            "--lane",
            lane,
            "--reason",
            "r",
        ]
        .map(str::to_owned)
    };

    for (place, lane) in [("here", "L6"), ("here", "L1"), ("agents:l6", "L6")] {
        let answer = answer(place, lane);
        let refused = tj(&answer.each_ref().map(String::as_str));

        assert!(stderr(&refused).contains(&recover), "{}", stderr(&refused));
    }
}
