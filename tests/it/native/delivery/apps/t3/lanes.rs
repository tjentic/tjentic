//! Work judged in a chat of each pinned client: the chat T3 Code moves onto its lane, the copy T3
//! Code makes for it, and the subagent that does it.

use super::{App, Model, Profile, endpoint, install, plugins, project};
use crate::{
    local_github::GitHub,
    native::{client::Client, model::occurrences},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use tj::{
    domain::session::{Handle, restart::ports::Restarts as _},
    sqlite::Store,
};
use uuid::Uuid;

/// What is said before any work is judged.
const SAID: &str = "What is the parser for?";
/// The work.
const TASK: &str = "Read the parser";
const CLIENTS: [Client; 2] = [Client::Claude, Client::Codex];

/// A chat in the T3 thread `sender`.
struct Chat<'a> {
    model: &'a Model,
    client: Client,
    profile: Profile,
    github: GitHub,
    folder: PathBuf,
    /// Its relay, until T3 Code closes that.
    app: Option<App>,
    id: Value,
    /// The app's servers, as each client is given them.
    servers: Value,
    /// What T3 Code was asked to do.
    asked: Receiver<Value>,
    /// Whether another process than this test's is the app.
    in_app: bool,
}

impl<'a> Chat<'a> {
    /// One where something was said, whose app gives TJ its tools.
    fn open(model: &'a Model, client: Client) -> Self {
        Self::shown(model, client, true, false)
    }

    /// The same, whose app gives TJ its tools when `open_to_tj`, and is another process `in_app`.
    fn shown(model: &'a Model, client: Client, open_to_tj: bool, in_app: bool) -> Self {
        let profile = Profile::new(model);
        install(&profile);
        let folder = project(&profile, "notes");
        let (mut servers, asked) = endpoint();
        if !open_to_tj {
            servers = json!({"shell_environment_policy.set.T3CODE_THREAD_ID": "sender"});
        }
        let mut chat = Self {
            model,
            client,
            profile,
            github: plugins::github(),
            folder,
            app: None,
            id: Value::Null,
            servers,
            asked,
            in_app,
        };
        chat.starts();
        chat
    }

    /// Start it, and say something in it.
    fn starts(&mut self) {
        match self.client {
            Client::Claude => {
                self.id = json!(Uuid::new_v4());
                self.app = Some(self.claude("--session-id", &[]));
            }
            Client::Codex => {
                let mut app = self.codex();
                let started = app.call("thread/start", &self.thread());
                self.id = started["thread"]["id"].clone();
                self.app = Some(app);
            }
        }
        self.turn(SAID, &Value::Null);
    }

    /// Its relay, given `arguments`.
    fn relay(&self, arguments: &[&str]) -> App {
        let program = self
            .profile
            .folder(&format!("program/tj-{}", self.client.name()));
        let mut command = if self.in_app {
            // Not a shell, which TJ takes for what the app starts its clients in.
            let mut app = self.profile.command("perl");
            app.args(["-e", "system @ARGV"]).arg(program);
            app
        } else {
            self.profile.command(program)
        };
        command
            .current_dir(&self.folder)
            .env("TJ_TEST_GITHUB_API", self.github.api().as_str())
            .env("T3CODE_THREAD_ID", "sender")
            .args(arguments);
        if arguments.contains(&"--resume") {
            command.env("CLAUDE_CODE_RESUME_INTERRUPTED_TURN", "1");
        }
        App::run(command)
    }

    /// The relay of its Claude, which opens it with `flag` and `more`.
    fn claude(&self, flag: &str, more: &[&str]) -> App {
        let server = &self.servers["mcp_servers.t3-code"];
        let servers = if server.is_null() {
            json!({"mcpServers": {}})
        } else {
            json!({"mcpServers": {"t3-code": {
                "type": "http", "url": server["url"], "headers": server["http_headers"]}}})
        };
        let servers = servers.to_string();
        let mut arguments = vec![
            "-p",
            "--input-format",
            "stream-json",
            "--verbose",
            "--output-format",
            "stream-json",
            "--permission-mode",
            "bypassPermissions",
            flag,
            self.id.as_str().unwrap(),
            "--mcp-config",
            &servers,
        ];
        arguments.extend(more);
        self.relay(&arguments)
    }

    /// The relay of its Codex, with no thread open.
    fn codex(&self) -> App {
        let mut app = self.relay(&["app-server"]);
        app.initialize();
        app
    }

    /// What T3 Code opens its Codex thread with.
    fn thread(&self) -> Value {
        json!({"cwd": self.folder, "config": self.servers, "approvalPolicy": "never",
            "sandbox": "danger-full-access"})
    }

    /// Open it again as T3 Code does for a message on another model, which `selection` gives.
    fn moves(&mut self, selection: &Value) {
        let on = selection["model"].as_str().unwrap();
        match self.client {
            Client::Claude => {
                self.app = None;
                let effort = selection["options"]["effort"].as_str().unwrap();
                self.app = Some(self.claude("--resume", &["--model", on, "--effort", effort]));
            }
            Client::Codex => {
                let mut thread = self.thread();
                thread["threadId"] = self.id.clone();
                thread["model"] = json!(on);
                self.app.as_mut().unwrap().call("thread/resume", &thread);
            }
        }
    }

    /// Close it with its client's process, and open it again.
    fn reopens(&mut self) {
        self.app = None;
        self.app = Some(match self.client {
            Client::Claude => self.claude("--resume", &[]),
            Client::Codex => {
                let mut app = self.codex();
                let mut thread = self.thread();
                thread["threadId"] = self.id.clone();
                app.call("thread/resume", &thread);
                app
            }
        });
    }

    /// Go on in the copy of it that T3 Code makes.
    fn copies(&mut self) {
        match self.client {
            Client::Claude => {
                let id = self.id.as_str().unwrap();
                let name = format!("{id}.jsonl");
                let mut projects = fs::read_dir(self.profile.folder("claude/projects")).unwrap();
                let saved = projects
                    .find_map(|project| {
                        let file = project.unwrap().path().join(&name);
                        file.is_file().then_some(file)
                    })
                    .unwrap();
                let copy = Uuid::new_v4().to_string();
                let said = fs::read_to_string(&saved).unwrap().replace(id, &copy);
                fs::write(saved.with_file_name(format!("{copy}.jsonl")), said).unwrap();
                self.id = json!(copy);
            }
            Client::Codex => {
                let mut thread = self.thread();
                thread["threadId"] = self.id.clone();
                let app = self.app.as_mut().unwrap();
                self.id = app.call("thread/fork", &thread)["thread"]["id"].clone();
            }
        }
    }

    /// Send `prompt`, with the model and effort of `selection`, which Codex is given each turn.
    fn turn(&mut self, prompt: &str, selection: &Value) {
        let app = self.app.as_mut().unwrap();
        match self.client {
            Client::Claude => {
                let ended = super::claude::turn(app, &self.id, prompt);
                assert_eq!(ended["is_error"], false, "{ended}");
            }
            Client::Codex => {
                let mut turn = json!({"threadId": self.id,
                    "input": [{"type": "text", "text": prompt}]});
                if let Some(effort) = selection["options"].get("reasoningEffort") {
                    turn["effort"] = effort.clone();
                    turn["model"] = selection["model"].clone();
                }
                app.call("turn/start", &turn);
                let done = app.until(|m| m["method"] == "turn/completed");
                assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
            }
        }
    }

    /// Have its agent call TJ's tool `name` in a turn that `prompt` starts: what it is told.
    fn calls(&mut self, name: &str, prompt: &str, arguments: Value) -> String {
        let call = self.model.call_tj(name, arguments);
        self.model.only_when_asked(prompt);
        self.turn(prompt, &Value::Null);
        self.model
            .output(&call)
            .unwrap_or_else(|| panic!("no answer to {name}"))
    }

    /// Have its agent judge `work`, and give `answer`: what it is told.
    fn judges(&mut self, work: &str, mut answer: Value) -> String {
        let said = self.calls("lane", "Judge the work.", json!({"work": work}));
        answer["judgement"] = judgement(&said);
        answer["reason"] = json!("an inventory");
        self.calls("lane", "Now answer.", answer)
    }

    /// Have an agent run `command` in its shell next: the call.
    fn shell(&self, command: &str) -> String {
        match self.client {
            Client::Claude => self.model.call_claude("Bash", json!({"command": command})),
            Client::Codex => {
                let command = json!({"cmd": command});
                self.model.call_codex(None, "exec_command", command)
            }
        }
    }

    /// Have its agent run `tj restart`: what it is told.
    fn restarts_itself(&mut self) -> String {
        let tj = self.profile.folder("program/tj");
        let call = self.shell(&format!("'{}' restart", tj.display()));
        self.model.only_when_asked("Restart.");
        self.turn("Restart.", &Value::Null);
        self.model.output(&call).expect("no answer to tj restart")
    }

    /// Have a person run `tj restart` for it: what they are told.
    fn is_restarted(&self) -> String {
        let id = self.id.as_str().unwrap();
        let told = self.profile.tj(&self.folder, &["restart", id]);
        [told.stderr, told.stdout]
            .map(|said| String::from_utf8(said).unwrap())
            .concat()
    }

    /// Have the project select `plugin` alone.
    fn selects(&self, plugin: &str) {
        self.selects_instead("notes", plugin);
    }

    /// Have the project select `plugin` in place of `old`.
    fn selects_instead(&self, old: &str, plugin: &str) {
        for file in [".claude/settings.json", ".codex/config.toml"] {
            let file = self.folder.join(file);
            let own = fs::read_to_string(&file).unwrap();
            let selected = own.replace(&format!("{old}@"), &format!("{plugin}@"));
            fs::write(file, selected).unwrap();
        }
    }

    /// Have its project's main branch hold `config` as TJ's settings.
    fn commits(&self, config: &str) {
        let file = self.folder.join(".tjentic/config.toml");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, config).unwrap();
        for arguments in [
            &["add", ".tjentic"][..],
            &[
                "-c",
                "user.name=A",
                "-c",
                "user.email=a@example.com",
                "commit",
                "-qm",
                "Set it",
            ],
        ] {
            let mut git = self.profile.command("git");
            let committed = git.args(arguments).current_dir(&self.folder).status();
            assert!(committed.unwrap().success());
        }
    }

    /// Have the app put it on L6 while its client runs, and say `prompt`.
    fn goes_clerical(&mut self, prompt: &str) {
        let selection = self.clerical();
        if matches!(self.client, Client::Claude) {
            let effort = &selection["options"]["effort"];
            let app = self.app.as_mut().unwrap();
            for request in [
                json!({"subtype": "set_model", "model": selection["model"]}),
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": effort}}),
            ] {
                let id = format!("app-{}", Uuid::new_v4());
                app.send(&json!({"type": "control_request", "request_id": id, "request": request}));
                let answer = app.until(|m| m["response"]["request_id"] == *id);
                assert_eq!(answer["response"]["subtype"], "success", "{answer}");
            }
        }
        self.turn(prompt, &selection);
    }

    /// What the app was told that only TJ's own requests cause.
    fn leaked(&self) -> Vec<Value> {
        let app = self.app.as_ref().unwrap();
        let mut told = app.seen.take();
        told.extend(app.output.try_iter());
        told.retain(|said| match self.client {
            Client::Claude => {
                let answers = said["response"]["request_id"].as_str();
                answers.is_some_and(|id| !id.starts_with("app-"))
            }
            Client::Codex => {
                let unloads = said["params"]["status"]["type"] == "notLoaded";
                unloads || (said["method"].is_null() && said["id"] != 8)
            }
        });
        told
    }

    /// Have the agent that does [`TASK`] write the file `name`, and work on until what this
    /// returns is dropped: the call that writes, and that.
    fn works(&self, name: &str) -> (String, Sender<()>) {
        let call = self.shell(&format!("touch {name}"));
        self.model.only_when_asked(TASK);
        let held = self.model.hold_after(&call);
        (call, held)
    }

    /// What T3 Code was asked next.
    fn asked(&self) -> Value {
        self.asked
            .recv_timeout(Duration::from_secs(5))
            .expect("T3 Code was asked")
    }

    /// The model selection of L6 in T3 Code.
    fn clerical(&self) -> Value {
        let (instance, model, option) = match self.client {
            Client::Claude => ("my-claude", "claude-sonnet-5-6", "effort"),
            Client::Codex => ("my-codex", "gpt-6.3-luna", "reasoningEffort"),
        };
        json!({"instanceId": instance, "model": model,
            "options": {option: self.client.clerical().1}})
    }

    /// Fails unless `request` ran on L6.
    fn ran_on_clerical(&self, request: &Value) {
        let (family, effort) = self.client.clerical();
        let ran = self.client.runs_on(request);
        assert!(ran.0.contains(family) && ran.1 == effort, "{ran:?}");
    }
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < end, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The judgement that `said` asks for. Codex puts how long the call took before it.
fn judgement(said: &str) -> Value {
    let asked = said.find('{').map_or("", |start| &said[start..]);
    let mut asked = serde_json::Deserializer::from_str(asked).into_iter::<Value>();
    let asked = asked.next().and_then(Result::ok);
    asked.unwrap_or_else(|| panic!("nothing to judge by: {said}"))["judgement"].clone()
}

/// The subagent that `told` says was started.
fn started(told: &str) -> String {
    let (before, after) = told
        .split_once("subagent ")
        .unwrap_or_else(|| panic!("{told}"));
    assert!(before.contains("Started agents:l6"), "{told}");
    after[..36].to_owned()
}

/// Whether the process that runs the subagent `agent` still does.
fn runs(agent: &str) -> bool {
    let found = Command::new("pgrep").args(["-f", agent]).output().unwrap();
    found.status.success()
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn t3_code_moves_a_chat_onto_the_lane_its_work_was_judged_to_need() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);

        let told = chat.judges(TASK, json!({"place": "here", "lane": "L6"}));

        assert!(told.contains("End your turn"), "{client:?}: {told}");
        let selection = chat.clerical();
        assert_eq!(
            chat.asked(),
            json!({"threadId": "sender", "modelSelection": selection})
        );
        let sent = chat.asked();
        assert_eq!(sent["threadId"], "sender");
        assert_eq!(sent["mode"], "queue", "it would go into the turn that runs");
        assert!(sent["clientRequestId"].is_string(), "{sent}");
        let message = sent["message"].as_str().unwrap();
        assert!(message.starts_with("TJ restarted this session"), "{sent}");
        assert!(chat.asked.try_recv().is_err(), "{client:?}");

        chat.moves(&selection);
        chat.turn(message, &selection);

        let moved = model.request_with(message).unwrap();
        chat.ran_on_clerical(&moved);
        assert!(moved.to_string().contains(SAID));
        // What it was due is done, so its agent can start other work, and stays for the same lane.
        let told = chat.judges("Read the lexer", json!({"place": "here", "lane": "L6"}));
        assert!(told.contains("already on"), "{client:?}: {told}");
    }
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_that_t3_code_cannot_move_goes_on_as_it_is_and_can_be_judged_again() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);

        // The stand-in's catalog lacks this lane's model.
        let told = chat.judges(TASK, json!({"place": "here", "lane": "L3"}));

        assert!(told.contains("didn't restart"), "{client:?}: {told}");
        assert!(told.contains("T3 Code offers no"), "{client:?}: {told}");
        let told = chat.judges("Read the lexer", json!({"place": "here", "lane": "L6"}));
        assert!(told.contains("End your turn"), "{client:?}: {told}");
    }
}

#[test]
#[ignore = "runs the pinned clients"]
fn a_chat_whose_app_keeps_its_model_refuses_the_move_and_takes_another_answer() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::shown(&model, client, false, false);
        let said = chat.calls("lane", "Judge it.", json!({"work": TASK}));
        let mut answer = json!({"judgement": judgement(&said), "place": "here", "lane": "L6",
            "reason": "an inventory"});

        let refused = chat.calls("lane", "Answer here.", answer.clone());

        assert!(
            refused.contains("lets TJ set no model"),
            "{client:?}: {refused}"
        );
        let mut tab = answer.clone();
        tab["place"] = json!("tab");
        tab["tab_title"] = json!("Parser inventory");
        let refused = chat.calls("lane", "Answer tab.", tab);
        assert!(refused.contains("no access"), "{client:?}: {refused}");
        // TJ starts a subagent without the app.
        answer.as_object_mut().unwrap().remove("lane");
        answer["place"] = json!("agents:l6");
        let agent = started(&chat.calls("lane", "Answer subagent.", answer));
        let said = chat.calls("wait", "What did it say?", json!({"agent": agent}));
        assert!(said.contains("Done."), "{client:?}: {said}");
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn each_chat_of_one_codex_server_moves_by_itself() {
    let model = Model::start();
    let mut chat = Chat::open(&model, Client::Codex);
    // The second chat of the same app-server, in another T3 thread.
    let mut thread = chat.thread();
    thread["config"]["shell_environment_policy.set.T3CODE_THREAD_ID"] = json!("second");
    let app = chat.app.as_mut().unwrap();
    chat.id = app.call("thread/start", &thread)["thread"]["id"].clone();
    chat.turn("What is the lexer for?", &Value::Null);

    let told = chat.judges("Read the lexer", json!({"place": "here", "lane": "L6"}));

    assert!(told.contains("End your turn"), "{told}");
    assert_eq!(chat.asked()["threadId"], "second");
    assert_eq!(chat.asked()["threadId"], "second");
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_restarts_behind_its_app_with_its_project_s_skills_as_they_are_now() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        chat.selects("unpicked");

        let told = chat.restarts_itself();

        assert!(told.contains("in the same conversation."), "{told}");
        let sent = chat.asked();
        assert_eq!(sent["threadId"], "sender", "{sent}");
        assert_eq!(sent["mode"], "queue", "it would go into the turn that runs");
        assert!(chat.asked.try_recv().is_err(), "its model stays");
        // T3 Code sends it as soon as the turn ends, while TJ opens the client again.
        let message = sent["message"].as_str().unwrap();
        chat.turn(message, &Value::Null);

        let went_on = model.request_with(message).unwrap().to_string();
        for part in [SAID.into(), format!("unpicked: {}", plugins::LISTED)] {
            assert!(went_on.contains(&part), "{client:?} lacks {part:?}");
        }
        // A person restarts it between two turns, and it stays on what the app set.
        chat.goes_clerical("And the lexer?");
        let told = chat.is_restarted();
        assert!(told.ends_with("Restarted.\n"), "{client:?}: {told}");
        chat.turn("And the printer?", &Value::Null);
        assert_eq!(chat.leaked(), [Value::Null; 0], "{client:?}");
        chat.ran_on_clerical(&model.request_with("And the printer?").unwrap());
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_codex_chat_compacted_after_its_restart_has_its_standards_once() {
    let model = Model::start();
    let mut chat = Chat::open(&model, Client::Codex);
    chat.selects("unpicked");
    let told = chat.is_restarted();
    assert!(told.ends_with("Restarted.\n"), "{told}");
    // A compaction keeps what came with the turn just before it.
    chat.turn("And the printer?", &Value::Null);
    chat.turn("And the tests?", &Value::Null);

    let app = chat.app.as_mut().unwrap();
    app.call("thread/compact/start", &json!({"threadId":chat.id}));
    app.until(|m| m["method"] == "turn/completed");
    chat.turn("And the lexer?", &Value::Null);

    let went_on = model.request_with("And the lexer?").unwrap();
    let current = format!("unpicked: {}", plugins::ALWAYS);
    assert_eq!(occurrences(&went_on, &current), 1);
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_judges_by_the_skill_its_project_names_when_its_client_opens() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        chat.commits("[lanes]\nskill = \"notes:judge\"\n");
        chat.reopens();
        let by = chat.calls("lane", "Judge it.", json!({"work": TASK}));
        assert!(by.contains(plugins::JUDGES), "{client:?}: {by}");

        chat.commits("");
        let told = chat.is_restarted();

        assert!(told.ends_with("Restarted.\n"), "{client:?}: {told}");
        let by = chat.calls(
            "lane",
            "Judge the other.",
            json!({"work": "Read the lexer"}),
        );
        assert!(!by.contains(plugins::JUDGES), "{client:?}: {by}");
    }
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_restart_keeps_the_turns_since_t3_code_reopened_a_claude_chat_at_an_earlier_one() {
    let model = Model::start();
    let mut chat = Chat::open(&model, Client::Claude);
    let seen = chat.app.take().unwrap().seen.take();
    let last = seen.iter().rfind(|said| said["type"] == "assistant");
    let last = last.unwrap()["uuid"].as_str().unwrap();
    chat.app = Some(chat.claude("--resume", &["--resume-session-at", last]));
    chat.turn("And the lexer?", &Value::Null);

    let told = chat.is_restarted();

    assert!(told.ends_with("Restarted.\n"), "{told}");
    chat.turn("And the printer?", &Value::Null);
    let went_on = model.request_with("And the printer?").unwrap().to_string();
    for said in [SAID, "And the lexer?"] {
        assert!(went_on.contains(said), "the restart dropped {said:?}");
    }
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_message_sent_into_the_turn_that_moves_a_chat_does_not_count_as_moved() {
    let model = Model::start();
    let mut chat = Chat::open(&model, Client::Claude);
    let said = chat.calls("lane", "Judge the work.", json!({"work": TASK}));
    let answer = json!({"judgement": judgement(&said), "reason": "an inventory",
        "place": "here", "lane": "L6"});
    let call = model.call_tj("lane", answer);
    model.only_when_asked("Now answer.");
    let turn = model.hold_after(&call);
    let user = |said| {
        json!({"type": "user", "session_id": chat.id, "parent_tool_use_id": null,
            "message": {"role": "user", "content": said}})
    };
    let app = chat.app.as_mut().unwrap();
    app.send(&user("Now answer."));
    until("the lane was never answered", || {
        model.output(&call).is_some()
    });

    app.send(&user("Hurry."));
    // Its answer comes once TJ has read the message before it.
    let status = json!({"subtype": "mcp_status"});
    app.send(&json!({"type": "control_request", "request_id": "app-read", "request": status}));
    app.until(|m| m["response"]["request_id"] == "app-read");

    let mut store = Store::open(&crate::state(&chat.profile.folder(""))).unwrap();
    let id = chat.id.as_str().unwrap().parse().unwrap();
    let chat = Handle::new(tj::domain::client::Client::Claude, id);
    let session = store.session(chat).unwrap();
    let launch = session.unwrap().launch().unwrap();
    assert!(store.due(launch).unwrap().is_some());
    drop(turn);
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_that_cannot_restart_stays_open_as_it_was() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        chat.selects("absent");

        let told = chat.is_restarted();

        assert!(told.contains("it didn't restart"), "{client:?}: {told}");
        assert!(told.contains("absent"), "{client:?}: {told}");
        assert_eq!(chat.leaked(), [Value::Null; 0], "{client:?}");
        chat.turn("And the lexer?", &Value::Null);
        let went_on = model.request_with("And the lexer?").unwrap();
        assert!(went_on.to_string().contains(SAID), "{client:?}");

        // T3 Code has the message that has its agent go on before TJ tries the restart.
        chat.restarts_itself();
        let sent = chat.asked();
        chat.turn(sent["message"].as_str().unwrap(), &Value::Null);
        let requests = model.requests();
        let went_on = requests.last().unwrap().to_string();
        assert!(
            went_on.contains("TJ couldn't restart this session") && went_on.contains("absent"),
            "{client:?}: {went_on}"
        );
        assert!(
            !went_on.contains("TJ restarted this session"),
            "{client:?}: {went_on}"
        );

        // A later one that works isn't taken for it.
        chat.selects_instead("absent", "notes");
        chat.judges(TASK, json!({"place": "here", "lane": "L6"}));
        let _ = chat.asked();
        let sent = chat.asked();
        let message = sent["message"].as_str().unwrap();
        let selection = chat.clerical();
        chat.moves(&selection);
        chat.turn(message, &selection);
        chat.ran_on_clerical(&model.request_with(message).unwrap());
    }
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn t3_code_copies_a_chat_for_work_that_needs_what_was_said_in_it() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        // The copy stays in the folder of the chat, which needn't be the worktree's root.
        chat.folder.push("parser");
        fs::create_dir(&chat.folder).unwrap();
        chat.starts();
        let said = chat.calls("lane", "Judge the work.", json!({"work": TASK}));
        let answer = json!({"judgement": judgement(&said), "reason": "an inventory",
            "place": "tab", "lane": "L6", "tab_title": "Parser inventory", "fork": true});

        // The same answer again goes on with the copy T3 Code made, and once that fails too, as when
        // the user deleted it, with another.
        let copied = json!({"action": "fork", "title": "Parser inventory"});
        let refused = "refused t3_thread_configure";
        let told = chat.calls("lane", "Now answer.", answer.clone());
        assert!(told.contains(refused), "{client:?}: {told}");
        assert_eq!(chat.asked(), copied);
        let told = chat.calls("lane", "Answer that again.", answer.clone());
        assert!(told.contains(refused), "{client:?}: {told}");
        assert!(chat.asked.try_recv().is_err(), "it made a second copy");
        let told = chat.calls("lane", "Answer it once more.", answer);

        assert!(
            told.contains("as a copy of this conversation"),
            "{client:?}: {told}"
        );
        assert_eq!(chat.asked(), copied);
        let selection = chat.clerical();
        assert_eq!(
            chat.asked(),
            json!({"threadId": "copy", "modelSelection": selection})
        );
        let sent = chat.asked();
        assert_eq!(sent["threadId"], "copy");
        let message = sent["message"].as_str().unwrap();

        chat.copies();
        chat.moves(&selection);
        chat.turn(message, &selection);

        let copy = model.request_with(message).unwrap();
        chat.ran_on_clerical(&copy);
        for part in [SAID, "keeps its work item", TASK] {
            assert!(copy.to_string().contains(part), "it isn't told {part:?}");
        }
        let status = chat
            .profile
            .tj(&chat.folder, &["item", "status", TASK, "--json"]);
        let status: Value = serde_json::from_slice(&status.stdout).unwrap();
        assert_eq!(status["owner"], chat.id, "{client:?}: {status}");
    }
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_s_subagent_works_on_while_the_app_opens_the_chat_again() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        let (wrote, works) = chat.works("inventory");

        let agent = started(&chat.judges(TASK, json!({"place": "agents:l6"})));

        until("the subagent never wrote", || {
            model.output(&wrote).is_some()
        });
        chat.reopens();
        assert!(runs(&agent), "{client:?}: it ended with its chat");
        drop(works);
        let said = chat.calls("wait", "What did it say?", json!({"agent": agent}));
        assert!(said.contains("Done."), "{client:?}: {said}");
        // Its chat may write without asking, and so may it.
        assert!(chat.folder.join("inventory").exists(), "{client:?}: {said}");
        let request = model.request_with(TASK).unwrap();
        chat.ran_on_clerical(&request);
        assert!(request.to_string().contains("You are a subagent"));
        // Only TJ starts another agent.
        let chatting = model.request_with("What did it say?").unwrap().to_string();
        for own in [r#""name":"Agent""#, r#""name":"Workflow""#, "spawn_agent"] {
            assert!(!chatting.contains(own), "the chat was offered {own}");
        }
    }
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_subagent_that_copies_a_resumed_chat_does_only_its_own_task() {
    let model = Model::start();
    let mut chat = Chat::open(&model, Client::Claude);
    chat.reopens();

    let agent = started(&chat.judges(TASK, json!({"place": "agents:l6", "fork": true})));

    until("the subagent never ended", || !runs(&agent));
    let requests = model.requests().into_iter();
    let its: Vec<_> = requests
        .map(|request| request.to_string())
        .filter(|request| request.contains("You are a subagent"))
        .collect();
    assert_eq!(its.len(), 1, "{its:#?}");
    assert!(its[0].contains(TASK), "{its:#?}");
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_s_subagent_ends_when_it_is_stopped_or_the_app_closes() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::shown(&model, client, true, true);
        let started = |chat: &mut Chat<'_>| {
            let (wrote, works) = chat.works("inventory");
            let agent = started(&chat.judges(TASK, json!({"place": "agents:l6"})));
            until("the subagent never wrote", || {
                model.output(&wrote).is_some()
            });
            (agent, works)
        };

        let (agent, _works) = started(&mut chat);
        let told = chat.calls("stop", "Stop it.", json!({"agent": agent}));
        assert!(told.contains("Stopped subagent"), "{client:?}: {told}");
        until("a stopped subagent still runs", || !runs(&agent));

        let (agent, _works) = started(&mut chat);
        // The relay outlives this app for a while, as one does that has work to finish.
        chat.app.as_mut().unwrap().child.kill().unwrap();
        until("a subagent outlived the app", || !runs(&agent));
        let said = chat.calls("wait", "What did it say?", json!({"agent": agent}));
        assert!(said.contains("was stopped"), "{client:?}: {said}");
    }
}
