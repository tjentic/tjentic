use super::*;

/// What a client tells of a call to `tool` with `input` in the folder `/work`.
fn call(tool: &str, input: &Value) -> Call {
    let told = json!({
        "session_id": "s", "cwd": "/work", "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input,
    });
    Call::read(told.to_string().as_bytes()).unwrap()
}

fn step(tool: &str, input: &Value) -> Step {
    let Taken { step, unclear, .. } = call(tool, input)
        .doing(None, &|_| None)
        .unwrap()
        .step(&Selected::default());
    assert!(unclear.is_empty(), "{unclear:?}");
    step
}

#[test]
fn a_call_shows_the_moment_its_client_says_it_is() {
    for (tool, input, moment) in [
        ("ExitPlanMode", json!({ "plan": "x" }), Moment::Plan),
        ("Skill", json!({ "skill": "code-review" }), Moment::Review),
        (
            "mcp__t3-code__pull_request_read",
            json!({ "include": ["checks"] }),
            Moment::FailedCheck,
        ),
        (
            "mcp__t3_code_direct__pull_request_read",
            json!({ "include": ["comments"] }),
            Moment::Findings,
        ),
        ("mcp__t3-code__set_issue_state", json!({}), Moment::Report),
    ] {
        assert!(moment.shown_by(&step(tool, &input)), "{tool} {input}");
    }
    let skill = step("Skill", &json!({ "skill": "notes:pages" }));
    assert!(!Moment::Review.shown_by(&skill));
}

#[test]
fn a_tool_of_a_plugin_s_server_goes_by_the_server_s_own_name() {
    for (tool, named) in [
        ("mcp__mail__send_letter", "mail/send_letter"),
        (
            "mcp__plugin_post-room_mail__send_letter",
            "mail/send_letter",
        ),
        ("mcp__plugin_post_sea_mail__send", "sea_mail/send"),
        ("mcp__plugin_mail__send", "plugin_mail/send"),
    ] {
        let doing = call(tool, &json!({})).doing(None, &|_| None).unwrap();
        assert_eq!(doing.tool.unwrap().as_str(), named, "{tool}");
    }
}

#[test]
fn a_patch_adds_to_each_file_only_what_it_writes_there() {
    let patch = "*** Begin Patch\n*** Update File: a.rs\n@@\n-old\n+one\n*** Add File: \
                 b.rs\n+two\n+three\n*** End Patch";

    let doing = call("apply_patch", &json!({ "command": patch }))
        .doing(None, &|_| None)
        .unwrap();

    let added = |file: &str| {
        let file = Path::new("/work").join(file);
        doing.added.get(&file).map(String::as_str)
    };
    assert_eq!(added("a.rs"), Some("one\n"));
    assert_eq!(added("b.rs"), Some("two\nthree\n"));
}

#[test]
fn a_deleted_file_gains_none_of_what_the_next_one_does_and_a_moved_one_gains_it_twice() {
    let patch = "*** Begin Patch\n*** Delete File: old.rs\n*** Update File: a.rs\n*** Move to: \
                 b.rs\n@@\n+one\n*** End Patch";

    let doing = call("apply_patch", &json!({ "command": patch }))
        .doing(None, &|_| None)
        .unwrap();

    let gains: BTreeSet<&Path> = doing.added.keys().map(PathBuf::as_path).collect();
    assert_eq!(
        gains,
        BTreeSet::from([Path::new("/work/a.rs"), Path::new("/work/b.rs")])
    );
}

#[test]
fn a_call_that_can_t_be_read_is_known_by_what_it_gives_its_tool() {
    // No string can hold half of a surrogate pair.
    let guess = |id: &str, text: &str| {
        let input = format!(
            r#"{{"session_id":"s","cwd":"/work","hook_event_name":"PreToolUse","tool_name":"Write",
            "tool_input":{{"file_path":"a.md","content":"{text}\ud800"}},"tool_use_id":"{id}"}}"#
        );
        assert!(Call::read(input.as_bytes()).is_err());
        Call::guess(input.as_bytes())
    };

    let first = guess("1", "x");

    assert_eq!(first.session_id, "s");
    assert_eq!(first.event(), Event::Step);
    assert_eq!(first.name(), guess("2", "x").name());
    assert_ne!(first.name(), guess("2", "y").name());
}

#[test]
fn a_command_in_a_call_that_can_t_be_read_is_known_however_it_is_described() {
    let guess = |tool: &str, command: &str, described: &str| {
        let input = format!(
            r#"{{"session_id":"s","cwd":7,"hook_event_name":"PreToolUse","tool_name":"{tool}",
            "tool_input":{{"command":"{command}","description":"{described}"}}}}"#
        );
        assert!(Call::read(input.as_bytes()).is_err());
        Call::guess(input.as_bytes()).name()
    };

    assert_eq!(guess("Bash", "ls", "List"), guess("Bash", "ls", "Look"));
    assert_eq!(guess("Bash", "ls", r"\ud800"), guess("Bash", "ls", "Look"));
    let unreadable = guess("Bash", r"ls \ud800", "List");
    assert_eq!(unreadable, guess("Bash", r"ls \ud800", "Look"));
    assert_ne!(unreadable, guess("Bash", r"rm \ud800", "List"));
    // What a server's tool is given besides a command may be what it does.
    let server = "mcp__ops__run";
    assert_ne!(guess(server, "ls", "List"), guess(server, "ls", "Look"));
    assert_ne!(
        guess(server, "ls", r"List \ud800"),
        guess(server, "ls", r"Look \ud800")
    );
}

#[test]
fn a_review_a_user_asks_for_by_name_is_the_step_it_starts() {
    for (message, asks) in [
        ("/code-review high", true),
        ("/review 12", true),
        ("/clear", false),
        ("Do a /review", false),
    ] {
        let told = Call::message(Uuid::nil(), message);
        let asked = told.asked();
        let review = asked.is_some_and(|step| Moment::Review.shown_by(&step));
        assert_eq!(review, asks, "{message}");
    }
}
