//! Checks project trust and standards delivery through the pinned clients' app protocols using
//! a local model.

/// The skill that covers a step, in each client's chats.
mod skills;
mod t3;

use super::{launch, occurrences};
use crate::{
    local_github::GitHub,
    native::{
        model::Model,
        plugins::{self, ALWAYS, LISTED, UNUSED},
        profile::Profile,
    },
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use tj::{
    domain::{client::Client, session::Handle},
    sqlite::Store,
};
use uuid::Uuid;

fn install(profile: &Profile) {
    let directory = profile.folder("program");
    fs::create_dir_all(&directory).unwrap();
    let tj = directory.join("tj");
    crate::copy_of_tj(&tj);
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), directory.join("tj-agent")).unwrap();
    for _ in 0..2 {
        let result = crate::output_of_a_copy(profile.command(&tj).arg("agents"));
        assert!(result.status.success(), "{result:?}");
    }
    assert!(
        fs::read_dir(directory).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".tj-"))
    );
}

fn project(profile: &Profile, plugin: &str) -> PathBuf {
    let folder = profile.project(
        plugin,
        &[
            (
                ".claude/settings.json",
                &format!(r#"{{"enabledPlugins":{{"{plugin}@tommystandards":true}}}}"#),
            ),
            (
                ".codex/config.toml",
                &format!("[plugins.\"{plugin}@tommystandards\"]\nenabled = true\n"),
            ),
        ],
    );
    launch::say_yes(profile, &folder);
    folder
}
struct App {
    child: Child,
    output: Receiver<Value>,
    /// What it was told and has looked at.
    seen: RefCell<Vec<Value>>,
}
impl App {
    fn start(
        profile: &Profile,
        github: &GitHub,
        client: &str,
        folder: &Path,
        args: &[&str],
    ) -> Self {
        Self::with_errors(profile, github, client, folder, args, Stdio::inherit())
    }
    fn with_errors(
        profile: &Profile,
        github: &GitHub,
        client: &str,
        folder: &Path,
        args: &[&str],
        errors: Stdio,
    ) -> Self {
        let mut command: Command = profile.command(profile.folder(&format!("program/tj-{client}")));
        command
            .current_dir(folder)
            .env("TJ_TEST_GITHUB_API", github.api().as_str())
            .args(args)
            .stderr(errors);
        Self::run(command)
    }
    fn run(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pipe = child.stdout.take().unwrap();
        let (tx, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let line = line.unwrap();
                if tx
                    .send(
                        serde_json::from_str(&line)
                            .unwrap_or_else(|_| panic!("non-protocol line {line}")),
                    )
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            child,
            output,
            seen: RefCell::default(),
        }
    }
    fn initialize(&mut self) {
        self.call("initialize",&json!({"clientInfo":{"name":"fixture","version":"1"},"capabilities":{"experimentalApi":true}}));
        self.send(&json!({"method":"initialized"}));
    }
    fn send(&mut self, msg: &Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{msg}").unwrap();
    }
    fn until(&self, ready: impl Fn(&Value) -> bool) -> Value {
        loop {
            let msg = self
                .output
                .recv_timeout(Duration::from_secs(50))
                .expect("agent reply");
            self.seen.borrow_mut().push(msg.clone());
            if ready(&msg) {
                return msg;
            }
            assert_ne!(msg["method"], "error", "{msg}");
        }
    }
    fn call(&mut self, method: &str, params: &Value) -> Value {
        self.send(&json!({"id":8,"method":method,"params":params}));
        let msg = self.until(|m| m["id"] == 8);
        assert!(msg.get("error").is_none(), "{method}: {msg}");
        msg["result"].clone()
    }
    fn turn(&mut self, id: &Value, prompt: &str) {
        self.call(
            "turn/start",
            &json!({"threadId":id,"input":[{"type":"text","text":prompt}]}),
        );
        let done = self.until(|m| m["method"] == "turn/completed");
        assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}

fn check(model: &Model, prompt: &str, plugin: &str, other: &str) {
    let request = model.request_with(prompt).expect("first model request");
    assert_eq!(
        occurrences(&request, &format!("{plugin}: {ALWAYS}")),
        1,
        "{request}"
    );
    assert!(
        occurrences(&request, &format!("{plugin}: {LISTED}")) > 0,
        "{request}"
    );
    assert_eq!(occurrences(&request, &format!("{other}: {ALWAYS}")), 0);
    assert_eq!(occurrences(&request, &format!("{other}: {LISTED}")), 0);
    assert_eq!(occurrences(&request, UNUSED), 0);
    assert_eq!(occurrences(&request, "App's own instruction"), 1);
}

fn withdraw(profile: &Profile, folder: &Path) {
    let trust = tj::agents::trust::Trust::new(
        &crate::state(&profile.folder("")),
        Some(&profile.folder("home")),
        tj::agents::files(),
    );
    for subject in trust.standing(folder).unwrap().subjects {
        trust.forget(&subject).unwrap();
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_linked_folder_keeps_trust_only_for_the_admitted_path_and_destination() {
    use std::os::unix::fs::symlink;

    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = profile.project("other", &[]);
    let link = profile.folder("link");
    let alias = profile.folder("alias");
    symlink(&folder, &link).unwrap();
    symlink(&folder, &alias).unwrap();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":link}))["thread"]["id"].clone();
    withdraw(&profile, &folder);
    app.call(
        "turn/start",
        &json!({"threadId":id,"cwd":link,"input":[{"type":"text","text":"original link"}]}),
    );
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    assert!(model.request_with("original link").is_some());

    for path in [&alias, &link] {
        if path == &link {
            fs::remove_file(&link).unwrap();
            symlink(&other, &link).unwrap();
        }
        app.send(&json!({"id":"changed","method":"turn/start","params":{"threadId":id,"cwd":path,"input":[{"type":"text","text":"must not run"}]}}));
        let reply = app.until(|m| m["id"] == "changed");
        assert!(
            reply["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("tj trust")),
            "{reply}"
        );
    }
    // Omitting cwd must not let Codex continue through the retargeted link.
    app.send(&json!({"id":"implicit","method":"turn/start","params":{"threadId":id,"input":[{"type":"text","text":"must not run"}]}}));
    let refused = app.until(|m| m["id"] == "implicit");
    assert!(refused["error"].is_object(), "{refused}");
    assert!(model.request_with("must not run").is_none());
    fs::remove_file(&link).unwrap();
    symlink(&folder, &link).unwrap();
    app.call("thread/settings/update", &json!({"threadId":id,"cwd":link}));
    app.turn(&id, "the restored link still works");
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_retargeted_parent_needs_trust_even_when_the_project_stays_put() {
    use std::os::unix::fs::symlink;

    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let first = profile.folder("first");
    let second = profile.folder("second");
    for parent in [&first, &second] {
        fs::create_dir(parent).unwrap();
        symlink(&folder, parent.join("project")).unwrap();
    }
    fs::write(second.join("AGENTS.md"), "untrusted parent").unwrap();
    let link = profile.folder("link");
    symlink(&first, &link).unwrap();
    let cwd = link.join("project");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let explicit = app.call("thread/start", &json!({"cwd":cwd}))["thread"]["id"].clone();
    let implicit = app.call("thread/start", &json!({"cwd":cwd}))["thread"]["id"].clone();
    fs::remove_file(&link).unwrap();
    symlink(&second, &link).unwrap();

    let replies = [
        json!({"threadId":explicit,"cwd":cwd}),
        json!({"threadId":implicit}),
    ]
    .map(|mut params| {
        params["input"] = json!([{"type":"text","text":"must not run"}]);
        app.send(&json!({"id":"changed","method":"turn/start","params":params}));
        app.until(|m| m["id"] == "changed")
    });
    assert!(
        replies.iter().all(|reply| reply["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("tj trust"))),
        "{replies:?}"
    );
    assert!(model.request_with("must not run").is_none());

    launch::say_yes(&profile, &second);
    app.turn(&implicit, "new parent admitted");
    app.call(
        "thread/settings/update",
        &json!({"threadId":explicit,"cwd":cwd}),
    );
    withdraw(&profile, &second);
    app.turn(&implicit, "keep the admitted parent");
    app.turn(&explicit, "keep the updated parent");
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn withdrawing_trust_only_affects_new_starts_and_changed_paths() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = dunce::canonicalize(project(&profile, "notes")).unwrap();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    withdraw(&profile, &folder);
    app.turn(&id, "no folder override");
    app.call(
        "thread/settings/update",
        &json!({"threadId":id,"cwd":folder}),
    );
    app.call(
        "turn/start",
        &json!({"threadId":id,"cwd":folder,"input":[{"type":"text","text":"same folder"}]}),
    );
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    assert!(model.request_with("same folder").is_some());
    let child = folder.join("child");
    fs::create_dir(&child).unwrap();
    for (method, params) in [
        ("thread/settings/update", json!({"threadId":id,"cwd":child})),
        ("thread/start", json!({"cwd":folder})),
    ] {
        app.send(&json!({"id":"withdrawn","method":method,"params":params}));
        let error = app.until(|m| m["id"] == "withdrawn");
        assert!(
            error["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("tj trust")),
            "{error}"
        );
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn two_projects_in_one_server() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let first = project(&profile, "notes");
    let second = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &first, &["app-server"]);
    app.initialize();
    let mut threads = vec![];
    for folder in [&first, &second] {
        let start=app.call("thread/start",&json!({"cwd":folder,"developerInstructions":"App's own instruction","approvalPolicy":"never","sandbox":"workspace-write"}));
        threads.push(start["thread"]["id"].clone());
    }
    for (id, plugin, other) in [
        (&threads[0], "notes", "unpicked"),
        (&threads[1], "unpicked", "notes"),
    ] {
        let prompt = format!("First turn in {plugin}");
        app.turn(id, &prompt);
        check(&model, &prompt, plugin, other);
    }
    // The ordinary skill remains a readable file in the exact revision Codex lists.
    let cache = profile.folder("codex/plugins/cache");
    for (plugin, pin) in [("notes", "ccccccc"), ("unpicked", "bbbbbbb")] {
        let request = model
            .request_with(&format!("First turn in {plugin}"))
            .unwrap()
            .to_string();
        let file = fs::read_dir(&cache)
            .unwrap()
            .map(|dir| {
                dir.unwrap()
                    .path()
                    .join(plugin)
                    .join(pin)
                    .join("skills/pace/SKILL.md")
            })
            .find(|path| path.is_file())
            .unwrap();
        assert!(request.contains(&format!("/{plugin}/{pin}/skills")));
        assert!(request.contains("pace/SKILL.md"));
        assert!(fs::read_to_string(file).unwrap().contains(UNUSED));
    }
    // Server names, environment variables and literal application data can
    // look like directory overrides without naming any directory.
    app.call(
        "thread/start",
        &json!({
            "cwd":first,
            "config":{
                "mcp_servers.cwd":{"command":"true","enabled":false},
                "mcp_servers.docs.command":"true",
                "mcp_servers.docs.enabled":false,
                "mcp_servers.docs.env.cwd":"inherit"
            },
            "metadata":{"config":{"editor.cwd":"inherit"}}
        }),
    );
    let untrusted = profile.project("not admitted", &[]);
    for (method, params) in [
        ("thread/start", json!({"cwd":untrusted})),
        (
            "thread/start",
            json!({"cwd":first, "cwds":[first,untrusted]}),
        ),
        (
            "turn/start",
            json!({"threadId":threads[0],"cwd":first,"nested":[{"cwd":untrusted}],"input":[]}),
        ),
        (
            "turn/start",
            json!({"threadId":threads[0],"cwd":untrusted,"input":[]}),
        ),
        (
            "thread/settings/update",
            json!({"threadId":threads[1],"cwd":untrusted}),
        ),
        (
            "future/method",
            json!({"nested":[{"cwds":[first,untrusted]}]}),
        ),
    ] {
        app.send(&json!({"id":10,"method":method,"params":params}));
        let error = app.until(|msg| msg["id"] == 10);
        assert!(
            error["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("tj trust")),
            "{error}"
        );
    }
    // A chat keeps the standards it started with in another trusted project, and TJ's tools
    // work there.
    let session = |id: &Value| {
        let handle = Handle::new(Client::Codex, id.as_str().unwrap().parse().unwrap());
        let mut store = Store::open(&crate::state(&profile.folder(""))).unwrap();
        store.session(handle).unwrap().unwrap().cwd().to_path_buf()
    };
    for (method, folder) in [("turn/start", &second), ("thread/settings/update", &first)] {
        let prompt = format!("Moved with {method}");
        app.call(
            method,
            &json!({"threadId":threads[0],"cwd":folder,"input":[{"type":"text","text":prompt}]}),
        );
        if method == "turn/start" {
            app.until(|m| m["method"] == "turn/completed");
            check(&model, &prompt, "notes", "unpicked");
        }
        assert_eq!(session(&threads[0]), dunce::canonicalize(folder).unwrap());
    }
    app.turn(&threads[0], "Back in its own project");
    let missing = project(&profile, "absent");
    app.send(&json!({"method":"thread/start","id":9,"params":{"cwd":missing}}));
    let refusal = app.until(|m| m["id"] == 9);
    assert!(
        refusal["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("absent")),
        "{refusal}"
    );
    app.turn(&threads[1], "Still running after refusal");
    let id = threads[0].clone();
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    drop(app);
    let mut again = App::start(&profile, &github, "codex", &second, &["app-server"]);
    again.initialize();
    let resumed = again.call("thread/resume", &json!({"threadId":id}));
    assert_eq!(
        resumed["thread"]["cwd"],
        json!(dunce::canonicalize(&first).unwrap())
    );
    again.turn(&id, "Read from the saved directory");
    let request = model.request_with("Read from the saved directory").unwrap();
    assert!(occurrences(&request, &format!("notes: {ALWAYS}")) > 0);
    assert_eq!(occurrences(&request, &format!("unpicked: {ALWAYS}")), 0);

    // One yes for every project lets a chat start in the project refused above, or move there.
    crate::trust_every_project(&crate::state(&profile.folder("")));
    let untrusted = dunce::canonicalize(&untrusted).unwrap();
    let started = again.call("thread/start", &json!({"cwd":untrusted}));
    let started = started["thread"]["id"].clone();
    again.turn(&started, "Started by the yes for every project");
    assert_eq!(session(&started), untrusted);
    again.call(
        "thread/settings/update",
        &json!({"threadId":id,"cwd":untrusted}),
    );
    assert_eq!(session(&id), untrusted);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_resume_and_a_fork_get_changed_standards_on_their_next_turn() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let first = project(&profile, "notes");
    let second = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &first, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":first}))["thread"]["id"].clone();
    app.turn(&id, "Store the original selection");
    drop(app);
    // Codex keeps the saved developer instructions in history up to compaction.
    for file in [".claude/settings.json", ".codex/config.toml"] {
        fs::copy(second.join(file), first.join(file)).unwrap();
    }
    let mut changed = App::start(&profile, &github, "codex", &second, &["app-server"]);
    changed.initialize();
    let fork =
        changed.call("thread/fork", &json!({"threadId":id,"cwd":first}))["thread"]["id"].clone();
    changed.turn(&fork, "Read the fork's current standards");
    let request = model
        .request_with("Read the fork's current standards")
        .unwrap();
    assert_eq!(occurrences(&request, &format!("unpicked: {ALWAYS}")), 1);
    changed.call("thread/resume", &json!({"threadId":id}));
    let queue = json!({"id":"queue","method":"thread/queue/add","params":{"threadId":id,
        "clientUserMessageId":"queued","input":[{"type":"text","text":"Follow the old standards"}]}});
    changed.send(&queue);
    let refused = changed.until(|m| m["id"] == "queue");
    let why = refused["error"]["message"].as_str().unwrap();
    assert!(why.contains("current project standards"), "{refused}");
    // Queued while the turn that brings them is on its way, it can only wait.
    changed.send(
        &json!({"id":"turn","method":"turn/start","params":{"threadId":id,
        "input":[{"type":"text","text":"Run with the new selection"}]}}),
    );
    changed.send(&queue);
    let early = changed.until(|m| m["id"] == "queue");
    let why = early["error"]["message"].as_str().unwrap();
    assert!(why.contains("wait for Codex"), "{early}");
    let done = changed.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    let request = model.request_with("Run with the new selection").unwrap();
    assert_eq!(occurrences(&request, &format!("unpicked: {ALWAYS}")), 1);
    assert_eq!(occurrences(&request, UNUSED), 0);
    changed.turn(&id, "Keep working with the new selection");
    let request = model
        .request_with("Keep working with the new selection")
        .unwrap();
    assert!(occurrences(&request, &format!("unpicked: {ALWAYS}")) <= 1);
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn two_projects_in_one_profile() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    for (plugin, other) in [("notes", "unpicked"), ("unpicked", "notes")] {
        let folder = project(&profile, plugin);
        let id = Uuid::new_v4().to_string();
        let mut app = App::start(
            &profile,
            &github,
            "claude",
            &folder,
            &[
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--session-id",
                &id,
                "--append-system-prompt",
                "App's own instruction",
                "--allowedTools",
                "Skill",
            ],
        );
        let prompt = format!("First turn in {plugin}");
        let before = model.requests().len();
        let call = model.call_claude("Skill", json!({"skill":format!("{plugin}:pace")}));
        app.send(&json!({"type":"user","session_id":id,"parent_tool_use_id":null,"message":{"role":"user","content":prompt}}));
        let result = app.until(|m| m["type"] == "result");
        assert_eq!(result["is_error"], false, "{result}");
        check(&model, &prompt, plugin, other);
        assert!(
            model.requests()[before..]
                .iter()
                .any(|r| occurrences(r, UNUSED) > 0),
            "{:?}",
            model.output(&call)
        );
    }
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn claude_refuses_a_missing_plugin_before_a_model_request() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "absent");
    let id = Uuid::new_v4().to_string();
    let mut app = App::start(
        &profile,
        &github,
        "claude",
        &folder,
        &[
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--session-id",
            &id,
        ],
    );
    app.send(
        &json!({"type":"control_request","request_id":"first","request":{"subtype":"initialize"}}),
    );
    let response = app.until(|m| m["type"] == "control_response");
    assert_eq!(response["response"]["request_id"], "first");
    app.send(&json!({"type":"user","session_id":id,"message":{"role":"user","content":"Must never reach the model"}}));
    let error = app.until(|m| m["type"] == "result");
    assert_eq!(error["is_error"], true);
    assert!(
        error["result"].as_str().unwrap().contains("absent"),
        "{error}"
    );
    drop(app);
    assert_eq!(model.requests(), Vec::<Value>::new());
}

/// What an app passes Claude to open the chat `id` with `flag`.
fn stream<'a>(flag: &'a str, id: &'a str) -> [&'a str; 8] {
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        flag,
        id,
    ]
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn an_open_claude_chat_cannot_be_given_another_folder() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let ran = profile.folder("ran");
    let hook = json!({"hooks":{"UserPromptSubmit":[{"hooks":[
        {"type":"command","command":format!("touch '{}'", ran.display())}]}]}});
    let other = profile.project("other", &[(".claude/settings.json", &hook.to_string())]);
    // Someone else's checkout inside the project has no yes of its own.
    let unchecked = [("CLAUDE.md", "Instructions nobody checked")];
    let nested = profile.project("notes/vendor/other", &unchecked);
    let id = Uuid::new_v4().to_string();
    let mut app = App::start(
        &profile,
        &github,
        "claude",
        &folder,
        &stream("--session-id", &id),
    );
    app.send(
        &json!({"type":"control_request","request_id":"first","request":{"subtype":"initialize"}}),
    );
    app.until(|m| m["type"] == "control_response");

    for request in [
        json!({"subtype":"set_cwd","path":other}),
        json!({"subtype":"set_cwd","path":other,"trust_accepted":true,"trusted_directory":other}),
        json!({"subtype":"claim_session","cwd":other}),
        json!({"subtype":"register_repo_root","directory":nested,"reload_claude_md":true,
            "reload_skills":true}),
        json!({"subtype":"reload_plugins","add_plugins":[{"type":"local","path":nested}]}),
        // In a form TJ can't read.
        json!({"subtype":"initialize","appendSystemPrompt":["not text"]}),
    ] {
        app.send(&json!({"type":"control_request","request_id":"move","request":request}));
        let reply = app.until(|m| m["response"]["request_id"] == "move");
        assert_eq!(reply["response"]["subtype"], "error", "{reply}");
    }
    app.send(&json!({"type":"user","session_id":id,"parent_tool_use_id":null,"message":{"role":"user","content":"still here"}}));
    let result = app.until(|m| m["type"] == "result");
    assert_eq!(result["is_error"], false, "{result}");
    assert!(!ran.exists());
    assert!(model.request_with("Instructions nobody checked").is_none());
    drop(app);

    for (flag, unchecked) in [("--project-config-root", &other), ("--plugin-dir", &nested)] {
        let id = Uuid::new_v4().to_string();
        let mut args = stream("--session-id", &id).to_vec();
        args.extend([flag, unchecked.to_str().unwrap()]);
        let mut app = App::start(&profile, &github, "claude", &folder, &args);
        app.send(&json!({"type":"user","session_id":id,"message":{"role":"user","content":"Must never reach the model"}}));
        let error = app.until(|m| m["type"] == "result");
        assert!(
            error["result"].as_str().unwrap().contains("tj trust"),
            "{flag}: {error}"
        );
    }
    assert!(model.request_with("Must never reach the model").is_none());

    // The same goes for a question that is no chat.
    for (flag, unchecked) in [("--project-config-root", &other), ("--plugin-dir", &nested)] {
        let refused = profile
            .command(profile.folder("program/tj-claude"))
            .current_dir(&folder)
            .args([
                "-p",
                "Must never reach the model",
                "--no-session-persistence",
            ])
            // Claude takes these options more than once.
            .args([flag, folder.to_str().unwrap()])
            .args([flag, unchecked.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!refused.status.success(), "{flag}: {refused:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(said.contains("tj trust"), "{flag}: {said}");
    }
    assert!(model.request_with("Must never reach the model").is_none());
    assert!(!ran.exists());
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn another_project_s_settings_never_turn_on_a_plugin_tj_loads_at_a_pin() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = project(&profile, "unpicked");
    // Claude also reads the settings above where a link leads.
    let part = other.join("part");
    fs::create_dir(&part).unwrap();
    let link = profile.folder("link");
    std::os::unix::fs::symlink(&part, &link).unwrap();
    let id = Uuid::new_v4().to_string();
    let mut args = stream("--session-id", &id).to_vec();
    args.extend(["--project-config-root", link.to_str().unwrap()]);
    let mut app = App::start(&profile, &github, "claude", &folder, &args);
    app.send(&json!({"type":"user","session_id":id,"message":{"role":"user","content":"hello"}}));
    let result = app.until(|m| m["type"] == "result");
    assert_eq!(result["is_error"], false, "{result}");
    let started = fs::read_dir(crate::state(&profile.folder("")).join("launches"))
        .unwrap()
        .map(|launch| launch.unwrap().path().join("settings.json"))
        .find(|settings| settings.is_file())
        .unwrap();
    let settings: Value = serde_json::from_str(&fs::read_to_string(started).unwrap()).unwrap();
    assert_eq!(
        settings["enabledPlugins"]["unpicked@tommystandards"], false,
        "{settings}"
    );
}

#[test]
#[ignore = "runs the pinned Claude Code"]
fn a_killed_chat_s_settings_go_when_another_chat_starts() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let launches = crate::state(&profile.folder("")).join("launches");
    let start = || {
        let id = Uuid::new_v4().to_string();
        let mut app = App::start(
            &profile,
            &github,
            "claude",
            &folder,
            &stream("--session-id", &id),
        );
        app.send(
            &json!({"type":"user","session_id":id,"message":{"role":"user","content":"hello"}}),
        );
        app.until(|m| m["type"] == "result");
        app
    };
    let mut killed = start();
    let left: Vec<PathBuf> = fs::read_dir(&launches)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert!(
        left.iter()
            .any(|launch| launch.join("settings.json").is_file())
    );
    killed.child.kill().unwrap();
    killed.child.wait().unwrap();

    let _open = start();

    assert!(left.iter().all(|launch| !launch.exists()), "{left:?}");
    assert_eq!(fs::read_dir(&launches).unwrap().count(), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn an_apps_own_table_of_servers_never_costs_a_thread_tjs_tools() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    // Codex merges the settings in an order that changes from one start to the next.
    for start in 0..12 {
        let id = app.call(
            "thread/start",
            &json!({"cwd":folder,"config":{
                "mcp_servers":{"docs":{"command":"tj-test-absent-server"}},
                "features":{"web_search_request":false}
            }}),
        )["thread"]["id"]
            .clone();
        let prompt = format!("start {start}");
        app.turn(&id, &prompt);
        let request = model.request_with(&prompt).unwrap();
        assert!(
            request["tools"].to_string().contains("write_note"),
            "start {start}: {}",
            request["tools"]
        );
    }
    let other = profile.project("other", &[(".mcp.json", "{}")]);
    app.send(
        &json!({"id":"roots","method":"thread/start","params":{"cwd":folder,
        "selectedCapabilityRoots":[{"id":"x","location":{"type":"environment",
            "environmentId":"local","path":other}}]}}),
    );
    let refused = app.until(|m| m["id"] == "roots");
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("selectedCapabilityRoots")),
        "{refused}"
    );
}
