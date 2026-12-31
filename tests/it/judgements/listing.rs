//! `tj lane` on its own: every judgement, and what the sessions it concerns spent.

use std::fs;

use super::{
    super::{
        Reaper,
        claude::{Rig, eventually},
        forks::open,
        limits::claude_at_limit,
        restarts::Open,
    },
    said, session, stderr,
};

/// Has its session spend something on Opus, judges two pieces of work, the first for a copy of it
/// that is a subagent, and leaves a third one unanswered.
const JUDGES: &str = r#"
    [ -e "$out/asked" ] && exit
    : > "$out/asked"
    reply() {
        printf '{"type":"assistant","sessionId":"%s","effort":"%s","message":{"id":"%s","model":"%s","content":[],"usage":{"input_tokens":1000,"cache_creation_input_tokens":2000,"cache_read_input_tokens":40000,"output_tokens":500}}}\n' "$@"
    }
    history="$(ls "$CLAUDE_CONFIG_DIR"/projects/*/"$CLAUDE_CODE_SESSION_ID.jsonl")"
    reply "$CLAUDE_CODE_SESSION_ID" high one claude-opus-5-6 >> "$history"
    reply "$CLAUDE_CODE_SESSION_ID" high two claude-opus-5-6 >> "$history"
    asks() { "$TJ" lane "$1" | sed 's/.*"judgement":"\([^"]*\)".*/\1/'; }
    "$TJ" lane --judgement "$(asks 'Read the
        parser')" --place agents:l6 --fork --reason 'an inventory'
    "$TJ" lane --judgement "$(asks 'Fix the login')" --place tab --lane L1 --reason 'who may sign in' --tab-title 'Login fix'
    asks 'Name the tabs'
"#;

/// Spends something on Sonnet, in a transcript that starts with its original's lines, as Claude
/// writes a copy's.
const COPY: &str = r#"
    history="$(ls "$CLAUDE_CONFIG_DIR"/projects/*/*.jsonl)"
    folder="$(dirname "$history")"
    own="$folder/$CLAUDE_CODE_SESSION_ID.jsonl"
    cp "$history" "$own"
    printf '{"type":"assistant","sessionId":"%s","effort":"low","message":{"id":"three","model":"claude-sonnet-5-6","content":[],"usage":{"input_tokens":7000,"output_tokens":9000}}}\n' "$CLAUDE_CODE_SESSION_ID" >> "$own"
    printf '%s' "$CLAUDE_CODE_SESSION_ID" > "$out/copy"
    printf '{"subtype":"success","is_error":false,"result":"3 parts","permission_denials":[]}\n'
"#;

#[test]
fn tj_lane_lists_each_judgement_and_what_each_session_s_own_turns_spent() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    // So the tab opens on the next best model, which is what it is listed with.
    claude_at_limit(&rig, &["Fable"]);
    let asker = Open::with_subagent(&rig, JUDGES, COPY);
    eventually("the subagent never worked", || rig.path("copy").exists());
    let copy = fs::read_to_string(rig.path("copy")).unwrap();
    let list = |arguments: &[&str]| {
        let output = rig.tj_in_kitty(&[], &[&["lane"], arguments].concat());
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };

    let listed = list(&[]);

    // Its first two columns are the time and the session.
    let rows = |text: &str, session: &str| -> Vec<Vec<String>> {
        text.lines()
            .filter(|line| line.contains(session))
            .map(|line| {
                let cells = line.split("  ").map(str::trim);
                cells
                    .filter(|cell| !cell.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    };
    let (judged, spent) = listed.split_once("spent, in thousands of tokens").unwrap();
    let judged = rows(judged, &asker.id);
    assert_eq!(judged.len(), 3, "{listed}");
    for (row, cells) in judged.iter().zip([
        &[
            "Read the parser",
            "agents:l6, a copy",
            "L6",
            "Sonnet, low",
            "an inventory",
        ][..],
        &[
            "Fix the login",
            "tab \"Login fix\"",
            "L1",
            "Opus, xhigh",
            "who may sign in",
        ],
        &["Name the tabs", "not answered yet"],
    ]) {
        assert_eq!(row[2..], *cells, "{listed}");
    }
    let own = &rows(spent, &asker.id)[0];
    assert_eq!(own[own.len() - 4..], ["Opus, high", "6", "80", "1"]);
    assert_eq!(
        rows(spent, &copy)[0][1..],
        ["agents:l6", "Sonnet, low", "7", "0", "9"],
        "{listed}"
    );
    // A subagent's conversation isn't one a person goes on with.
    let recovered = rig.tj_in_kitty(&[], &["recover", "--json"]);
    let recovered = String::from_utf8(recovered.stdout).unwrap();
    assert!(recovered.contains(&asker.id), "{recovered}");
    assert!(!recovered.contains(&copy), "{recovered}");
    asker.end();

    // The tab's session is there once it has opened.
    let recipient = open(&rig, "");
    let listed = list(&["--days", "1"]);
    let (_, spent) = listed.split_once("spent, in thousands of tokens").unwrap();
    let row = &rows(spent, &recipient)[0];
    assert_eq!(row.last().unwrap(), "nothing yet", "{listed}");
}

#[test]
fn tj_lane_says_when_nothing_was_judged_and_takes_no_answer_without_its_judgement() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());

    let nothing = rig.tj_in_kitty(&[], &["lane"]);

    let nothing = String::from_utf8(nothing.stdout).unwrap();
    assert!(
        nothing.starts_with("Nothing was judged since "),
        "{nothing}"
    );
    let markers = session("5a5a5a5a-0000-4000-8000-000000000001");
    let lost = rig.tj_in_kitty(&markers, &["lane", "--place", "here", "--lane", "L4"]);
    assert!(stderr(&lost).contains("needs the judgement"), "{lost:?}");
    // One asked for longer ago than the list goes back isn't in it.
    said(&rig.tj_in_kitty(&markers, &["lane", "Read the parser"]));
    let today = rig.tj_in_kitty(&[], &["lane", "--days", "0"]);
    let today = String::from_utf8(today.stdout).unwrap();
    assert!(today.starts_with("Nothing was judged since "), "{today}");
}
