//! A session whose work becomes another kind: a design that goes on into its build is stopped at
//! the first code it writes, and builds on the build's own lane.

use std::fs;

use super::{
    Reaper,
    claude::{Rig, after, eventually, git},
    restarts::Open,
};

/// What an agent's script can do: write a file as Claude's `Write` tool, whose call TJ's hook is
/// shown first, and judge work to go on here. `turn` counts how often its client opened.
const AGENT: &str = r#"
    turn=$(($(cat "$out/turn" 2> /dev/null || echo 0) + 1))
    echo "$turn" > "$out/turn"
    exec > "$out/turn-$turn" 2>&1
    launch="$(sed -n 's/.*"\([^"]*skills\.json\)".*/\1/p' "$out/${arguments:-args}" | head -n 1)"
    writes() {
        echo "$1:"
        printf '{"session_id":"%s","cwd":"%s","hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"%s/%s"}}' \
            "$CLAUDE_CODE_SESSION_ID" "$PWD" "$PWD" "$1" | "$TJ" hook reason "$launch"
    }
    judgement() { sed 's/.*[jJ]udgement[": ]*\([0-9a-f-]\{36\}\).*/\1/'; }
    here() { "$TJ" lane --judgement "$1" --place here --lane "$2" --reason "$3"; }
"#;

/// A project that refuses code nobody judged, with designs in `designs/`, and no skill that covers
/// a step.
fn rig() -> Rig {
    let rig = Rig::new();
    fs::create_dir_all(rig.project.join(".tjentic")).unwrap();
    fs::write(
        rig.project.join(".tjentic/config.toml"),
        "[review]\ndesign = \"example:guide\"\ndesign-paths = [\"designs/**\"]\n\n\
         [gates.lanes.code]\nmode = \"refuse\"\n",
    )
    .unwrap();
    git(&rig.project, &["add", "."]);
    git(&rig.project, &["commit", "--quiet", "-m", "Configure"]);
    rig
}

/// What the agent saw in the client's `turn`th run.
fn saw(rig: &Rig, turn: u8) -> String {
    fs::read_to_string(rig.path(&format!("turn-{turn}"))).unwrap()
}

#[test]
fn a_session_started_for_a_design_builds_it_on_the_build_s_own_model() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let script = format!(
        r#"{AGENT}
        case "$turn" in
        1)
            here "$("$TJ" lane 'Design the export' | judgement)" L1 'a critical design'
            ;;
        2)
            writes designs/export/flow.mmd
            writes docs/export.md
            writes src/export.rs > "$out/stopped"
            cat "$out/stopped"
            writes src/main.rs
            here "$(judgement < "$out/stopped" | tail -n 1)" L4 'the design decides how'
            writes src/export.rs
            ;;
        3)
            writes src/export.rs
            ;;
        esac"#
    );

    // The design runs on the most capable model.
    let mut session = Open::with_agent(&rig, &script);
    session.restarts();
    assert_eq!(after(&rig.arguments(), "--model"), "fable");

    // Its pages are written there. Its first code is not: the agent judges that first.
    let design = saw(&rig, 2);
    assert!(
        design.starts_with("designs/export/flow.mmd:\ndocs/export.md:\nsrc/export.rs:\n{"),
        "{design}"
    );
    assert_eq!(
        design.matches(r#""permissionDecision":"deny""#).count(),
        3,
        "{design}"
    );
    for said in [
        "this session's work was judged L1, for critical design or an equally consequential \
         evaluation, and this is code: Write src/export.rs.",
        "L4 for specified implementation",
        "End your turn: this conversation restarts on L4 · Sonnet, high · the design decides how",
        "this conversation restarts on Sonnet, high once your turn ends",
    ] {
        assert_eq!(design.matches(said).count(), 1, "{said}\n{design}");
    }

    // The same conversation goes on with the build, on the build's model.
    session.restarts();
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--resume"), session.id);
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(saw(&rig, 3), "src/export.rs:\n");
    session.end();
}

#[test]
fn a_tab_handed_a_design_judges_its_code_after_clear_and_back_in_the_design_too() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    rig.kitten();
    let sender = "019a0000-0000-7000-8000-000000000001";
    let task = ["Design and build it", "--title", "Export"];
    let offered = rig.handoff(
        sender,
        &[&task[..], &["--lane", "L1", "--reason", "critical design"]].concat(),
    );
    assert!(offered.status.success(), "{offered:?}");
    let offered: serde_json::Value = serde_json::from_slice(&offered.stdout).unwrap();
    let cleared = "019a0000-0000-7000-8000-000000000002";
    let script = format!(
        r#"{AGENT}
        for try in $(seq 100); do
            "$TJ" item status '{task}' --json | grep -q "$CLAUDE_CODE_SESSION_ID" && break
            sleep 0.1
        done
        opens() {{
            mkdir -p "$CLAUDE_CONFIG_DIR/sessions"
            printf '{{"pid":%s,"sessionId":"%s","startedAt":32503680000000}}' "$CLIENT" "$1" \
                > "$CLAUDE_CONFIG_DIR/sessions/$CLIENT.json"
            CLAUDE_CODE_SESSION_ID="$1"
        }}
        handed="$CLAUDE_CODE_SESSION_ID"
        writes src/export.rs
        opens {cleared}
        writes src/export.rs > "$out/asked"
        cat "$out/asked"
        mkdir -p "$CLAUDE_CONFIG_DIR/projects/saved"
        printf '{{"type":"assistant","sessionId":"{cleared}","effort":"xhigh","message":{{"model":"claude-fable-5-2"}}}}\n' \
            > "$CLAUDE_CONFIG_DIR/projects/saved/{cleared}.jsonl"
        here "$(judgement < "$out/asked" | tail -n 1)" L1 "as hard as the design"
        writes src/main.rs
        opens "$handed"
        writes src/export.rs"#,
        task = task[0],
    );

    let opened = rig
        .command(&rig.project, None)
        .args(["--handoff", offered["transfer"].as_str().unwrap()])
        .env("TJ", env!("CARGO_BIN_EXE_tj"))
        .env("STAND_IN_AGENT", script)
        .output()
        .unwrap();

    let said = saw(&rig, 1);
    let stopped = said.matches("was judged L1").count();
    assert_eq!(stopped, 3, "{said}{opened:?}");
    assert!(said.contains("src/main.rs:\nsrc/export.rs:"), "{said}");
}

#[test]
fn a_subagent_on_a_design_lane_says_what_code_it_needs_instead_of_writing_it() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let asks = r#"
        judgement="$("$TJ" lane 'Judge the design' | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
        "$TJ" lane --judgement "$judgement" --place agents:l1 --reason 'an evaluation'
    "#;
    let works = format!(
        "arguments=subagent-args\n{AGENT}\nwrites src/export.rs\nwrites notes.md\n: > \"$out/worked\""
    );

    let session = Open::with_subagent(&rig, asks, &works);

    eventually("the subagent never worked", || rig.path("worked").exists());
    let said = saw(&rig, 1);
    assert!(said.contains("say in your last message"), "{said}");
    assert!(!said.contains("Its lane is judged first"), "{said}");
    assert!(said.ends_with("notes.md:\n"), "{said}");
    session.end();
}

#[test]
fn a_codex_session_whose_skills_cover_nothing_is_held_to_it_too() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();

    let opened = rig.codex_command(&rig.project).output().unwrap();

    assert!(opened.status.success(), "{opened:?}");
    let arguments = rig.codex_arguments().join("\n");
    assert!(arguments.contains("skills.json"), "{arguments}");
}
