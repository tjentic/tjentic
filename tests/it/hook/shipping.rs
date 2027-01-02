//! `tj hook` before a call that ships files: what it asks of the agent, and what it records.

use std::{collections::BTreeSet, fs, path::Path, process::Command};

use serde_json::{Value, json};
use tj::{
    agents::hook::Carrier,
    domain::{forge::Oid, standards::content::Content},
    gates::skills::unchecked::records::Records,
};

use super::{CONVERSATION, Session};

const PAGE: &str = "docs/page.md";

/// The settings that set the gate on unchecked files to `mode`, and leave the one before a step off.
fn gate(mode: &str) -> String {
    format!("[gates.skills.unread]\nmode = \"off\"\n[gates.skills.unchecked]\nmode = \"{mode}\"\n")
}

fn bash(command: &str) -> Value {
    json!({ "command": command })
}

impl Session {
    /// A session whose repository is a clone, on a branch of its own.
    fn on_a_branch(config: &str) -> Self {
        let session = Self::with(config);
        let origin = session.root.path().join("origin.git");
        let origin = origin.to_str().unwrap();
        session.git(&["clone", "--quiet", "--bare", ".", origin]);
        session.git(&["remote", "add", "origin", origin]);
        session.git(&["fetch", "--quiet", "origin"]);
        session.git(&["remote", "set-head", "origin", "main"]);
        session.git(&["checkout", "--quiet", "-b", "work"]);
        session
    }

    /// Commit `text` to the file `name`, out of the hook's sight.
    fn commit(&self, name: &str, text: &str) {
        self.write(name, text);
        self.git(&["add", "."]);
        self.git(&["commit", "--quiet", "--message=Change"]);
    }

    /// What stops `agent`'s `command`, if anything does.
    fn refused(&self, agent: Option<&str>, command: &str) -> Option<String> {
        let said = self.says(Carrier::Reason, &self.call(agent, "Bash", &bash(command)))?;
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "deny", "{said}");
        Some(
            said["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    /// The skills each agent that shipped the file `name`, as the last commit holds it, held.
    fn shipments(&self, name: &str) -> Vec<Vec<String>> {
        let blob = Command::new("git")
            .args(["rev-parse", &format!("HEAD:{name}")])
            .current_dir(self.repository())
            .output()
            .unwrap();
        let blob = Oid::parse(String::from_utf8(blob.stdout).unwrap().trim()).unwrap();
        let records = Records::of(&crate::state(self.root.path()));
        let shipments = records.shipments(&Content::new(name.to_owned(), blob));
        let held = |skills: BTreeSet<String>| skills.into_iter().collect();
        shipments.unwrap().into_iter().map(held).collect()
    }
}

#[test]
fn an_agent_that_holds_the_skills_ships_what_it_wrote_with_no_stop() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.stopped("Skill", &json!({ "skill": "notes:pages" }));
    session.stopped(
        "Write",
        &json!({ "file_path": session.repository().join(PAGE) }),
    );
    session.commit(PAGE, "x");

    assert_eq!(session.refused(None, "git push"), None);

    assert_eq!(session.shipments(PAGE), [["notes:house", "notes:pages"]]);
}

#[test]
fn a_file_the_agent_neither_wrote_nor_committed_is_asked_about_once_until_it_changes() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    session.commit("docs/other.md", "x");
    session.commit("notes.txt", "x");

    let refusal = session.refused(None, "git push").expect("it is stopped");
    assert!(
        refusal.contains("\n- docs/page.md: notes:pages\n"),
        "{refusal}"
    );
    assert!(refusal.contains("\n- notes.txt\n"), "{refusal}");
    assert!(refusal.contains("The text of pages."), "{refusal}");
    assert_eq!(session.shipments(PAGE), Vec::<Vec<String>>::new());

    assert_eq!(session.refused(None, "git push"), None);
    for file in [PAGE, "docs/other.md", "notes.txt"] {
        assert_eq!(session.shipments(file), [["notes:house", "notes:pages"]]);
    }
    // It is recorded, so nobody is asked again.
    assert_eq!(session.refused(Some("a1"), "git push"), None);

    session.commit(PAGE, "changed where no hook saw it");
    let refusal = session.refused(None, "git push").expect("it is stopped");
    assert!(
        refusal.contains("\n- docs/page.md: notes:pages"),
        "{refusal}"
    );
    assert!(!refusal.contains("other.md"), "{refusal}");
    assert!(!refusal.contains("The text of"), "{refusal}");
    assert_eq!(session.refused(None, "git push"), None);
    assert_eq!(session.shipments(PAGE).len(), 1);
}

#[test]
fn a_call_that_commits_and_ships_is_stopped_once_for_everything_it_lacks() {
    let session = Session::on_a_branch(
        "[gates.skills.unread]\nmode = \"refuse\"\n[gates.skills.unchecked]\nmode = \"refuse\"\n",
    );
    session.commit("notes.txt", "x");
    session.write(PAGE, "x");
    let command = "git add . && git commit -m x && git push";

    let refusal = session.refused(None, command).expect("it is stopped");

    assert_eq!(
        refusal.matches("The text of pages.").count(),
        1,
        "{refusal}"
    );
    assert!(refusal.contains("\n- notes.txt"), "{refusal}");
    assert_eq!(session.refused(None, command), None);
}

#[test]
fn a_branch_with_more_files_than_one_message_names_is_asked_about_in_turns() {
    let session = Session::on_a_branch(&gate("refuse"));
    for number in 0..101 {
        session.write(&format!("docs/{number:03}.md"), "x");
    }
    session.commit(PAGE, "x");

    let refusal = session.refused(None, "git push").expect("it is stopped");
    assert!(
        refusal.contains("TJ names 2 more the next time."),
        "{refusal}"
    );
    assert!(!refusal.contains("docs/100.md"), "{refusal}");

    let refusal = session.refused(None, "git push").expect("it is stopped");
    assert!(
        refusal.contains("\n- docs/100.md: notes:pages\n"),
        "{refusal}"
    );
    assert!(!refusal.contains("docs/099.md"), "{refusal}");
    assert_eq!(session.refused(None, "git push"), None);
    assert_eq!(session.shipments("docs/100.md").len(), 1);
}

#[test]
fn what_an_agent_ships_at_warn_without_a_skill_is_recorded_again_once_it_has_it() {
    let session = Session::on_a_branch(&gate("warn"));
    assert_eq!(session.refused(None, &format!("echo x > {PAGE}")), None);
    session.commit(PAGE, "x");
    let push = session.call(None, "Bash", &bash("git push"));
    assert!(session.says(Carrier::Reason, &push).is_some());
    assert_eq!(session.says(Carrier::Reason, &push), None);
    assert_eq!(session.shipments(PAGE), [["notes:house"]]);

    session.stopped("Skill", &json!({ "skill": "notes:pages" }));
    assert_eq!(session.says(Carrier::Reason, &push), None);

    assert_eq!(
        session.shipments(PAGE),
        [vec!["notes:house"], vec!["notes:house", "notes:pages"]]
    );
}

#[test]
fn another_s_change_to_a_file_shipped_at_warn_without_a_skill_is_asked_about() {
    let session = Session::on_a_branch(&gate("warn"));
    assert_eq!(session.refused(None, &format!("echo x > {PAGE}")), None);
    session.commit(PAGE, "x");
    let push = session.call(None, "Bash", &bash("git push"));
    assert!(session.says(Carrier::Reason, &push).is_some());
    session.commit(PAGE, "changed where no hook saw it");
    session.stopped("Skill", &json!({ "skill": "notes:pages" }));

    let said = session.says(Carrier::Reason, &push).expect("a warning");

    let warning = said["hookSpecificOutput"]["additionalContext"].as_str();
    assert!(warning.unwrap().contains("\n- docs/page.md"), "{said}");
    assert_eq!(session.shipments(PAGE), Vec::<Vec<String>>::new());
}

#[test]
fn a_checkout_shipped_from_two_of_its_folders_is_asked_about_once() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");

    let refusal = session.refused(None, "git push && cd docs && tj review 7");

    let refusal = refusal.expect("it is stopped");
    assert_eq!(refusal.matches("- docs/page.md").count(), 1, "{refusal}");
}

#[test]
fn a_call_that_ships_from_two_checkouts_says_which_files_are_in_which() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    let other = session.root.path().join("other");
    let other = other.to_str().unwrap();
    session.git(&["worktree", "add", "--quiet", "-b", "other", other, "main"]);
    fs::write(Path::new(other).join("notes.txt"), "x").unwrap();
    session.git(&["-C", other, "add", "."]);
    session.git(&["-C", other, "commit", "--quiet", "--message=Change"]);

    let refusal = session.refused(None, &format!("git push; cd '{other}'; git push"));

    let refusal = refusal.expect("it is stopped");
    for (folder, file) in [(session.repository(), PAGE), (other.into(), "notes.txt")] {
        let folder = dunce::canonicalize(folder).unwrap();
        let list = format!("Check these files in {}:\n- {file}", folder.display());
        assert!(refusal.contains(&list), "{list}: {refusal}");
    }
}

#[test]
fn a_file_whose_mode_alone_changed_is_not_asked_about() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    session.git(&["push", "--quiet", "origin", "HEAD:main"]);
    session.git(&["update-index", "--chmod=+x", PAGE]);
    session.git(&["commit", "--quiet", "--message=Change"]);

    assert_eq!(session.refused(None, "git push"), None);
}

#[test]
fn a_subagent_of_the_client_s_own_is_not_taken_to_hold_the_always_on_skills() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    assert!(session.refused(Some("a1"), "git push").is_some());
    assert_eq!(session.refused(Some("a1"), "git push"), None);
    assert_eq!(session.shipments(PAGE), [["notes:pages"]]);

    // The session's own agent holds them, so it is asked.
    assert!(session.refused(None, "git push").is_some());
    assert_eq!(session.refused(None, "git push"), None);

    let held = vec!["notes:house".to_owned(), "notes:pages".to_owned()];
    assert!(session.shipments(PAGE).contains(&held));
}

#[test]
fn what_was_committed_on_a_local_main_branch_is_asked_about_too() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.git(&["checkout", "--quiet", "main"]);
    session.commit(PAGE, "x");
    session.git(&["checkout", "--quiet", "-B", "work"]);

    let refusal = session.refused(None, "git push").expect("it is stopped");

    assert!(refusal.contains("docs/page.md"), "{refusal}");
}

#[test]
fn an_agent_that_lost_a_skill_to_a_compaction_is_given_it_again_before_it_ships() {
    for event in ["PostCompact", "SessionStart"] {
        let session = Session::on_a_branch(&gate("refuse"));
        session.stopped("Skill", &json!({ "skill": "notes:pages" }));
        let commit = format!("echo x > {PAGE}; git add .; git commit -m x");
        assert_eq!(session.refused(None, &commit), None);
        session.commit(PAGE, "x");
        let mut compacted = session.starts(CONVERSATION, "compact");
        compacted["hook_event_name"] = json!(event);
        session.says(Carrier::Context, &compacted);

        let refusal = session.refused(None, "git push").expect("it is stopped");

        assert!(refusal.contains("The text of pages."), "{event}: {refusal}");
        // It wrote the file, which it isn't asked to check.
        assert!(!refusal.contains("You neither wrote"), "{event}: {refusal}");
        assert_eq!(session.refused(None, "git push"), None, "{event}");
        assert_eq!(session.shipments(PAGE).len(), 1, "{event}");
    }
}

#[test]
fn each_way_to_ship_is_asked_about_alike() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    let review = "tj review 7 --lane L4 --reason 'a small fix'";
    for (agent, command) in [
        ("a1", "git push -u origin work"),
        ("a2", "git add . && git commit -m x && git push"),
        ("a3", review),
        ("a4", "cd docs && /elsewhere/tj review 7"),
    ] {
        assert!(session.refused(Some(agent), command).is_some(), "{command}");
    }

    // Codex cuts the reason, so it gets the text and the files beside it.
    session.commit("notes.txt", "x");
    let call = session.call(Some("a5"), "Bash", &bash(review));
    let said = session.says(Carrier::Context, &call).unwrap();
    let said = &said["hookSpecificOutput"];
    assert_eq!(said["permissionDecision"], "deny");
    let text = said["additionalContext"].as_str().unwrap();
    assert!(text.contains("The text of pages."), "{text}");
    assert!(text.contains("\n- notes.txt"), "{text}");
    let reason = said["permissionDecisionReason"].as_str().unwrap();
    assert!(!reason.contains("notes.txt"), "{reason}");

    assert_eq!(session.refused(Some("a6"), "gh pr create --fill"), None);
}

#[test]
fn a_branch_that_only_sets_the_gate_is_never_asked_about() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(".tjentic/config.toml", &gate("warn"));
    assert_eq!(session.refused(None, "git push"), None);

    session.commit(
        ".tjentic/config.toml",
        &format!("merge = \"agents\"\n{}", gate("warn")),
    );
    assert!(session.refused(None, "git push").is_some());
}

#[test]
fn a_gate_at_warn_names_what_is_lacking_once_and_off_says_nothing() {
    let session = Session::on_a_branch(&gate("warn"));
    session.commit(PAGE, "x");
    let push = session.call(None, "Bash", &bash("git push"));

    let said = session.says(Carrier::Reason, &push).expect("a warning");

    let said = &said["hookSpecificOutput"];
    assert_eq!(said.get("permissionDecision"), None);
    let warning = said["additionalContext"].as_str().unwrap();
    assert!(
        warning.contains("\n- docs/page.md: notes:pages"),
        "{warning}"
    );
    assert!(!warning.contains("The text of"), "{warning}");
    assert_eq!(session.says(Carrier::Reason, &push), None);
    // A skill only named was never read, and a file only named was never checked.
    assert_eq!(session.shipments(PAGE), Vec::<Vec<String>>::new());

    let session = Session::on_a_branch(&gate("off"));
    session.commit(PAGE, "x");
    let push = session.call(None, "Bash", &bash("git push"));
    assert_eq!(session.says(Carrier::Reason, &push), None);
    assert_eq!(session.shipments(PAGE), Vec::<Vec<String>>::new());
}

#[test]
fn a_launch_an_earlier_tj_wrote_ships_without_its_always_on_skills() {
    let session = Session::on_a_branch(&gate("refuse"));
    let file = session.scratch().join("skills.json");
    let mut launch: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    launch.as_object_mut().unwrap().remove("always_on").unwrap();
    fs::write(file, launch.to_string()).unwrap();
    session.commit(PAGE, "x");

    assert!(session.refused(None, "git push").is_some());
    assert_eq!(session.refused(None, "git push"), None);

    assert_eq!(session.shipments(PAGE), [["notes:pages"]]);
}

#[test]
fn a_hook_that_can_not_tell_what_ships_lets_the_call_through_and_records_nothing() {
    let session = Session::on_a_branch(&gate("refuse"));
    session.commit(PAGE, "x");
    session.git(&["remote", "set-head", "origin", "--delete"]);

    assert_eq!(session.refused(None, "git push"), None);

    assert_eq!(session.shipments(PAGE), Vec::<Vec<String>>::new());
    assert!(session.report().contains("ships"), "{}", session.report());
}
