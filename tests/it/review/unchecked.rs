//! `tj review` under the gate that refuses a file no agent checked against its skills, with the real
//! `tj hook` recording what agents held.

use std::{collections::BTreeSet, fs, io::Write as _, path::PathBuf, process::Stdio};

use serde_json::{Value, json};
use tj::{
    agents::hook::{self, Carrier, Launch},
    domain::{
        client::Client,
        standards::{
            TagName,
            coverage::{Coverage, Keys, Listed},
        },
    },
    skills::{Selected, held::Answers},
};

use super::{Forge, code, commit, git, stderr};

const SETTINGS: &str = ".tjentic/config.toml";
const CONVERSATION: &str = "019a0000-0000-7000-8000-00000000000a";

fn gate(mode: &str) -> String {
    format!("[gates.skills.unchecked]\nmode = \"{mode}\"\n")
}

/// What a session's hook says of a command.
#[derive(Debug, PartialEq)]
enum Said {
    Nothing,
    Stopped(String),
}

impl Forge {
    /// One whose base branch sets the gate to `mode` and selects a plugin with an always-on skill
    /// and one for text files. The pull request changes `app.txt` and `feature.txt`.
    fn gated(mode: &str) -> Self {
        let mut forge = Self::new();
        forge.configure(&gate(mode));
        forge.plugin(
            "sample",
            'b',
            &[
                (
                    "skills/house/SKILL.md",
                    "---\nname: house\nmetadata:\n  always-on: true\n---\nBe kind.",
                ),
                (
                    "skills/text/SKILL.md",
                    "---\nname: text\nmetadata:\n  covers-files: \"**/*.txt\"\n---\nBe brief.",
                ),
            ],
        );
        forge
    }

    /// A session with that plugin's skills.
    fn session(&self) -> Launch {
        let file = self.path().join("text.md");
        fs::write(&file, "---\nname: text\n---\nBe brief.").unwrap();
        let keys = Keys {
            files: vec!["**/*.txt".to_owned()],
            ..Keys::default()
        };
        let coverage = Coverage::parse(keys).unwrap();
        let plugin = TagName::parse("sample").unwrap();
        Launch {
            client: Client::Claude,
            folder: self.checkout(),
            always_on: BTreeSet::from(["sample:house".to_owned()]),
            skills: Selected::new(vec![
                Listed::new(plugin, "text".to_owned(), file, coverage).unwrap(),
            ]),
            answers: Answers::Untold,
            copy_of: None,
        }
    }

    fn checkout(&self) -> PathBuf {
        self.path().join("other")
    }

    /// Check out the pull request's head where sessions run, with `main` as GitHub has it.
    fn check_out(&self) {
        let checkout = self.checkout();
        git(
            &checkout,
            &["fetch", "--quiet", "origin", "main", "refs/pull/7/head"],
        );
        git(&checkout, &["checkout", "--quiet", "--detach", &self.head]);
    }

    /// What the hook of `session` says of `command`.
    fn hook(&self, session: &Launch, command: &str) -> Said {
        let folder = self.path().join("session");
        fs::create_dir_all(&folder).unwrap();
        session.write(&folder).unwrap();
        self.hook_in(command)
    }

    /// As [`Self::hook`], with whatever launch file is there.
    fn hook_in(&self, command: &str) -> Said {
        self.hears(&json!({
            "session_id": CONVERSATION,
            "cwd": self.checkout(),
            "hook_event_name": "PreToolUse",
            "tool_name": "Bash",
            "tool_input": { "command": command },
        }))
    }

    /// What the hook says of `event`.
    fn hears(&self, event: &Value) -> Said {
        let mut child = crate::tj(self.path())
            .args(hook::arguments(
                Carrier::Reason,
                &self.path().join("session"),
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(event.to_string().as_bytes()).unwrap();
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        if output.stdout.is_empty() {
            return Said::Nothing;
        }
        let said: Value = serde_json::from_slice(&output.stdout).unwrap();
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "deny", "{said}");
        Said::Stopped(
            said["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    /// Ship the pull request's head from a session with the plugin's skills, whose agent checks
    /// what it is asked to.
    fn ship(&self) {
        self.check_out();
        let session = self.session();
        assert!(matches!(self.hook(&session, "git push"), Said::Stopped(_)));
        assert_eq!(self.hook(&session, "git push"), Said::Nothing);
    }

    /// Have the pull request merge into `branch`.
    fn onto(&self, branch: &str) {
        for file in ["base-branch", "base-branch-path"] {
            fs::write(self.path().join("gh").join(file), branch).unwrap();
        }
    }

    /// What `tj review` says as it refuses the pull request, with nothing written on GitHub and no
    /// reviewer run.
    fn refusal(&self) -> String {
        let (statuses, comments) = (self.statuses().len(), self.comments().len());
        let calls = self.calls().len();
        let output = self.review(&[]);
        let said = stderr(&output);
        assert_eq!(code(&output), 2, "{said}");
        assert!(said.contains("pull request https://"), "{said}");
        assert_eq!(self.statuses().len(), statuses, "{said}");
        assert_eq!(self.comments().len(), comments, "{said}");
        assert_eq!(self.calls().len(), calls, "{said}");
        said
    }

    /// What `tj review` says as it reviews the pull request, which passes.
    fn passes_review(&self) -> String {
        let output = self.review(&[]);
        let said = stderr(&output);
        assert_eq!(code(&output), 0, "{said}");
        assert_eq!(self.states().last().unwrap(), "success", "{said}");
        said
    }

    /// Replace the pull request with one that sets TJ's settings to `text` and changes nothing else.
    fn propose(&mut self, text: &str) {
        let author = self.author();
        git(&author, &["checkout", "--quiet", "-B", "feature", "main"]);
        commit(&author, &[(SETTINGS, text)], "Settings");
        self.push_head();
    }
}

const UNRECORDED: &str = "\n- app.txt: nothing records this content\n- feature.txt: nothing \
                          records this content\n";

#[test]
fn a_session_without_the_standards_gets_its_pull_request_refused() {
    let forge = Forge::gated("refuse");

    let refusal = forge.refusal();

    assert!(refusal.contains(UNRECORDED), "{refusal}");
    assert!(
        refusal.contains(&format!("check out {}", &forge.head[..7])),
        "{refusal}"
    );
}

#[test]
fn a_session_on_pins_without_the_skill_gets_its_pull_request_refused() {
    let forge = Forge::gated("refuse");
    forge.check_out();
    let mut session = forge.session();
    session.skills = Selected::default();
    assert!(matches!(forge.hook(&session, "git push"), Said::Stopped(_)));
    assert_eq!(forge.hook(&session, "git push"), Said::Nothing);

    let refusal = forge.refusal();

    assert!(
        refusal.contains("\n- app.txt: shipped without sample:text\n"),
        "{refusal}"
    );
}

#[test]
fn a_hook_that_failed_gets_the_pull_request_refused() {
    let forge = Forge::gated("refuse");
    forge.check_out();
    fs::create_dir(forge.path().join("session")).unwrap();
    fs::write(forge.path().join("session/skills.json"), "{").unwrap();
    assert!(matches!(forge.hook_in("git push"), Said::Stopped(_)));

    assert!(forge.refusal().contains(UNRECORDED));
}

#[test]
fn a_write_tj_could_not_read_gets_the_pull_request_refused() {
    let forge = Forge::gated("refuse");
    forge.check_out();
    let session = forge.session();
    // A script TJ never saw the text of writes, commits and pushes.
    assert_eq!(forge.hook(&session, "./release.sh"), Said::Nothing);

    assert!(forge.refusal().contains(UNRECORDED));

    // From that session, the hook stops the review first, and asks for what is lacking.
    let Said::Stopped(said) = forge.hook(&session, "tj review 7") else {
        panic!("the hook lets the review through");
    };
    assert!(said.contains("Be brief."), "{said}");
    assert!(said.contains("\n- app.txt: sample:text\n"), "{said}");
}

#[test]
fn a_skill_lost_to_a_compaction_and_not_read_again_gets_the_pull_request_refused() {
    let forge = Forge::gated("refuse");
    forge.ship();
    let mut forge = forge;
    forge.publish(&[("app.txt", "x = 3\n")]);
    forge.check_out();
    let session = forge.session();
    // The agent writes the file while it has the skill, then loses the skill.
    assert_eq!(
        forge.hook(&session, "echo 'x = 3' > app.txt"),
        Said::Nothing
    );
    let compacted = json!({
        "session_id": CONVERSATION,
        "cwd": forge.checkout(),
        "hook_event_name": "PostCompact",
    });
    assert_eq!(forge.hears(&compacted), Said::Nothing);
    let Said::Stopped(said) = forge.hook(&session, "git push") else {
        panic!("the hook lets the push through");
    };
    assert!(said.contains("Be brief."), "{said}");
    assert!(!said.contains("You neither wrote"), "{said}");

    // The push it stopped ran where no hook asked.
    let refusal = forge.refusal();

    assert!(
        refusal.contains("\n- app.txt: nothing records this content\n"),
        "{refusal}"
    );
    assert!(!refusal.contains("feature.txt"), "{refusal}");
}

#[test]
fn a_session_never_restarted_onto_the_gate_gets_its_pull_request_refused() {
    let forge = Forge::gated("refuse");
    forge.check_out();
    // What an earlier `tj` wrote as it started names no skill that is always on.
    let mut session = forge.session();
    session.always_on.clear();
    assert!(matches!(forge.hook(&session, "git push"), Said::Stopped(_)));
    assert_eq!(forge.hook(&session, "git push"), Said::Nothing);

    let refusal = forge.refusal();

    assert!(
        refusal.contains("\n- app.txt: shipped without sample:house\n"),
        "{refusal}"
    );
}

#[test]
fn a_pull_request_an_agent_checked_is_reviewed_until_a_file_changes() {
    let mut forge = Forge::gated("refuse");
    forge.ship();
    let said = forge.passes_review();
    assert!(!said.contains("recorded"), "{said}");
    assert_eq!(forge.states(), ["pending", "success"]);

    // The base branch merged in leaves each file as it was.
    forge.advance_main(&[("later.txt", "on main\n")]);
    forge.merge_main();
    forge.passes_review();

    forge.publish(&[("feature.txt", "y = 2\n")]);
    let refusal = forge.refusal();
    assert!(
        refusal.contains("\n- feature.txt: nothing records this content\n"),
        "{refusal}"
    );
    assert!(!refusal.contains("app.txt"), "{refusal}");
}

#[test]
fn a_file_the_base_branch_already_holds_as_it_is_needs_no_record() {
    let mut forge = Forge::gated("refuse");
    forge.advance_main(&[("app.txt", "x = 2\n")]);

    let refusal = forge.refusal();

    assert!(refusal.contains("feature.txt"), "{refusal}");
    assert!(!refusal.contains("app.txt"), "{refusal}");
}

#[test]
fn no_agent_s_share_of_the_skills_makes_up_for_another_s() {
    let forge = Forge::gated("refuse");
    forge.check_out();
    for (always_on, skills) in [(true, false), (false, true)] {
        let mut session = forge.session();
        if !always_on {
            session.always_on.clear();
        }
        if !skills {
            session.skills = Selected::default();
        }
        let _ = forge.hook(&session, "git push");
        assert_eq!(forge.hook(&session, "git push"), Said::Nothing);
    }

    let refusal = forge.refusal();

    assert!(refusal.contains("app.txt: shipped without"), "{refusal}");
}

#[test]
fn a_gate_at_warn_lists_the_files_and_reviews_and_one_at_off_says_nothing() {
    let said = Forge::gated("warn").passes_review();
    assert!(said.contains(UNRECORDED), "{said}");
    assert!(said.contains("This review goes ahead"), "{said}");

    let said = Forge::gated("off").passes_review();
    assert!(!said.contains("app.txt"), "{said}");
}

#[test]
fn what_tj_can_not_read_of_the_gate_or_a_skill_refuses_nothing_and_is_said() {
    let said = Forge::gated("sometimes").passes_review();
    assert!(said.contains("[gates.skills.unchecked]"), "{said}");

    let mut forge = Forge::gated("refuse");
    forge.plugin(
        "broken",
        'c',
        &[(
            "skills/odd/SKILL.md",
            "---\nname: odd\nmetadata:\n  always-on: 3\n---\nOdd.",
        )],
    );
    forge.ship();
    let said = forge.passes_review();
    assert!(said.contains("always-on takes true or false"), "{said}");
}

#[test]
fn a_record_that_can_not_be_read_counts_as_missing() {
    for (mode, expected) in [("refuse", 2), ("warn", 0)] {
        let forge = Forge::gated("refuse");
        forge.ship();
        let mut forge = forge;
        if mode == "warn" {
            forge.configure(&gate(mode));
        }
        let records = crate::state(forge.path()).join("skills-checked");
        for folder in fs::read_dir(records).unwrap() {
            let folder = folder.unwrap().path();
            if !folder.is_dir() {
                continue;
            }
            for record in fs::read_dir(folder).unwrap() {
                let record = record.unwrap().path();
                fs::remove_file(&record).unwrap();
                fs::create_dir(record).unwrap();
            }
        }

        let output = forge.review(&[]);

        let said = stderr(&output);
        assert_eq!(code(&output), expected, "{said}");
        assert!(said.contains("\n- app.txt: cannot read "), "{said}");
    }
}

#[test]
fn a_branch_that_loosens_the_gate_does_not_loosen_it_for_what_is_stacked_on_it() {
    let mut forge = Forge::gated("refuse");
    git(&forge.checkout(), &["fetch", "--quiet", "origin"]);
    // The branch below, which the pull request merges into.
    let author = forge.author();
    git(&author, &["checkout", "--quiet", "-b", "below", "main"]);
    forge.base = commit(&author, &[(SETTINGS, &gate("off"))], "Loosen it");
    git(&author, &["push", "--quiet", &forge.bare(), "below"]);
    forge.onto("below");
    forge.write_pull();

    let refusal = forge.refusal();

    assert!(refusal.contains(UNRECORDED), "{refusal}");
}

#[test]
fn a_pull_request_that_only_sets_the_gate_gets_through_whatever_is_wrong_with_it() {
    // Nothing is ever recorded, as with a hook that stops every step that ships.
    let mut forge = Forge::gated("refuse");

    forge.propose(&format!("merge = \"agents\"\n{}", gate("warn")));
    assert!(forge.refusal().contains(SETTINGS));

    forge.propose(&gate("warn"));
    let said = forge.passes_review();
    assert!(
        said.contains("only sets [gates.skills.unchecked]"),
        "{said}"
    );
    let comment = forge.comments().pop().unwrap();
    assert!(
        comment.contains("Not held to `[gates.skills.unchecked]`"),
        "{comment}"
    );

    // A run with no reviewer, since only the base branch was merged in, says so too.
    forge.advance_main(&[("later.txt", "on main\n")]);
    forge.merge_main();
    forge.passes_review();
    let comment = forge.comments().pop().unwrap();
    assert!(comment.contains("no reviewer ran"), "{comment}");
    assert!(
        comment.contains("Not held to `[gates.skills.unchecked]`"),
        "{comment}"
    );

    // Once merged, the fix is reviewed like any other change, and the gate turned up again.
    forge.configure(&gate("warn"));
    forge.publish(&[("app.txt", "x = 4\n")]);
    forge.passes_review();
    forge.propose(&gate("refuse"));
    assert!(forge.passes_review().contains("only sets"));
}

#[test]
fn a_pull_request_that_sets_the_gate_on_another_branch_is_held() {
    let mut forge = Forge::gated("refuse");
    forge.propose(&gate("warn"));
    git(&forge.checkout(), &["fetch", "--quiet", "origin"]);
    let author = forge.author();
    git(&author, &["push", "--quiet", &forge.bare(), "main:release"]);
    forge.onto("release");

    let refusal = forge.refusal();

    assert!(refusal.contains(SETTINGS), "{refusal}");
}

/// What one skill of the plugin each of these files brings.
const FRESH: &str =
    "---\nname: fresh\nmetadata:\n  covers-new-files: \"**/*.txt\"\n---\nStart it well.";
const MARKS: &str =
    "---\nname: marks\nmetadata:\n  covers-text:\n    \"**/*.txt\": [MARK]\n---\nMark it well.";
const TEXT: &str = "---\nname: text\nmetadata:\n  covers-files: \"**/*.txt\"\n---\nBe brief.";
const REPORT: &str = "---\nname: report\nmetadata:\n  covers-moments: report\n---\nReport well.";

/// The skills `said` names, each once, in order.
fn named(said: &str) -> Vec<String> {
    let words = said.split(|char: char| !(char.is_alphanumeric() || char == ':'));
    let names: BTreeSet<&str> = words
        .filter(|word| word.len() > "sample:".len() && word.starts_with("sample:"))
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

/// The line of `said` about the file `name`, after that.
fn about<'a>(said: &'a str, name: &str) -> &'a str {
    let mut lines = said.lines();
    lines
        .find_map(|line| line.strip_prefix(&format!("- {name}: ")))
        .unwrap_or_else(|| panic!("nothing about {name} in {said}"))
}

#[test]
fn one_change_needs_the_same_skills_wherever_tj_is_asked() {
    let mut forge = Forge::new();
    forge.configure(&gate("refuse"));
    let skills = [
        ("fresh", FRESH),
        ("marks", MARKS),
        ("text", TEXT),
        ("report", REPORT),
    ];
    let files = skills.map(|(name, text)| (format!("skills/{name}/SKILL.md"), text));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(file, text)| (file.as_str(), *text))
        .collect();
    forge.plugin("sample", 'b', &files);
    // One mark is there already, so the branch adds another.
    forge.advance_main(&[("app.txt", "x = 1\nMARK\n")]);
    forge.merge_main();
    forge.publish(&[("app.txt", "x = 2\nMARK\nMARK\n")]);
    let keys = |name| match name {
        "fresh" => Keys {
            new_files: vec!["**/*.txt".to_owned()],
            ..Keys::default()
        },
        "marks" => Keys {
            text: [("**/*.txt".to_owned(), vec!["MARK".to_owned()])].into(),
            ..Keys::default()
        },
        "text" => Keys {
            files: vec!["**/*.txt".to_owned()],
            ..Keys::default()
        },
        _ => Keys {
            moments: vec!["report".to_owned()],
            ..Keys::default()
        },
    };
    let listed = skills.map(|(name, text)| {
        let file = forge.path().join(format!("{name}.md"));
        fs::write(&file, text).unwrap();
        let coverage = Coverage::parse(keys(name)).unwrap();
        let plugin = TagName::parse("sample").unwrap();
        Listed::new(plugin, name.to_owned(), file, coverage).unwrap()
    });
    let mut session = forge.session();
    session.skills = Selected::default();
    let mut skilled = forge.session();
    skilled.skills = Selected::new(listed.to_vec());

    // On the main branch, before either file is changed.
    let checkout = forge.checkout();
    git(&checkout, &["fetch", "--quiet", "origin", "main"]);
    git(
        &checkout,
        &["checkout", "--quiet", "--detach", "FETCH_HEAD"],
    );
    let printed = |step: &[&str]| {
        let output = crate::tj(forge.path())
            .args(["skills", "for", "--github-api"])
            .arg(forge.github.api().as_str())
            .args(step)
            .current_dir(&checkout)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        named(&String::from_utf8(output.stdout).unwrap())
    };
    let written = |name: &str, content: &str| {
        let folder = forge.path().join("session");
        fs::create_dir_all(&folder).unwrap();
        skilled.write(&folder).unwrap();
        let said = forge.hears(&json!({
            "session_id": format!("a session that writes {name}"),
            "cwd": checkout,
            "hook_event_name": "PreToolUse",
            "tool_name": "Write",
            "tool_input": { "file_path": checkout.join(name), "content": content },
        }));
        let Said::Stopped(said) = said else {
            panic!("the hook lets it write {name}");
        };
        named(said.split("Their full text").next().unwrap())
    };
    let app = ["sample:marks", "sample:text"];
    let feature = ["sample:fresh", "sample:text"];
    assert_eq!(printed(&["write", "app.txt", "--text", "MARK"]), app);
    assert_eq!(printed(&["create", "feature.txt"]), feature);
    assert_eq!(written("app.txt", "x = 1\nMARK\nMARK\n"), app);
    assert_eq!(written("feature.txt", "y = 1\n"), feature);

    // Once the branch holds both, as it ships and as it is reviewed.
    forge.check_out();
    let Said::Stopped(shipped) = forge.hook(&skilled, "git push") else {
        panic!("the hook lets the push through");
    };
    assert_eq!(named(about(&shipped, "app.txt")), app);
    assert_eq!(named(about(&shipped, "feature.txt")), feature);
    // The same conversation was asked about both files just now.
    assert_eq!(forge.hook(&session, "tj review 7"), Said::Nothing);
    let refusal = forge.refusal();
    assert_eq!(named(about(&refusal, "app.txt")), app);
    assert_eq!(named(about(&refusal, "feature.txt")), feature);
}
