//! What a message brings its agent, and what steps sent together do.

use super::*;

const LETTERS: &str = "letters";

impl Session {
    /// What the hook adds to `message`, as its run for part `part` gives it.
    fn hears_part(&self, message: &str, part: Option<usize>) -> Option<String> {
        let input = json!({
            "session_id": CONVERSATION,
            "cwd": self.repository(),
            "hook_event_name": "UserPromptSubmit",
            "prompt": message,
        });
        let arguments = match part {
            Some(part) => hook::part_arguments(Carrier::Reason, &self.scratch(), part),
            None => hook::arguments(Carrier::Reason, &self.scratch()).to_vec(),
        };
        let output = self
            .run(&arguments, &[], &input)
            .wait_with_output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        if output.stdout.is_empty() {
            return None;
        }
        let said: Value = serde_json::from_slice(&output.stdout).unwrap();
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["hookEventName"], "UserPromptSubmit");
        Some(said["additionalContext"].as_str().unwrap().to_owned())
    }

    fn hears(&self, message: &str) -> Option<String> {
        self.hears_part(message, None)
    }

    /// A session with a skill that comes with the words "why did" or a letter.
    fn with_letters(gate: &str, answers: Answers) -> Self {
        let session = Self::new(gate);
        let letters = Keys {
            files: vec!["letters/*.txt".to_owned()],
            phrases: vec!["why did".to_owned()],
            ..Keys::default()
        };
        let skills = vec![
            session.skill("pages", &["docs/**/*.md"], &[]),
            session.skill_of(LETTERS, letters),
        ];
        session.launch(skills, answers, None);
        session
    }

    fn letter(&self) -> Value {
        json!({ "file_path": self.repository().join("letters/a.txt"), "content": "x" })
    }

    /// Every step of a reply is answered.
    fn answered(&self) {
        let input = json!({
            "session_id": CONVERSATION,
            "cwd": self.repository(),
            "hook_event_name": "PostToolBatch",
        });
        assert_eq!(self.says(Carrier::Reason, &input), None);
    }
}

#[test]
fn a_message_that_holds_a_skill_s_phrase_brings_its_text_once() {
    let session = Session::with_letters("refuse", Answers::Told);
    assert_eq!(session.hears("Export the rows"), None);

    let heard = session.hears("So, WHY did exports lose rows?").unwrap();

    assert!(heard.contains("The text of letters."), "{heard}");
    assert!(!heard.contains("The text of pages."), "{heard}");
    assert_eq!(session.hears("And why did nobody see?"), None);
    // The agent has read it before its first step.
    let letter = session.call(None, "Write", &session.letter());
    assert_eq!(session.says(Carrier::Reason, &letter), None);
}

#[test]
fn only_what_a_user_typed_is_searched_for_phrases() {
    let session = Session::with_letters("refuse", Answers::Told);
    for message in [
        "Fix this\n<pasted_content id=\"a1\">\nwhy did it stop?\n</pasted_content id=\"a1\">",
        "<task-notification>\nwhy did it stop?\n</task-notification>",
        "[Cross-session message] why did it stop?",
    ] {
        assert_eq!(session.hears(message), None, "{message}");
    }
    let mixed = "<pasted_content id=\"a1\">\nlog\n</pasted_content id=\"a1\">\nWhy did it stop?";
    assert!(session.hears(mixed).is_some());
}

#[test]
fn a_message_s_long_skills_come_whole_in_parts_claude_does_not_cut() {
    let session = Session::new("refuse");
    let names = ["first", "second"];
    let line = |skill: &str, number: usize| format!("{skill} {number}: un café, 一杯茶, 🫖.");
    let skills = names.map(|name| {
        let keys = Keys {
            phrases: vec!["why did".to_owned()],
            ..Keys::default()
        };
        let skill = session.skill_of(name, keys);
        let text: Vec<_> = (0..350).map(|number| line(name, number)).collect();
        fs::write(skill.file(), text.join("\n")).unwrap();
        skill
    });
    let launch = session.launch(skills.to_vec(), Answers::Told, None);

    let message = "Why did exports lose rows?";
    let parts: Vec<String> = (0..launch.message_parts())
        .map(|part| session.hears_part(message, Some(part)).unwrap())
        .collect();

    assert!(parts.len() > 1);
    assert!(
        parts
            .iter()
            .all(|part| part.encode_utf16().count() <= 10_000)
    );
    let lines: Vec<&str> = parts.iter().flat_map(|part| part.lines()).collect();
    for name in names {
        for number in 0..350 {
            let line = line(name, number);
            assert_eq!(
                lines.iter().filter(|given| **given == line).count(),
                1,
                "{line}"
            );
        }
    }
    // Another message has nothing left to bring.
    assert_eq!(session.hears_part("And why did it stop?", Some(0)), None);
}

#[test]
fn a_message_names_its_skill_once_where_the_gate_warns_and_brings_nothing_where_it_is_off() {
    let session = Session::with_letters("warn", Answers::Told);
    let message = "Why did exports lose rows?";
    assert_eq!(session.hears_part(message, Some(1)), None);
    let heard = session.hears_part(message, Some(0)).unwrap();
    assert!(
        heard.contains("notes:letters covers \"why did\""),
        "{heard}"
    );
    assert!(!heard.contains("The text of"), "{heard}");
    assert_eq!(session.hears("And why did nobody see?"), None);

    let session = Session::with_letters("off", Answers::Told);
    assert_eq!(session.hears(message), None);
}

#[test]
fn no_failure_keeps_a_message_from_the_agent() {
    let session = Session::with_letters("refuse", Answers::Told);
    fs::write(session.scratch().join("skills.json"), "{").unwrap();

    assert_eq!(session.hears("Why did exports lose rows?"), None);
}

#[test]
fn a_skill_whose_file_was_gone_comes_with_a_message_once_it_is_back() {
    let session = Session::new("refuse");
    let keys = Keys {
        phrases: vec!["why did".to_owned()],
        ..Keys::default()
    };
    let letters = session.skill_of(LETTERS, keys.clone());
    session.launch(vec![letters.clone()], Answers::Told, None);
    fs::remove_file(letters.file()).unwrap();
    assert_eq!(session.hears("Why did exports lose rows?"), None);

    // As `tj restart` opens the conversation again.
    fs::remove_dir_all(session.scratch()).unwrap();
    fs::create_dir(session.scratch()).unwrap();
    session.launch(vec![session.skill_of(LETTERS, keys)], Answers::Told, None);

    assert!(session.hears("Why did exports lose rows?").is_some());
}

#[test]
fn a_skill_with_only_a_phrase_is_given_back_after_a_compaction() {
    let session = Session::new("refuse");
    let keys = Keys {
        phrases: vec!["why did".to_owned()],
        ..Keys::default()
    };
    session.launch(vec![session.skill_of(LETTERS, keys)], Answers::Told, None);
    session.hears("Why did exports lose rows?").unwrap();

    let given = session.given_back(CONVERSATION).unwrap();

    assert!(given.contains("The text of letters."), "{given}");
}

#[test]
fn steps_sent_together_are_all_stopped_until_the_agent_has_read_the_text() {
    let session = Session::with_letters("refuse", Answers::Told);
    let (one, two) = (
        session.page(),
        json!({ "file_path": session.repository().join("docs/b.md") }),
    );
    let call = |input: &Value| session.why(&session.call(None, "Write", input));

    let first = call(&one).unwrap();
    let second = call(&two).unwrap();

    assert!(first.contains("The text of pages."), "{first}");
    assert!(!second.contains("The text of pages."), "{second}");
    assert!(second.contains("the message of another call"), "{second}");
    session.answered();
    assert_eq!(call(&one), None);
    assert_eq!(call(&two), None);
}

#[test]
fn a_stopped_step_made_again_goes_ahead_though_nothing_said_its_reply_was_answered() {
    for answers in [Answers::Told, Answers::Untold] {
        let session = Session::with_letters("refuse", answers);
        let page = session.call(None, "Write", &session.page());
        assert!(session.why(&page).is_some());

        assert_eq!(session.why(&page), None, "{answers:?}");
    }
}

#[test]
fn a_step_that_needs_a_skill_on_its_way_and_another_gets_the_other_s_text() {
    let session = Session::with_letters("refuse", Answers::Told);
    session
        .why(&session.call(None, "Write", &session.page()))
        .unwrap();

    let both = session.run_call("echo x > docs/b.md; echo x > letters/b.txt");
    let why = session.why(&both).unwrap();

    assert!(why.contains("The text of letters."), "{why}");
    assert!(!why.contains("The text of pages."), "{why}");
    assert!(why.contains("or with that of another call"), "{why}");
}

#[test]
fn a_skill_made_up_for_anything_loads_on_what_it_names_and_on_nothing_else() {
    let one = |word: &str| vec![word.to_owned()];
    let keys: [(&str, Keys, Value, Value); 5] = [
        (
            "a new file",
            Keys {
                new_files: one("tides/*.csv"),
                ..Keys::default()
            },
            json!(["Write", { "file_path": "tides/new.csv", "content": "x" }]),
            json!(["Write", { "file_path": "tides/kept.csv", "content": "y" }]),
        ),
        (
            "a text",
            Keys {
                text: [("tides/*".to_owned(), one("high water"))].into(),
                ..Keys::default()
            },
            json!(["Edit", { "file_path": "tides/kept.csv", "old_string": "x", "new_string": "high water" }]),
            json!(["Edit", { "file_path": "tides/kept.csv", "old_string": "x", "new_string": "low water" }]),
        ),
        (
            "a tool nobody knows",
            Keys {
                tools: one("tide-tables/read_*"),
                ..Keys::default()
            },
            json!(["mcp__tide_tables__read_port", { "port": "Leith" }]),
            json!(["mcp__tide_tables__list_ports", {}]),
        ),
        (
            "a command",
            Keys {
                commands: one("tides forecast"),
                ..Keys::default()
            },
            json!(["Bash", { "command": "tides --port Leith forecast" }]),
            json!(["Bash", { "command": "tides list" }]),
        ),
        (
            "a moment",
            Keys {
                moments: one("report"),
                ..Keys::default()
            },
            json!(["mcp__t3-code__pull_request_merge", {}]),
            json!(["mcp__t3-code__pull_request_read", {}]),
        ),
    ];
    for (what, keys, on, not_on) in keys {
        for name in ["tides", "anything-else"] {
            let session = Session::new("refuse");
            fs::create_dir(session.repository().join("tides")).unwrap();
            session.write("tides/kept.csv", "x");
            session.git(&["add", "."]);
            session.git(&["commit", "--quiet", "--message=Tides"]);
            session.launch(
                vec![session.skill_of(name, keys.clone())],
                Answers::Told,
                None,
            );
            let call = |step: &Value| session.call(None, step[0].as_str().unwrap(), &step[1]);

            assert_eq!(session.why(&call(&not_on)), None, "{what}");
            let why = session.why(&call(&on)).expect(what);

            assert!(
                why.contains(&format!("The text of {name}.")),
                "{what}: {why}"
            );
        }
    }
}

#[test]
fn a_commit_brings_the_skills_of_new_files_and_texts_whatever_wrote_them() {
    let session = Session::new("refuse");
    let one = |word: &str| vec![word.to_owned()];
    let new = Keys {
        new_files: one("tides/*.csv"),
        ..Keys::default()
    };
    let text = Keys {
        text: [("tides/*".to_owned(), one("high water"))].into(),
        ..Keys::default()
    };
    let skills = vec![session.skill_of("new", new), session.skill_of("text", text)];
    session.launch(skills, Answers::Told, None);
    fs::create_dir(session.repository().join("tides")).unwrap();
    session.write("tides/kept.csv", "x\n");
    session.git(&["add", "."]);
    session.git(&["commit", "--quiet", "--message=Tides"]);
    session.git(&["checkout", "--quiet", "-b", "feature"]);
    let commit = |agent: &str| {
        let input = json!({ "command": "git commit --all --message x" });
        session
            .why(&session.call(Some(agent), "Bash", &input))
            .unwrap_or_default()
    };
    let brings =
        |why: &str| ["new", "text"].map(|name| why.contains(&format!("The text of {name}.")));

    session.write("tides/kept.csv", "x\nlow water\n");
    assert_eq!(brings(&commit("edited")), [false, false]);
    session.write("tides/kept.csv", "x\nhigh water\n");
    assert_eq!(brings(&commit("texted")), [false, true]);
    session.git(&["commit", "--quiet", "--all", "--message=High water"]);
    session.write("tides/kept.csv", "x\nhigh water\nlow water\n");
    assert_eq!(brings(&commit("left it")), [false, false]);
    session.write("tides/kept.csv", "x\nhigh water\nhigh water\n");
    assert_eq!(brings(&commit("texted again")), [false, true]);
    session.write("tides/new.csv", "x\n");
    assert_eq!(brings(&commit("created")), [true, true]);
}

#[test]
fn a_file_the_main_branch_holds_is_not_new_to_a_history_cut_off_from_it() {
    let session = Session::new("refuse");
    let new = Keys {
        new_files: vec!["tides/*.csv".to_owned()],
        ..Keys::default()
    };
    session.launch(vec![session.skill_of("new", new)], Answers::Told, None);
    fs::create_dir(session.repository().join("tides")).unwrap();
    session.write("tides/kept.csv", "x\n");
    session.git(&["add", "."]);
    session.git(&["commit", "--quiet", "--message=Tides"]);
    session.git(&["checkout", "--quiet", "--orphan", "cut"]);
    session.git(&["commit", "--quiet", "--message=Cut"]);
    let why = |name: &str| {
        let input = json!({ "file_path": session.repository().join(name), "content": "y" });
        session.why(&session.call(None, "Write", &input))
    };

    assert_eq!(why("tides/kept.csv"), None);
    assert!(why("tides/new.csv").is_some());
}
