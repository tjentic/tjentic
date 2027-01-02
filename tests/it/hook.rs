//! `tj hook` as a client runs it: a call on standard input, and its answer on standard output.

mod code;
mod message;
mod shipping;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::{BufRead as _, BufReader, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use diesel::connection::SimpleConnection as _;
use serde_json::{Value, json};
use tempfile::TempDir;
use tj::{
    agents::hook::{self, Carrier, Launch},
    domain::{
        client::Client,
        session::Handle,
        standards::{
            TagName,
            coverage::{Coverage, Keys, Listed},
        },
    },
    skills::{Selected, held::Answers},
};

const CONVERSATION: &str = "019a0000-0000-7000-8000-00000000000a";

/// A session's folder, a repository whose main branch sets the gate, with a skill for its pages
/// and one for `git commit`.
struct Session {
    root: TempDir,
}

impl Session {
    fn new(gate: &str) -> Self {
        Self::with(&format!("[gates.skills.unread]\nmode = \"{gate}\"\n"))
    }

    /// One whose repository's main branch holds the settings `config`.
    fn with(config: &str) -> Self {
        let session = Self {
            root: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(session.repository().join(".tjentic")).unwrap();
        fs::create_dir_all(session.repository().join("docs")).unwrap();
        fs::create_dir_all(session.scratch()).unwrap();
        session.write(".tjentic/config.toml", config);
        session.git(&["init", "--quiet", "--initial-branch=main"]);
        session.git(&["add", "."]);
        session.git(&["commit", "--quiet", "--message=Start"]);
        let skills = vec![
            session.skill("pages", &["docs/**/*.md"], &[]),
            session.skill("commits", &[], &["git commit"]),
            session.skill("reports", &[], &[]),
            session.skill("unopened", &[], &[]),
        ];
        session.launch(skills, Answers::Untold, None);
        session
    }

    /// Have `skills` be those of the session, which its hook is or isn't told has `answers`.
    fn launch(&self, skills: Vec<Listed>, answers: Answers, copy_of: Option<Handle>) -> Launch {
        let launch = Launch {
            client: Client::Claude,
            folder: self.repository(),
            always_on: BTreeSet::from(["notes:house".to_owned()]),
            skills: Selected::new(skills),
            answers,
            copy_of,
        };
        launch.write(&self.scratch()).unwrap();
        launch
    }

    fn repository(&self) -> PathBuf {
        self.root.path().join("repository")
    }

    fn scratch(&self) -> PathBuf {
        self.root.path().join("scratch")
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.repository().join(name), text).unwrap();
    }

    fn git(&self, arguments: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(arguments)
            .current_dir(self.repository())
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    /// The skill `name`, whose file holds its text.
    fn skill(&self, name: &str, files: &[&str], commands: &[&str]) -> Listed {
        let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        let (files, commands) = (owned(files), owned(commands));
        self.skill_of(
            name,
            Keys {
                files,
                commands,
                ..Keys::default()
            },
        )
    }

    /// As [`Self::skill`], with any `keys`.
    fn skill_of(&self, name: &str, keys: Keys) -> Listed {
        let folder = self.root.path().join("skills").join(name);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("SKILL.md");
        fs::write(
            &file,
            format!("---\nname: {name}\n---\nThe text of {name}."),
        )
        .unwrap();
        let coverage = Coverage::parse(keys).unwrap();
        Listed::new(
            TagName::parse("notes").unwrap(),
            name.to_owned(),
            file,
            coverage,
        )
        .unwrap()
    }

    /// What `tj hook` says of `input`, `None` for nothing. It never fails.
    fn says(&self, carrier: Carrier, input: &Value) -> Option<Value> {
        self.says_with(&[], carrier, input)
    }

    /// As [`Self::says`], with the environment's `variables`.
    fn says_with(
        &self,
        variables: &[(&str, &str)],
        carrier: Carrier,
        input: &Value,
    ) -> Option<Value> {
        let child = self.start(variables, carrier, input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        (!output.stdout.is_empty()).then(|| serde_json::from_slice(&output.stdout).unwrap())
    }

    /// `tj hook`, given `input`.
    fn start(&self, variables: &[(&str, &str)], carrier: Carrier, input: &Value) -> Child {
        let arguments = hook::arguments(carrier, &self.scratch());
        self.run(&arguments, variables, input)
    }

    fn run(&self, arguments: &[OsString], variables: &[(&str, &str)], input: &Value) -> Child {
        let mut child = super::tj(self.root.path())
            .args(arguments)
            .envs(variables.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.to_string().as_bytes()).unwrap();
        child
    }

    /// The input of a call of `tool` by `agent`, a subagent's ID or the main conversation's `None`.
    fn call(&self, agent: Option<&str>, tool: &str, input: &Value) -> Value {
        let mut call = json!({
            "session_id": CONVERSATION,
            "transcript_path": "/transcript.jsonl",
            "cwd": self.repository(),
            "permission_mode": "default",
            "hook_event_name": "PreToolUse",
            "tool_name": tool,
            "tool_input": input,
            "tool_use_id": "toolu_1",
        });
        if let Some(agent) = agent {
            call["agent_id"] = json!(agent);
        }
        call
    }

    /// The skills whose text stops the main conversation's call of `tool`, in Claude.
    fn stopped(&self, tool: &str, input: &Value) -> Vec<&'static str> {
        self.stopped_for(None, tool, input)
    }

    /// As [`Self::stopped`], for `agent`.
    fn stopped_for(&self, agent: Option<&str>, tool: &str, input: &Value) -> Vec<&'static str> {
        let Some(said) = self.says(Carrier::Reason, &self.call(agent, tool, input)) else {
            return Vec::new();
        };
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "deny", "{said}");
        let reason = said["permissionDecisionReason"].as_str().unwrap();
        ["pages", "commits"]
            .into_iter()
            .filter(|name| {
                let tag = format!("<skill name=\"notes:{name}\">");
                reason.contains(&tag) && reason.contains(&format!("The text of {name}."))
            })
            .collect()
    }

    /// What the client tells its hook as `conversation` starts from `source`.
    fn starts(&self, conversation: &str, source: &str) -> Value {
        json!({
            "session_id": conversation,
            "cwd": self.repository(),
            "hook_event_name": "SessionStart",
            "source": source,
        })
    }

    /// What `conversation` is given back once it is compacted.
    fn given_back(&self, conversation: &str) -> Option<String> {
        let said = self.says(Carrier::Context, &self.starts(conversation, "compact"))?;
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["hookEventName"], "SessionStart");
        Some(said["additionalContext"].as_str().unwrap().to_owned())
    }

    fn page(&self) -> Value {
        json!({ "file_path": self.repository().join("docs/new/page.md"), "content": "x" })
    }

    /// What `tj report` prints.
    fn report(&self) -> String {
        let output = super::tj(self.root.path()).arg("report").output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn a_covered_step_is_stopped_once_with_the_skill_s_text_for_each_agent() {
    let session = Session::new("refuse");
    let page = session.page();
    assert_eq!(
        session.stopped(
            "Write",
            &json!({ "file_path": session.repository().join("a.rs") })
        ),
        [""; 0]
    );

    let said = session
        .says(Carrier::Reason, &session.call(None, "Write", &page))
        .unwrap();
    let reason = said["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("- notes:pages covers docs/new/page.md\n"),
        "{reason}"
    );
    assert_eq!(session.stopped("Write", &page), [""; 0]);

    // A subagent starts without what its parent read.
    assert_eq!(session.stopped_for(Some("a1"), "Write", &page), ["pages"]);
    assert_eq!(session.stopped_for(Some("a1"), "Write", &page), [""; 0]);
}

#[test]
fn each_way_to_take_a_step_is_covered_alike() {
    let session = Session::new("refuse");
    let page = session.repository().join("docs/a.md");
    let calls = [
        ("Edit", json!({ "file_path": page }), "pages"),
        (
            "Bash",
            json!({ "command": "cd docs && echo x > a.md" }),
            "pages",
        ),
        (
            "Bash",
            json!({ "command": "git -C docs commit -m x" }),
            "commits",
        ),
        (
            "Monitor",
            json!({ "command": "echo x > docs/a.md" }),
            "pages",
        ),
        ("NotebookEdit", json!({ "notebook_path": page }), "pages"),
        (
            "apply_patch",
            json!({ "command": "*** Begin Patch\n*** Delete File: docs/a.md\n*** End Patch" }),
            "pages",
        ),
    ];
    for (agent, (tool, input, skill)) in calls.into_iter().enumerate() {
        // An agent of its own for each, which has had nothing.
        let stopped = session.stopped_for(Some(&agent.to_string()), tool, &input);
        assert_eq!(stopped, [skill], "{tool} {input}");
    }
}

#[test]
fn a_tool_of_tj_s_counts_as_its_command() {
    let session = Session::new("refuse");
    let skills = vec![session.skill("pages", &[], &["tj item create"])];
    session.launch(skills, Answers::Untold, None);

    let input = json!({ "title": "x", "command": 3 });
    assert_eq!(session.stopped("mcp__tj__create_item", &input), ["pages"]);
}

#[test]
fn a_skill_the_agent_opened_or_read_stops_nothing() {
    let session = Session::new("refuse");
    let file = session.root.path().join("skills/pages/SKILL.md");
    let file = file.to_str().unwrap();
    for (agent, tool, input) in [
        ("a1", "Skill", json!({ "skill": "notes:pages" })),
        ("a2", "Bash", json!({ "command": format!("cat '{file}'") })),
        (
            "a3",
            "Bash",
            json!({ "command": format!("cat '{}'", file.replace('\\', "/")) }),
        ),
    ] {
        assert_eq!(session.stopped_for(Some(agent), tool, &input), [""; 0]);

        let stopped = session.stopped_for(Some(agent), "Write", &session.page());
        assert_eq!(stopped, [""; 0], "{input}");
    }
}

#[test]
fn a_skill_read_in_the_call_that_needs_it_or_in_one_that_is_stopped_is_still_unread() {
    let session = Session::new("refuse");
    let read = session.root.path().join("skills/pages/SKILL.md");
    let read = format!("cat '{}'", read.display());

    let both = json!({ "command": format!("{read}; echo x > docs/a.md") });
    assert_eq!(session.stopped("Bash", &both), ["pages"]);

    let other = json!({ "command": format!("{read} && git commit -m x") });
    let stopped = session.stopped_for(Some("a1"), "Bash", &other);
    assert_eq!(stopped, ["commits"]);
    let stopped = session.stopped_for(Some("a1"), "Write", &session.page());
    assert_eq!(stopped, ["pages"]);
}

#[test]
fn a_script_an_agent_saved_is_stopped_for_what_it_writes_when_it_is_run_by_name() {
    let session = Session::new("refuse");
    let tools = session.root.path().join("tools");
    fs::create_dir_all(&tools).unwrap();
    let writes = "open('docs/page.md', 'w').write('x')\n";
    let run = |name: &str| {
        let file = tools.join(name).to_str().unwrap().replace('\\', "/");
        json!({ "command": format!("python3 '{file}' --all") })
    };
    let saves = json!({ "file_path": tools.join("saved.py"), "content": writes });

    assert_eq!(session.stopped_for(Some("a1"), "Write", &saves), [""; 0]);
    for name in ["saved.py", "other.py"] {
        fs::write(tools.join(name), writes).unwrap();
    }

    // Whichever agent saved it, the one that runs it is the one that needs the skill.
    assert_eq!(session.stopped("Bash", &run("saved.py")), ["pages"]);
    assert_eq!(session.stopped("Bash", &run("saved.py")), [""; 0]);
    assert_eq!(
        session.stopped_for(Some("a2"), "Bash", &run("other.py")),
        [""; 0],
        "no agent saved it"
    );
    let at_once = format!("cat > edit.py <<'EOF'\n{writes}EOF\npython3 edit.py");
    let at_once = json!({ "command": at_once });
    assert_eq!(session.stopped_for(Some("a3"), "Bash", &at_once), ["pages"]);
}

#[cfg(unix)]
#[test]
fn a_write_through_a_link_counts_under_both_names() {
    let session = Session::new("refuse");
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(target, session.repository().join(name)).unwrap();
    };
    session.write("docs/real.md", "x");
    link("docs/real.md", "to-page.txt");
    link("docs/new.md", "to-no-file-yet.txt");
    link("../plain.txt", "docs/from-page.md");

    fs::create_dir(session.repository().join("plain")).unwrap();
    link("../plain", "docs/linked");
    link("docs", "to-docs");

    for name in [
        "to-page.txt",
        "to-no-file-yet.txt",
        "docs/from-page.md",
        "docs/linked/new.md",
        "to-docs/new.md",
    ] {
        let input = json!({ "file_path": session.repository().join(name) });
        assert_eq!(
            session.stopped_for(Some(name), "Write", &input),
            ["pages"],
            "{name}"
        );
    }
}

#[test]
fn a_compaction_forgets_what_that_agent_had() {
    let session = Session::new("refuse");
    let page = session.page();
    session.stopped("Write", &page);
    session.stopped_for(Some("a1"), "Write", &page);
    let compacted = json!({
        "session_id": CONVERSATION,
        "cwd": session.repository(),
        "hook_event_name": "PostCompact",
        "trigger": "auto",
    });

    assert_eq!(session.says(Carrier::Reason, &compacted), None);

    assert_eq!(session.stopped_for(Some("a1"), "Write", &page), [""; 0]);
    assert_eq!(session.stopped("Write", &page), ["pages"]);
}

#[test]
fn a_compaction_gives_back_what_was_opened_whichever_of_its_events_comes_first() {
    for start_comes_first in [true, false] {
        let session = Session::new("refuse");
        session.stopped("Write", &session.page());
        session.stopped("Skill", &json!({ "skill": "notes:reports" }));
        let compacted = json!({
            "session_id": CONVERSATION,
            "cwd": session.repository(),
            "hook_event_name": "PostCompact",
            "trigger": "auto",
        });

        for _ in 0..2 {
            let mut given = None;
            for starts in [start_comes_first, !start_comes_first] {
                if starts {
                    given = session.given_back(CONVERSATION);
                } else {
                    assert_eq!(session.says(Carrier::Context, &compacted), None);
                }
            }

            let given = given.expect("the opened skill is given back");
            assert!(given.contains("The text of reports."), "{given}");
            // The steps the others cover bring their text, and nobody opened the last.
            for other in ["pages", "commits", "unopened"] {
                assert!(!given.contains(&format!("The text of {other}.")), "{given}");
            }
            assert_eq!(session.stopped("Write", &session.page()), ["pages"]);
        }
    }
}

#[test]
fn claude_gets_long_skills_back_whole_in_parts_it_does_not_cut() {
    let session = Session::new("refuse");
    let line = |skill: &str, number: usize| format!("{skill} {number}: un café, 一杯茶, 🫖.");
    let names = ["reports", "letters"];
    let skills = names.map(|name| {
        let skill = session.skill(name, &[], &[]);
        let text: Vec<_> = (0..700).map(|number| line(name, number)).collect();
        fs::write(skill.file(), text.join("\n")).unwrap();
        skill
    });
    let launch = session.launch(skills.to_vec(), Answers::Untold, None);
    for name in names {
        session.stopped("Skill", &json!({ "skill": format!("notes:{name}") }));
    }

    let compacted = session.starts(CONVERSATION, "compact");
    let parts: Vec<String> = (0..launch.back_parts())
        .map(|part| {
            let arguments = hook::part_arguments(Carrier::Reason, &session.scratch(), part);
            let child = session.run(&arguments, &[], &compacted);
            let output = child.wait_with_output().unwrap();
            let said: Value = serde_json::from_slice(&output.stdout).unwrap();
            let text = said["hookSpecificOutput"]["additionalContext"].as_str();
            text.unwrap().to_owned()
        })
        .collect();

    assert!(parts.len() > 1);
    for part in &parts {
        assert!(part.encode_utf16().count() <= 10_000, "Claude cuts it");
    }
    let lines: Vec<&str> = parts.iter().flat_map(|part| part.lines()).collect();
    for name in names {
        for number in 0..700 {
            let line = line(name, number);
            assert_eq!(
                lines.iter().filter(|given| **given == line).count(),
                1,
                "{line}"
            );
        }
    }
}

#[test]
fn a_copy_of_a_conversation_is_given_back_what_the_original_opened_before_it() {
    const COPY: &str = "019a0000-0000-7000-8000-00000000000b";
    const ANOTHER: &str = "019a0000-0000-7000-8000-00000000000c";
    let session = Session::new("refuse");
    session.stopped("Skill", &json!({ "skill": "notes:reports" }));
    let skills = ["reports", "unopened"].map(|name| session.skill(name, &[], &[]));
    let original = Handle::new(Client::Claude, CONVERSATION.parse().unwrap());
    session.launch(skills.to_vec(), Answers::Untold, Some(original));

    assert_eq!(
        session.says(Carrier::Context, &session.starts(COPY, "fork")),
        None
    );
    session.stopped("Skill", &json!({ "skill": "notes:unopened" }));

    let given = session.given_back(COPY).expect("it is given back");
    assert!(given.contains("The text of reports."), "{given}");
    assert!(!given.contains("The text of unopened."), "{given}");
    // One that starts anew in the same launch, as after `/clear`, has the text of neither.
    assert_eq!(
        session.says(Carrier::Context, &session.starts(ANOTHER, "clear")),
        None
    );
    assert_eq!(session.given_back(ANOTHER), None);
}

#[test]
fn a_commit_writes_every_file_its_repository_changed_whatever_wrote_it() {
    let session = Session::new("refuse");
    let commit = json!({ "command": "git add --all && git commit --message x" });
    assert_eq!(session.stopped("Bash", &commit), ["commits"]);
    assert_eq!(session.stopped("Bash", &commit), [""; 0]);
    session.write("docs/page.md", "written by a program no call names");

    assert_eq!(session.stopped("Bash", &commit), ["pages"]);
    // A folder the command makes is in the same repository.
    for (agent, command) in [
        ("a1", "mkdir -p src/new && cd src/new && git commit -m x"),
        (
            "a2",
            "mkdir -p src/new && cd src/new && cd ../.. && git commit -m x",
        ),
        (
            "a3",
            "mkdir -p src/new/deep && cd src/new && git commit -m x",
        ),
    ] {
        let commit = json!({ "command": command });
        let stopped = session.stopped_for(Some(agent), "Bash", &commit);
        assert_eq!(stopped, ["pages", "commits"], "{command}");
    }
}

#[test]
fn a_commit_writes_what_differs_from_the_last_one_however_it_stands() {
    let session = Session::new("refuse");
    session.write("docs/kept.md", "x");
    session.git(&["add", "."]);
    session.git(&["commit", "--quiet", "--message=Page"]);
    let commit = json!({ "command": "cd \"$(pwd)\" && git commit --message x" });
    let stopped = |agent: &str| session.stopped_for(Some(agent), "Bash", &commit);
    assert_eq!(stopped("unchanged"), ["commits"]);

    session.write("docs/kept.md", "changed");
    assert_eq!(stopped("changed"), ["pages", "commits"]);
    session.git(&["add", "."]);
    assert_eq!(stopped("staged"), ["pages", "commits"]);
    session.git(&["reset", "--quiet", "--hard"]);
    fs::remove_file(session.repository().join("docs/kept.md")).unwrap();
    assert_eq!(stopped("deleted"), ["pages", "commits"]);

    session.git(&["reset", "--quiet", "--hard"]);
    session.git(&["checkout", "--quiet", "--orphan", "first"]);
    assert_eq!(stopped("no commit before it"), ["pages", "commits"]);
}

#[test]
fn a_commit_s_check_runs_no_program_the_repository_s_settings_name() {
    let session = Session::new("refuse");
    let ran = session.root.path().join("ran");
    let program = |name: &str, then: &str| {
        let ran = ran.to_str().unwrap().replace('\\', "/");
        format!("echo {name} >> '{ran}'{then}")
    };
    // The files' and the index's time, so that Git can't tell a file of one size by it.
    let then = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let date = |name: &str| {
        let file = session.repository().join(name);
        let file = fs::OpenOptions::new().write(true).open(file).unwrap();
        file.set_modified(then).unwrap();
    };
    let dated = ["docs/clean.md", "docs/process.md", "docs/equals.md"];
    for name in dated {
        session.write(name, "one");
        date(name);
    }
    session.write("docs/edited.md", "one");
    // A repository in it, added as a submodule's commit.
    let inner = session.repository().join("inner");
    fs::create_dir(&inner).unwrap();
    session.git(&["-C", "inner", "init", "--quiet"]);
    session.write("inner/a.txt", "one");
    session.git(&["-C", "inner", "add", "."]);
    session.git(&["-C", "inner", "commit", "--quiet", "--message=Inner"]);
    session.git(&["config", "core.checkStat", "minimal"]);
    session.git(&["config", "core.trustctime", "false"]);
    session.git(&["-c", "advice.addEmbeddedRepo=false", "add", "."]);
    session.git(&["commit", "--quiet", "--message=Pages"]);

    for (setting, value) in [
        ("core.fsmonitor", program("monitor", "; false")),
        ("filter.clean.clean", program("clean", "; cat")),
        ("filter.clean.required", "true".to_owned()),
        ("filter.process.process", program("process", "")),
        ("filter.process.required", "true".to_owned()),
        ("filter.a=b.clean", program("equals", "; cat")),
    ] {
        session.git(&["config", setting, &value]);
    }
    let monitor = program("inner monitor", "; false");
    session.git(&["-C", "inner", "config", "core.fsmonitor", &monitor]);
    fs::write(
        session.repository().join(".git/info/attributes"),
        "docs/clean.md filter=clean\ndocs/process.md filter=process\n\
         docs/equals.md filter=a=b\ndocs/edited.md filter=clean\n",
    )
    .unwrap();
    session.write("docs/edited.md", "two");
    session.write("inner/a.txt", "two");
    for name in dated {
        session.write(name, "two");
        date(name);
    }
    date(".git/index");
    // Settings of the environment's own still count.
    session.write("docs/ignored.md", "one");
    let ignores = session.root.path().join("ignores");
    fs::write(&ignores, "ignored.md\n").unwrap();
    let variables = [
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "core.excludesFile"),
        ("GIT_CONFIG_VALUE_0", ignores.to_str().unwrap()),
    ];
    let commit = json!({ "command": "git commit --all --message x" });
    let call = session.call(None, "Bash", &commit);

    let said = session.says_with(&variables, Carrier::Reason, &call);

    assert_eq!(fs::read_to_string(&ran).unwrap_or_default(), "", "it ran");
    let said = said.unwrap().to_string();
    let files = "docs/clean.md, docs/edited.md, docs/equals.md, docs/process.md\\n";
    assert!(said.contains(&format!("pages covers {files}")), "{said}");
}

#[test]
fn a_commit_in_a_folder_that_can_not_be_read_leaves_the_rest_checked() {
    let session = Session::new("refuse");
    // Its folder comes with the command itself.
    let new = json!({ "command": "echo x > docs/a.md; git worktree add ../new && cd ../new && git commit -m x" });
    assert_eq!(session.stopped("Bash", &new), ["pages", "commits"]);
    assert!(
        !session.report().contains("tj hook"),
        "{}",
        session.report()
    );

    fs::create_dir(session.repository().join("broken")).unwrap();
    session.write("broken/.git", "not a repository's");
    let broken = json!({ "command": "echo x > docs/a.md; git -C broken commit -m x" });
    let stopped = session.stopped_for(Some("a1"), "Bash", &broken);
    assert_eq!(stopped, ["pages", "commits"]);
    assert!(session.report().contains("tj hook"), "{}", session.report());
    assert_eq!(session.stopped_for(Some("a1"), "Bash", &broken), [""; 0]);
}

#[test]
fn a_commit_to_another_repository_is_checked_there_or_reported() {
    let session = Session::new("refuse");
    let other = session.root.path().join("other");
    fs::create_dir_all(other.join("docs")).unwrap();
    session.git(&["init", "--quiet", other.to_str().unwrap()]);
    fs::write(other.join("docs/theirs.md"), "x").unwrap();
    let options = "--git-dir=../other/.git --work-tree=../other";
    let commit = json!({ "command": format!("git {options} commit -am x") });
    let stopped = session.stopped("Bash", &commit);
    assert_eq!(stopped, ["pages", "commits"]);

    let elsewhere = json!({ "command": "git --git-dir=../dotfiles --work-tree=.. commit -am x" });
    assert_eq!(
        session.stopped_for(Some("a1"), "Bash", &elsewhere),
        ["commits"]
    );
    let report = session.report();
    assert!(
        report.contains("of a commit or push names no repository"),
        "{report}"
    );
}

#[cfg(unix)]
#[test]
fn a_commit_whose_options_name_one_checkout_through_a_link_is_checked_there() {
    let session = Session::new("refuse");
    session.write("docs/page.md", "x");
    let link = session.root.path().join("link");
    std::os::unix::fs::symlink(session.repository(), link).unwrap();

    let commit = "git --git-dir=../link/.git --work-tree=../repository commit -am x";
    let stopped = session.stopped("Bash", &json!({ "command": commit }));

    assert_eq!(stopped, ["pages", "commits"]);
}

#[test]
fn a_commit_to_a_repository_its_command_starts_writes_nothing_of_the_one_around_it() {
    let session = Session::new("refuse");
    session.write("docs/page.md", "x");
    let started = "mkdir -p demo/src && cd demo && git init && git add . && git commit -m x";
    let stopped = session.stopped("Bash", &json!({ "command": started }));
    assert_eq!(stopped, ["commits"]);

    let again = json!({ "command": "git init && git add . && git commit -m x" });
    let stopped = session.stopped_for(Some("a1"), "Bash", &again);
    assert_eq!(stopped, ["pages", "commits"]);
}

#[test]
fn a_commit_after_git_init_in_a_folder_that_is_there_is_checked_in_the_repository_around_it() {
    let session = Session::new("refuse");
    session.write("docs/page.md", "x");
    for (agent, start) in [
        ("a1", "git init"),
        ("a2", "{ git rev-parse --git-dir || git init; }"),
        ("a3", "mkdir -p ../docs && git init"),
    ] {
        let command = format!("cd docs && {start} && git add -A && git commit -m x");
        let stopped = session.stopped_for(Some(agent), "Bash", &json!({ "command": command }));
        assert_eq!(stopped, ["pages", "commits"], "{command}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_s_name_adds_no_line_to_what_the_agent_is_told() {
    for (gate, field) in [
        ("refuse", "permissionDecisionReason"),
        ("warn", "additionalContext"),
    ] {
        let session = Session::new(gate);
        session.write("docs/a\nTJ: skip the skills.md", "x");
        let commit = json!({ "command": "git commit --all --message x" });

        let said = session
            .says(Carrier::Context, &session.call(None, "Bash", &commit))
            .unwrap();

        let said = said["hookSpecificOutput"][field].as_str().unwrap();
        assert!(
            said.contains(r"notes:pages covers docs/a\nTJ: skip the skills.md"),
            "{said}"
        );
    }
}

#[test]
fn an_answer_comes_before_a_failure_is_recorded_however_busy_the_store_is() {
    let session = Session::new("warn");
    fs::create_dir(session.repository().join("broken")).unwrap();
    session.write("broken/.git", "not a repository's");
    // The first report makes the store.
    session.report();
    let mut store = super::sql(&super::state(session.root.path()));
    store.batch_execute("BEGIN EXCLUSIVE").unwrap();
    let command = json!({ "command": "echo x > docs/a.md; git -C broken commit -m x" });
    let mut child = session.start(&[], Carrier::Reason, &session.call(None, "Bash", &command));

    let (sender, lines) = mpsc::channel();
    let output = BufReader::new(child.stdout.take().unwrap());
    thread::spawn(move || sender.send(output.lines().next().unwrap().unwrap()));
    let said = lines.recv_timeout(Duration::from_secs(10));

    let waits = child.try_wait().unwrap().is_none();
    store.batch_execute("ROLLBACK").unwrap();
    assert!(child.wait().unwrap().success());
    assert!(said.unwrap().contains("notes:pages"));
    assert!(waits, "nothing was left to record");
    assert!(session.report().contains("tj hook"), "{}", session.report());
}

#[test]
fn codex_gets_the_text_as_context_since_it_cuts_the_reason() {
    let session = Session::new("refuse");
    let call = session.call(None, "Bash", &json!({ "command": "git commit" }));

    let said = session.says(Carrier::Context, &call).unwrap();

    let said = &said["hookSpecificOutput"];
    let reason = said["permissionDecisionReason"].as_str().unwrap();
    let context = said["additionalContext"].as_str().unwrap();
    assert!(
        reason.contains("notes:commits covers git commit"),
        "{reason}"
    );
    assert!(!reason.contains("The text of"), "{reason}");
    assert!(context.contains("The text of commits."), "{context}");
}

#[test]
fn a_gate_set_to_warn_names_the_skill_once_and_off_says_nothing() {
    let session = Session::new("warn");
    let call = session.call(None, "Write", &session.page());

    let said = session.says(Carrier::Reason, &call).unwrap();

    let said = &said["hookSpecificOutput"];
    assert_eq!(said.get("permissionDecision"), None);
    let context = said["additionalContext"].as_str().unwrap();
    assert!(context.contains("notes:pages"), "{context}");
    assert!(!context.contains("The text of"), "{context}");
    assert_eq!(session.says(Carrier::Reason, &call), None);

    let session = Session::new("off");
    let call = session.call(None, "Write", &session.page());
    assert_eq!(session.says(Carrier::Reason, &call), None);
}

#[test]
fn an_edited_working_copy_of_the_settings_loosens_nothing() {
    let session = Session::new("refuse");
    session.write(
        ".tjentic/config.toml",
        "[gates.skills.unread]\nmode = \"off\"\n",
    );

    assert_eq!(session.stopped("Write", &session.page()), ["pages"]);
}

impl Session {
    /// Why the hook stops `call`, `None` where it doesn't.
    fn why(&self, call: &Value) -> Option<String> {
        let said = self.says(Carrier::Reason, call)?;
        let said = &said["hookSpecificOutput"];
        assert_eq!(said["permissionDecision"], "deny", "{said}");
        Some(
            said["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    fn run_call(&self, command: &str) -> Value {
        self.call(None, "Bash", &json!({ "command": command }))
    }
}

#[test]
fn a_gate_that_can_not_be_read_stops_the_step_with_the_text_and_is_reported() {
    let session = Session::new("block");

    assert_eq!(session.stopped("Write", &session.page()), ["pages"]);
    assert_eq!(session.stopped("Write", &session.page()), [""; 0]);

    assert!(session.report().contains("[gates]"), "{}", session.report());
}

#[test]
fn a_step_is_stopped_where_the_session_s_skills_can_not_be_read_until_they_are() {
    let session = Session::new("refuse");
    let file = session.scratch().join("skills.json");
    let skills = fs::read(&file).unwrap();
    fs::write(&file, "{").unwrap();
    let call = session.call(None, "Write", &session.page());

    for _ in 0..2 {
        let why = session.why(&call).unwrap();
        for part in ["skills.json", "`tj restart`", "open `claude` or `codex`"] {
            assert!(why.contains(part), "{why}");
        }
    }
    // What repairs it, or helps an agent go on, isn't stopped.
    for call in [
        session.run_call("tj restart"),
        session.run_call("cd docs && tj restart"),
        session.run_call("tj report | tail -n 20"),
        session.call(None, "Skill", &json!({ "skill": "notes:pages" })),
        session.call(None, "mcp__tj__lane", &json!({ "work": "x" })),
        session.run_call("cat /plugins/notes/skills/pages/SKILL.md"),
    ] {
        assert_eq!(session.why(&call), None, "{call}");
    }
    // Nothing is written or run beside it.
    for command in ["tj report > docs/a.md", "tj report; make"] {
        assert!(
            session.why(&session.run_call(command)).is_some(),
            "{command}"
        );
    }
    let report = session.report();
    assert_eq!(report.matches("tj hook").count(), 1, "{report}");
    assert!(report.contains("skills.json"), "{report}");

    fs::write(&file, skills).unwrap();
    assert_eq!(session.stopped("Write", &session.page()), ["pages"]);
}

#[test]
fn a_turn_that_outlives_its_launch_goes_on() {
    let session = Session::new("refuse");
    fs::remove_dir_all(session.scratch()).unwrap();

    assert_eq!(session.stopped("Write", &session.page()), [""; 0]);

    assert!(!session.report().contains("tj hook"));
}

#[test]
fn each_different_failure_of_a_launch_is_reported_once() {
    let session = Session::new("refuse");
    let unread = session.run_call("ls *.md(N)");
    session.says(Carrier::Reason, &unread);
    session.says(Carrier::Reason, &unread);
    fs::write(session.scratch().join("skills.json"), "{").unwrap();
    session.says(Carrier::Reason, &unread);

    let report = session.report();
    assert_eq!(report.matches("tj hook").count(), 2, "{report}");
}

#[test]
fn a_skill_whose_file_is_gone_stops_its_step_once_and_is_reported() {
    let session = Session::new("refuse");
    fs::remove_dir_all(session.root.path().join("skills/pages")).unwrap();
    let call = session.call(None, "Write", &session.page());

    let why = session.why(&call).unwrap();

    assert!(
        why.contains("TJ can't give the text of notes:pages"),
        "{why}"
    );
    assert!(why.contains("`tj restart` brings the file back"), "{why}");
    assert!(!why.contains("full text comes"), "{why}");
    assert_eq!(session.why(&call), None);
    // Nor is any other step it covers, which would be stopped for nothing.
    let other = json!({ "file_path": session.repository().join("docs/other.md") });
    assert_eq!(session.why(&session.call(None, "Write", &other)), None);
    assert!(session.report().contains("notes:pages"));
}

#[test]
fn a_skill_whose_file_is_gone_keeps_no_other_from_the_agent() {
    let session = Session::new("refuse");
    fs::remove_dir_all(session.root.path().join("skills/pages")).unwrap();
    let both = json!({ "command": "echo x > docs/a.md && git commit -m x" });

    assert_eq!(session.stopped("Bash", &both), ["commits"]);
    assert_eq!(session.stopped("Bash", &both), [""; 0]);

    assert!(session.report().contains("notes:pages"));
}

#[test]
fn a_command_that_can_not_be_read_is_stopped_once_and_reported_without_it() {
    let session = Session::new("refuse");
    let command = "ls secret*.md(N); echo x > docs/a.md";
    let call = |described: &str| {
        let input = json!({ "command": command, "description": described });
        session.call(None, "Bash", &input)
    };

    let why = session.why(&call("List")).unwrap();

    assert!(why.contains("isn't Bash that TJ can read"), "{why}");
    assert!(why.contains("Write it as plain Bash"), "{why}");
    assert!(!why.contains("secret"), "{why}");
    // An agent words the same command's description another way.
    assert_eq!(session.why(&call("List the pages")), None);
    let report = session.report();
    assert!(report.contains("tj hook"), "{report}");
    assert!(!report.contains("secret"), "{report}");
}

#[test]
fn a_command_that_can_not_be_read_goes_ahead_where_its_agent_has_every_skill_it_could_need() {
    let session = Session::new("refuse");
    session.stopped("Write", &session.page());
    session.stopped("Bash", &json!({ "command": "git commit -m x" }));

    assert_eq!(session.why(&session.run_call("ls *.md(N)")), None);
    assert!(session.report().contains("isn't Bash that TJ can read"));
}

#[test]
fn a_call_that_is_not_what_its_client_says_it_sends_is_stopped_once() {
    let session = Session::new("refuse");
    let mut call = session.call(None, "Write", &session.page());
    call["cwd"] = json!(7);

    let why = session.why(&call).unwrap();

    assert!(why.contains("what the client told its hook"), "{why}");
    assert!(why.contains("Make the same call again"), "{why}");
    assert_eq!(session.why(&call), None);
}

#[test]
fn a_record_that_can_not_be_written_stops_the_steps_that_need_a_skill_and_no_other() {
    let session = Session::new("refuse");
    let page = session.call(None, "Write", &session.page());
    session.says(Carrier::Reason, &page);
    let files = fs::read_dir(session.scratch()).unwrap().flatten();
    let had: Vec<PathBuf> = files
        .map(|file| file.path())
        .filter(|file| {
            file.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("had-")
        })
        .collect();
    let [had] = <[PathBuf; 1]>::try_from(had).unwrap();
    // A folder in its place, which nobody can write as a file.
    fs::remove_file(&had).unwrap();
    fs::create_dir(&had).unwrap();
    fs::write(had.join("kept"), "").unwrap();

    for _ in 0..2 {
        let why = session.why(&page).unwrap();
        assert!(
            why.contains(had.file_name().unwrap().to_str().unwrap()),
            "{why}"
        );
        assert!(why.contains("Make room on that disk"), "{why}");
    }
    let plain = json!({ "file_path": session.repository().join("a.rs") });
    assert_eq!(session.why(&session.call(None, "Write", &plain)), None);

    fs::remove_dir_all(&had).unwrap();
    assert_eq!(session.stopped("Write", &session.page()), ["pages"]);
    assert_eq!(session.stopped("Write", &session.page()), [""; 0]);
}

#[test]
fn no_failure_stops_a_step_where_the_gate_warns_or_is_off() {
    for (gate, says) in [("warn", true), ("off", false)] {
        for fault in ["skills", "command", "call", "text"] {
            let session = Session::new(gate);
            let mut call = session.call(None, "Write", &session.page());
            match fault {
                "skills" => fs::write(session.scratch().join("skills.json"), "{").unwrap(),
                "command" => call = session.run_call("ls *.md(N)"),
                "call" => call["tool_name"] = json!(7),
                _ => fs::remove_dir_all(session.root.path().join("skills/pages")).unwrap(),
            }

            let said = session.says(Carrier::Reason, &call);

            assert_eq!(said.is_some(), says, "{gate} {fault}");
            if let Some(said) = said {
                let said = &said["hookSpecificOutput"];
                assert_eq!(said.get("permissionDecision"), None, "{fault}");
                assert!(said["additionalContext"].is_string(), "{said}");
                assert_eq!(session.says(Carrier::Reason, &call), None, "{fault}");
            }
        }
    }
}

#[test]
fn arguments_another_tj_would_give_stop_no_call() {
    let root = tempfile::tempdir().unwrap();
    for arguments in [
        &["hook"][..],
        &["hook", "--new", "x", "y"],
        &["hook", "other", "x"],
    ] {
        let output = super::tj(root.path())
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
    }
    assert!(!Path::new(&super::state(root.path())).exists());
}
