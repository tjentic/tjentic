//! Work judged in a chat of each pinned client: the chat T3 Code moves onto its lane, the copy T3
//! Code makes for it, and the subagent that does it.

use super::{App, Model, Profile, endpoint, install, plugins, project};
use crate::{local_github::GitHub, native::client::Client};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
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
            id: json!(Uuid::new_v4()),
            servers,
            asked,
            in_app,
        };
        match client {
            Client::Claude => chat.app = Some(chat.claude("--session-id", &[])),
            Client::Codex => {
                let mut app = chat.codex();
                let started = app.call("thread/start", &chat.thread());
                chat.id = started["thread"]["id"].clone();
                chat.app = Some(app);
            }
        }
        chat.turn(SAID, &Value::Null);
        chat
    }

    /// Its relay, given `arguments`.
    fn relay(&self, arguments: &[&str]) -> App {
        let program = self
            .profile
            .folder(&format!("program/tj-{}", self.client.name()));
        let mut command = if self.in_app {
            let mut app = self.profile.command("sh");
            app.args(["-c", r#""$@"; exit"#, "app"]).arg(program);
            app
        } else {
            self.profile.command(program)
        };
        command
            .current_dir(&self.folder)
            .env("TJ_TEST_GITHUB_API", self.github.api().as_str())
            .env("T3CODE_THREAD_ID", "sender")
            .args(arguments);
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

    /// Have the agent that does [`TASK`] write the file `name`, and work on until what this
    /// returns is dropped: the call that writes, and that.
    fn works(&self, name: &str) -> (String, Sender<()>) {
        let write = format!("touch {name}");
        let call = match self.client {
            Client::Claude => self.model.call_claude("Bash", json!({"command": write})),
            Client::Codex => {
                let command = json!({"cmd": write});
                self.model.call_codex(None, "exec_command", command)
            }
        };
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
fn t3_code_copies_a_chat_for_work_that_needs_what_was_said_in_it() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client);
        let answer = json!({"place": "tab", "lane": "L6", "tab_title": "Parser inventory",
            "fork": true});

        let told = chat.judges(TASK, answer);

        assert!(
            told.contains("as a copy of this conversation"),
            "{client:?}: {told}"
        );
        assert_eq!(
            chat.asked(),
            json!({"action": "fork", "title": "Parser inventory"})
        );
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
