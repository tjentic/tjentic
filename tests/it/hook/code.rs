//! The hook's answer to a call that writes code, by what the session's work was last judged.

use chrono::{DateTime, TimeDelta, Utc};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::{
    domain::{
        lane::{
            Ladder, Lane, Reason,
            judgement::{Answer, Call, Judgement, Place, Work},
            ports::Judgements,
        },
        session::{
            Handle,
            restart::{self, Restart, ports::Restarts},
        },
    },
    sqlite::Store,
};
use uuid::Uuid;

use super::{super::state, *};

/// A session whose repository sets the gate to `mode`, keeps designs in `designs/`, says `docs/`
/// is critical, ignores `target/` and holds no step to a skill.
fn session(mode: &str) -> Session {
    let session = Session::new("off");
    session.write(
        ".tjentic/config.toml",
        &format!(
            "[review]\ndesign = \"notes:pages\"\ndesign-paths = [\"designs/**\"]\n\
             critical = \"notes:pages\"\ncritical-paths = [\"docs/**\"]\n\n\
             [gates.skills.unread]\nmode = \"off\"\n\n\
             [gates.lanes.code]\nmode = \"{mode}\"\n"
        ),
    );
    session.write(".gitignore", "target/\n");
    session.git(&["add", "."]);
    session.git(&["commit", "--quiet", "--message=Configure"]);
    session
}

fn store(session: &Session) -> Store {
    Store::open(&state(session.root.path())).unwrap()
}

/// `session`'s agent judged `work` at `at` to stay with it on `lane`, where it `ran` on that
/// lane's model already or else restarts.
fn judged(session: &Session, work: Work, lane: Lane, ran: bool, at: DateTime<Utc>) -> Judgement {
    let asker = Handle::new(Client::Claude, CONVERSATION.parse().unwrap());
    let mut judgement = Judgement::ask(asker, work, Call::lane(), at);
    let mut store = store(session);
    Judgements::add(&mut store, &judgement).unwrap();
    let setting = Ladder::default().setting(lane, Client::Claude).clone();
    let answer = Answer {
        place: Place::Here,
        lane,
        reason: Reason::new("why").unwrap(),
    };
    let running = ran.then_some(&setting);
    judgement
        .answer(asker, &Call::lane(), answer, running, &setting, at)
        .unwrap();
    assert!(Judgements::answer(&mut store, &judgement).unwrap());
    judgement
}

fn design() -> Work {
    Work::Task("Design the export".to_owned())
}

/// What the hook says of `tool` with `input` from the main conversation.
fn said(session: &Session, tool: &str, input: &Value) -> Option<Value> {
    let said = session.says(Carrier::Reason, &session.call(None, tool, input))?;
    Some(said["hookSpecificOutput"].clone())
}

fn writes(session: &Session, file: &str) -> Value {
    json!({ "file_path": session.repository().join(file), "content": "x" })
}

fn is_stopped(session: &Session, tool: &str, input: &Value) -> bool {
    said(session, tool, input).is_some_and(|said| said["permissionDecision"] == "deny")
}

#[test]
fn a_design_writes_pages_designs_and_what_git_ignores_and_no_code_in_any_way() {
    let session = session("refuse");
    judged(&session, design(), Lane::L1, true, Utc::now());
    let commit = json!({ "command": "git commit -am x" });

    for (tool, input) in [
        ("Write", writes(&session, "docs/a.md")),
        ("Write", writes(&session, "designs/export/flow.mmd")),
        ("Write", writes(&session, "target/debug/log.txt")),
        (
            "Write",
            json!({ "file_path": session.root.path().join("trial.rs") }),
        ),
        ("Bash", json!({ "command": "cargo build > target/log" })),
        ("Bash", commit.clone()),
    ] {
        assert_eq!(said(&session, tool, &input), None, "{tool} {input}");
    }
    session.write("made.rs", "written by a program no call names");
    for (tool, input) in [
        ("Write", writes(&session, "src/new/export.rs")),
        ("Bash", json!({ "command": "echo x > a.rs" })),
        (
            "apply_patch",
            json!({ "command": "*** Begin Patch\n*** Add File: a.rs\n+x\n*** End Patch" }),
        ),
        ("Bash", commit),
    ] {
        assert!(is_stopped(&session, tool, &input), "{tool} {input}");
    }
}

#[cfg(unix)]
#[test]
fn a_write_through_a_link_counts_as_one_of_the_file_it_leads_to() {
    let session = session("refuse");
    judged(&session, design(), Lane::L1, true, Utc::now());

    for (link, target, expected) in [("a.md", "target/log.rs", false), ("b.md", "b.rs", true)] {
        std::os::unix::fs::symlink(target, session.repository().join(link)).unwrap();
        let write = writes(&session, link);
        assert_eq!(is_stopped(&session, "Write", &write), expected, "{target}");
    }
}

#[test]
fn a_design_commits_its_pages_beside_code_it_leaves_out() {
    let session = session("refuse");
    judged(&session, design(), Lane::L1, true, Utc::now());
    session.write("unfinished.rs", "somebody else's");
    session.write("docs/a.md", "a page");

    for (command, expected) in [
        ("git commit -m x docs/a.md", false),
        ("git add docs && git commit -m x", false),
        ("git commit -m x", false),
        ("git add . && git commit -m x", true),
        ("git add unfinished.rs && git commit -m x", true),
        ("git commit -am x", true),
    ] {
        let commit = json!({ "command": command });
        assert_eq!(is_stopped(&session, "Bash", &commit), expected, "{command}");
    }

    session.git(&["add", "unfinished.rs"]);
    for (command, expected) in [
        ("git commit -m x", true),
        ("git commit -m x docs/a.md", false),
        ("git ls-files -m | xargs git add && git commit -m x", true),
    ] {
        let commit = json!({ "command": command });
        assert_eq!(is_stopped(&session, "Bash", &commit), expected, "{command}");
    }

    // Another repository's files have names of their own.
    session.git(&["rm", "--cached", "--quiet", "unfinished.rs"]);
    session.git(&["init", "--quiet", "../other"]);
    for (file, expected) in [("../other/unfinished.rs", false), ("unfinished.rs", true)] {
        let commit = json!({ "command": format!("git add {file} && git commit -m x") });
        assert_eq!(is_stopped(&session, "Bash", &commit), expected, "{file}");
    }
}

#[test]
fn a_subagent_of_the_client_s_own_is_asked_for_no_judgement() {
    for (mode, decision) in [("refuse", Some("deny")), ("warn", None)] {
        let session = session(mode);
        judged(&session, design(), Lane::L1, true, Utc::now());
        let call = session.call(Some("helper"), "Write", &writes(&session, "a.rs"));

        let said = session.says(Carrier::Reason, &call).unwrap();

        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"].as_str(), decision, "{said}");
        assert!(!said.to_string().contains("`lane`"), "{said}");
        let asked = store(&session).judgements_since(Utc::now() - TimeDelta::hours(1));
        let code = |judgement: &Judgement| matches!(judgement.work(), Work::Code(_));
        assert!(!asked.unwrap().iter().any(code), "{mode}");
    }
}

#[test]
fn code_is_stopped_while_the_last_work_that_stayed_was_judged_for_design_or_review() {
    let code = || Work::Code("Write export.rs".to_owned());
    for (name, work, lane, expected) in [
        ("a design", design(), Lane::L1, true),
        ("a review", design(), Lane::L2, true),
        ("a build", design(), Lane::L4, false),
        ("code its agent judged this hard", code(), Lane::L1, false),
    ] {
        let session = session("refuse");
        let export = writes(&session, "export.rs");
        assert!(!is_stopped(&session, "Write", &export), "nobody judged it");
        // Whatever it did before.
        let before = Utc::now() - TimeDelta::hours(1);
        let other = if expected { Lane::L4 } else { Lane::L1 };
        judged(&session, design(), other, true, before);

        judged(&session, work, lane, true, Utc::now());

        assert_eq!(is_stopped(&session, "Write", &export), expected, "{name}");
    }
}

#[test]
fn a_build_judged_for_a_cheaper_model_counts_once_the_session_restarted_on_it() {
    let session = session("refuse");
    let export = writes(&session, "export.rs");
    let hour = TimeDelta::hours(1);
    judged(&session, design(), Lane::L1, true, Utc::now() - hour);
    let build = |ended| {
        let build = judged(&session, design(), Lane::L4, false, Utc::now());
        let launch = TypedUuid::from_untyped_uuid(Uuid::new_v4());
        let setting = Ladder::default().setting(Lane::L4, Client::Claude).clone();
        let restart = Restart::judged(build.id(), launch, build.asker(), setting);
        let mut store = store(&session);
        store.ask(&restart, Utc::now()).unwrap();
        Restarts::end(&mut store, restart.id(), &ended, Utc::now()).unwrap();
    };

    build(restart::State::Failed("no such model".to_owned()));
    assert!(is_stopped(&session, "Write", &export));

    build(restart::State::Done);
    assert!(!is_stopped(&session, "Write", &export));
}

#[test]
fn calls_stopped_together_are_about_one_judgement_whose_text_comes_once() {
    let session = session("refuse");
    judged(&session, design(), Lane::L1, true, Utc::now());
    let stops = |carrier, file| {
        let call = session.call(None, "Write", &writes(&session, file));
        let said = session.says(carrier, &call).unwrap()["hookSpecificOutput"].clone();
        assert_eq!(said["permissionDecision"], "deny", "{said}");
        said
    };

    // Codex cuts the reason, so the text goes beside it.
    let first = stops(Carrier::Context, "a.rs");
    let second = stops(Carrier::Context, "b.rs");

    let text = first["additionalContext"].as_str().unwrap();
    assert!(text.contains("Choose who does this work"), "{first}");
    assert_eq!(second.get("additionalContext"), None, "{second}");
    let asked: Vec<Judgement> = store(&session)
        .judgements_since(Utc::now() - TimeDelta::hours(1))
        .unwrap()
        .into_iter()
        .filter(|judgement| matches!(judgement.work(), Work::Code(_)))
        .collect();
    let [asked] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(asked.work().to_string(), "Write a.rs");
    for said in [first, second] {
        let reason = said["permissionDecisionReason"].as_str().unwrap();
        assert!(reason.contains(&asked.id().to_string()), "{reason}");
    }
}

#[test]
fn a_gate_set_to_warn_says_so_once_and_off_says_nothing() {
    let warned = session("warn");
    judged(&warned, design(), Lane::L1, true, Utc::now());

    let first = said(&warned, "Write", &writes(&warned, "a.rs")).unwrap();

    assert_eq!(first.get("permissionDecision"), None, "{first}");
    let context = first["additionalContext"].as_str().unwrap();
    assert!(context.contains("was judged L1"), "{context}");
    assert_eq!(said(&warned, "Write", &writes(&warned, "b.rs")), None);

    // A write stopped for a skill first says nothing of it, so the next one does.
    let covered = session("warn");
    judged(&covered, design(), Lane::L1, true, Utc::now());
    covered.write(
        ".tjentic/config.toml",
        "[gates.skills.unread]\nmode = \"refuse\"\n\n[gates.lanes.code]\nmode = \"warn\"\n",
    );
    covered.git(&["add", "."]);
    covered.git(&["commit", "--quiet", "--message=Refuse"]);
    covered.launch(
        vec![covered.skill("sources", &["*.rs"], &[])],
        Answers::Untold,
        None,
    );
    let write = writes(&covered, "a.rs");
    assert!(is_stopped(&covered, "Write", &write));
    let second = said(&covered, "Write", &write).unwrap();
    let context = second["additionalContext"].as_str().unwrap();
    assert!(context.contains("was judged L1"), "{context}");

    let off = session("off");
    judged(&off, design(), Lane::L1, true, Utc::now());
    assert_eq!(said(&off, "Write", &writes(&off, "a.rs")), None);
}
