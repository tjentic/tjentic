//! The skill that covers a step, put in front of the model before the step in a chat an app opens
//! through `tj-claude` or `tj-codex`.

use super::{
    super::{
        super::{client::Client, plugins::codex_file},
        occurrences,
        skills::{
            LAST, PHRASE, REPORTS_LAST, UNOPENED_LAST, WAYS, check_heard, github, project,
            publish_ways,
        },
    },
    App, Model, Profile, install,
};
use crate::local_github::GitHub;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// A user of an app whose project's skills cover its pages.
struct User {
    model: Model,
    github: GitHub,
    profile: Profile,
    page: PathBuf,
    project: PathBuf,
}

impl User {
    fn new() -> Self {
        let model = Model::start();
        let profile = Profile::new(&model);
        install(&profile);
        let project = project(&profile);
        Self {
            page: project.join("docs/page.md"),
            model,
            github: github(),
            profile,
            project,
        }
    }

    fn open(&self, client: &str, args: &[&str]) -> App {
        App::start(&self.profile, &self.github, client, &self.project, args)
    }

    /// Checks that `call`, the first to write the page, was stopped with the covering skill's whole
    /// text.
    fn check_stopped(&self, call: &str) {
        let answer = self.model.output(call).expect("an answer to the call");
        assert!(
            answer.contains("notes:pages covers docs/page.md"),
            "{answer}"
        );
        assert!(!self.page.exists());
        assert_eq!(self.most_given(), Some(1), "{answer}");
    }

    /// Checks that `call`, made once the skill was given, wrote the page and gave nothing again.
    fn check_written(&self, call: &str) {
        let answer = self.model.output(call);
        assert!(self.page.exists(), "{answer:?}");
        assert_eq!(self.most_given(), Some(1), "the skill is given once");
    }

    /// The most times one request to the model holds the skill's last line.
    fn most_given(&self) -> Option<usize> {
        let requests = self.model.requests();
        let given = requests.iter().map(|request| occurrences(request, LAST));
        given.max()
    }

    /// Checks that the model got the opened skill whole with `prompt`, which followed a compaction,
    /// and not the one nobody opened.
    fn check_given_back(&self, prompt: &str) {
        let request = self
            .model
            .request_with(prompt)
            .expect("the prompt is asked");
        assert_eq!(occurrences(&request, REPORTS_LAST), 1, "{request}");
        assert_eq!(occurrences(&request, UNOPENED_LAST), 0);
    }

    fn write_with_claude(&self) -> String {
        let page = json!({"file_path": self.page, "content": "x"});
        self.model.call_claude("Write", page)
    }

    fn write_with_codex(&self) -> String {
        let command = json!({"cmd": "echo x > docs/page.md"});
        self.model.call_codex(None, "exec_command", command)
    }
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn a_claude_chat_stops_a_covered_step_once_with_the_whole_skill() {
    let user = User::new();
    let id = Uuid::new_v4();
    let session = id.to_string();
    let mut args = vec!["-p", "--input-format", "stream-json", "--verbose"];
    args.extend(["--output-format", "stream-json", "--allowedTools=Write"]);
    args.extend(["--session-id", &session]);
    let mut app = user.open("claude", &args);
    let mut ask = |prompt: &str| {
        let call = user.write_with_claude();
        user.model.only_when_asked(prompt);
        app.send(
            &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
            "message":{"role":"user","content":prompt}}),
        );
        let done = app.until(|message| message["type"] == "result");
        assert_eq!(done["is_error"], false, "{done}");
        call
    };

    user.check_stopped(&ask("Write the page."));
    user.check_written(&ask("Write it again."));
    // The project's own hook ran beside TJ's.
    let seen = std::fs::read_to_string(user.project.join("seen")).unwrap();
    assert_eq!(seen.lines().count(), 2);
}

/// Opens a thread as an app does, by `method`, with every call allowed.
fn thread(app: &mut App, method: &str, folder: &Path, id: Option<&Value>) -> Value {
    let mut params = json!({});
    if let Some(id) = id {
        params["threadId"] = id.clone();
    }
    thread_with(app, method, folder, params)
}

/// As [`thread`], with `params` of the app's own.
fn thread_with(app: &mut App, method: &str, folder: &Path, mut params: Value) -> Value {
    params["cwd"] = json!(folder);
    params["approvalPolicy"] = json!("never");
    params["sandbox"] = json!("danger-full-access");
    app.call(method, &params)["thread"]["id"].clone()
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_stops_a_covered_step_once_with_the_whole_skill_after_it_is_resumed_too() {
    let user = User::new();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    let ask = |app: &mut App, prompt: &str| {
        let call = user.write_with_codex();
        user.model.only_when_asked(prompt);
        app.turn(&id, prompt);
        call
    };

    user.check_stopped(&ask(&mut app, "Write the page."));
    user.check_written(&ask(&mut app, "Write it again."));

    // Resumed while it is open, then after a compaction, which drops the skill.
    thread(&mut app, "thread/resume", &user.project, Some(&id));
    app.call("thread/compact/start", &json!({"threadId":id}));
    app.until(|message| message["method"] == "turn/completed");
    std::fs::remove_file(&user.page).unwrap();
    user.check_stopped(&ask(&mut app, "Write it once more."));
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_call_that_names_its_own_folder_is_checked_there() {
    let user = User::new();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    let command = json!({"cmd": "echo x > page.md", "workdir": user.project.join("docs")});
    let call = user.model.call_codex(None, "exec_command", command);
    user.model.only_when_asked("Write the page.");

    app.turn(&id, "Write the page.");

    user.check_stopped(&call);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_runs_the_app_s_own_hook_beside_tj_s_however_the_app_writes_it() {
    let user = User::new();
    let seen = user.project.join("app-seen");
    let hook = json!([{"hooks": [
        {"type": "command", "command": format!("echo call >> '{}'", seen.display())},
    ]}]);
    // Codex names and hashes the app's hook, and the app trusts it by those.
    let group = format!(
        "hooks.PreToolUse=[{{hooks=[{{type=\"command\",command={}}}]}}]",
        hook[0]["hooks"][0]["command"]
    );
    let mut plain = user.profile.command("codex");
    plain.current_dir(&user.project);
    plain.args(["-c", &group, "app-server"]);
    let mut plain = App::run(plain);
    plain.initialize();
    let listed = plain.call("hooks/list", &json!({"cwds": [user.project]}));
    let listed = &listed["data"][0]["hooks"][0];
    let hash = listed["currentHash"].as_str().unwrap();
    let hash = hash.split('/').next().unwrap();
    let state = json!({listed["key"].as_str().unwrap(): {"trusted_hash": hash}});
    drop(plain);

    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    for (at, config) in [
        json!({"hooks": {"PreToolUse": hook, "state": state}}),
        json!({"hooks": {"state": state}, "hooks.PreToolUse": hook}),
    ]
    .into_iter()
    .enumerate()
    {
        let params = json!({"config": config});
        let id = thread_with(&mut app, "thread/start", &user.project, params);
        let prompt = format!("Write the page, {at}.");
        let call = user.write_with_codex();
        user.model.only_when_asked(&prompt);

        app.turn(&id, &prompt);

        user.check_stopped(&call);
        let calls = std::fs::read_to_string(&seen).unwrap_or_default();
        assert_eq!(calls.lines().count(), at + 1, "{config}");
    }
}

/// Pins `notes` at `commit`, where its skills are `skills`, each covering the folder of its name.
fn pin(github: &GitHub, commit: char, skills: &[&str]) {
    let commit = commit.to_string().repeat(40);
    let skills: Vec<(String, String)> = skills
        .iter()
        .map(|name| {
            let text = format!(
                "---\nname: {name}\ndescription: Use for {name}.\nmetadata:\n  \
                 covers-files: \"{name}/**\"\n---\nThe text of {name}.\n"
            );
            (format!("skills/{name}/SKILL.md"), text)
        })
        .collect();
    let manifest = (".codex-plugin/plugin.json", r#"{"name": "notes"}"#);
    let files = skills.iter().map(|(path, text)| (&**path, &**text));
    let files: Vec<_> = [manifest].into_iter().chain(files).collect();
    github.marketplace(&commit, &[("notes", &commit)]);
    github.publish("notes", &commit, &files, &[]);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_resumed_while_it_is_open_gets_the_skills_of_the_new_pin() {
    let user = User::new();
    pin(&user.github, 'a', &["docs"]);
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    let write = |app: &mut App, prompt: &str, file: &str| {
        let command = json!({"cmd": format!("mkdir -p plans && echo x > {file}")});
        let call = user.model.call_codex(None, "exec_command", command);
        user.model.only_when_asked(prompt);
        app.turn(&id, prompt);
        user.model.output(&call).unwrap()
    };
    write(&mut app, "Write a plan.", "plans/first.md");
    assert!(user.project.join("plans/first.md").exists());

    pin(&user.github, 'b', &["plans"]);
    thread(&mut app, "thread/resume", &user.project, Some(&id));

    let answer = write(&mut app, "Write another.", "plans/second.md");
    assert!(
        answer.contains("notes:plans covers plans/second.md"),
        "{answer}"
    );
    write(&mut app, "Write a page.", "docs/page.md");
    assert!(user.page.exists(), "the new pin has no skill for pages");

    pin(&user.github, 'c', &[]);
    thread(&mut app, "thread/resume", &user.project, Some(&id));
    app.call("thread/compact/start", &json!({"threadId":id}));
    app.until(|message| message["method"] == "turn/completed");
    write(&mut app, "Write a third.", "plans/third.md");
    assert!(user.project.join("plans/third.md").exists());
    let report = user.profile.tj(&user.project, &["report"]);
    let report = String::from_utf8(report.stdout).unwrap();
    assert!(report.contains("No reports"), "{report}");
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_that_opened_without_a_hook_reports_the_skills_it_can_not_check() {
    let user = User::new();
    pin(&user.github, 'a', &[]);
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    app.turn(&id, "Say hello.");

    pin(&user.github, 'b', &["docs"]);
    thread(&mut app, "thread/resume", &user.project, Some(&id));

    let report = user.profile.tj(&user.project, &["report"]);
    let report = String::from_utf8(report.stdout).unwrap();
    assert!(report.contains("opened without TJ's hook"), "{report}");
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn a_claude_chat_has_the_skill_it_opened_again_after_it_is_resumed_and_compacts() {
    let user = User::new();
    let id = Uuid::new_v4();
    let session = id.to_string();
    let open = |how: &str| {
        let mut args = vec!["-p", "--input-format", "stream-json", "--verbose"];
        args.extend(["--output-format", "stream-json", "--allowedTools=Skill"]);
        args.extend([how, &session]);
        user.open("claude", &args)
    };
    let ask = |app: &mut App, prompt: &str| {
        app.send(
            &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
            "message":{"role":"user","content":prompt}}),
        );
        let done = app.until(|message| message["type"] == "result");
        assert_eq!(done["is_error"], false, "{done}");
    };
    let mut app = open("--session-id");
    user.model
        .call_claude("Skill", json!({"skill": "notes:reports"}));
    user.model.only_when_asked("Open the skill.");
    ask(&mut app, "Open the skill.");
    drop(app);

    let mut app = open("--resume");
    for prompt in ["Say hello.", "Say it again."] {
        ask(&mut app, "/compact");
        ask(&mut app, prompt);
        user.check_given_back(prompt);
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_and_its_copy_have_the_skill_it_opened_again_after_each_compacts() {
    let user = User::new();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    app.turn(&id, "Say hello first.");
    let request = user.model.request_with("Say hello first.").unwrap();
    let file = codex_file(&request, "reports");
    let read = json!({"cmd": format!("cat '{file}'")});
    user.model.call_codex(None, "exec_command", read);
    user.model.only_when_asked("Open the skill.");
    app.turn(&id, "Open the skill.");
    drop(app);

    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let compacts = |app: &mut App, id: &Value, prompt: &str| {
        app.call("thread/compact/start", &json!({"threadId":id}));
        app.until(|message| message["method"] == "turn/completed");
        app.turn(id, prompt);
        user.check_given_back(prompt);
    };
    thread(&mut app, "thread/resume", &user.project, Some(&id));
    for prompt in ["Say hello.", "Say it again."] {
        compacts(&mut app, &id, prompt);
    }
    let copy = thread(&mut app, "thread/fork", &user.project, Some(&id));
    app.turn(&copy, "Say it as a copy.");
    compacts(&mut app, &copy, "Say it as a compacted copy.");
}

/// A user whose project's skills each say in another way when they load.
fn user_of_ways() -> User {
    let user = User::new();
    publish_ways(&user.github);
    let changed = "x\nAt high water.\n";
    std::fs::write(user.project.join("docs/first.md"), changed).unwrap();
    user
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn a_claude_chat_has_each_way_a_skill_loads_bring_its_text_first() {
    let user = user_of_ways();
    let id = Uuid::new_v4();
    let session = id.to_string();
    let mut args = vec!["-p", "--input-format", "stream-json", "--verbose"];
    args.extend(["--output-format", "stream-json", "--allowedTools=Bash"]);
    args.extend(["--session-id", &session]);
    let mut app = user.open("claude", &args);
    let mut ask = |prompt: &str, call: &str| {
        user.model.only_when_asked(prompt);
        app.send(
            &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
            "message":{"role":"user","content":prompt}}),
        );
        let done = app.until(|message| message["type"] == "result");
        assert_eq!(done["is_error"], false, "{done}");
        user.model.output(call).expect("an answer to the call")
    };

    for way in &WAYS {
        let call = way.take(Client::Claude, &user.model);
        let answer = ask(&format!("Take the step for {}.", way.skill), &call);
        way.check_stopped(&user.model, &answer);
    }
    let prompt = format!("So {PHRASE} it stop?");
    ask(&prompt, &WAYS[0].take(Client::Claude, &user.model));
    check_heard(&user.model, &prompt);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_codex_chat_has_each_way_a_skill_loads_bring_its_text_first() {
    let user = user_of_ways();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);

    for way in &WAYS {
        let call = way.take(Client::Codex, &user.model);
        let prompt = format!("Take the step for {}.", way.skill);
        user.model.only_when_asked(&prompt);
        app.turn(&id, &prompt);
        let answer = user.model.output(&call).expect("an answer to the call");
        way.check_stopped(&user.model, &answer);
    }
    let prompt = format!("So {PHRASE} it stop?");
    app.turn(&id, &prompt);
    check_heard(&user.model, &prompt);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_message_queued_in_a_codex_chat_brings_its_skill_s_text() {
    let user = user_of_ways();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    let first = "Look around.";
    let look = json!({"cmd": "ls docs"});
    let call = user.model.call_codex(None, "exec_command", look);
    user.model.only_when_asked(first);
    let running = user.model.hold_after(&call);
    app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":first}]}),
    );
    let queued = format!("So {PHRASE} it stop?");
    app.call(
        "thread/queue/add",
        &json!({"threadId":id,"clientUserMessageId":"queued",
            "input":[{"type":"text","text":queued}]}),
    );

    drop(running);

    for _ in 0..2 {
        app.until(|message| message["method"] == "turn/completed");
    }
    check_heard(&user.model, &queued);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_message_that_joins_a_codex_chat_s_running_turn_brings_its_skill_s_text() {
    let user = user_of_ways();
    let mut app = user.open("codex", &["app-server"]);
    app.initialize();
    let id = thread(&mut app, "thread/start", &user.project, None);
    let first = "Look around.";
    let look = json!({"cmd": "ls docs"});
    let call = user.model.call_codex(None, "exec_command", look);
    user.model.only_when_asked(first);
    let running = user.model.hold_after(&call);
    let started = app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":first}]}),
    );
    let joining = format!("So {PHRASE} it stop?");
    app.call(
        "turn/steer",
        &json!({"threadId":id,"expectedTurnId":started["turn"]["id"],
            "input":[{"type":"text","text":joining}]}),
    );

    drop(running);

    app.until(|message| message["method"] == "turn/completed");
    check_heard(&user.model, &joining);
}
