//! Work judged in a chat of each pinned client, and the chat that T3 Code moves onto its lane.

use super::{App, Model, Profile, endpoint, install, plugins, project};
use crate::local_github::GitHub;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::mpsc::Receiver, time::Duration};
use tj::domain::client::Client;
use uuid::Uuid;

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
}

impl<'a> Chat<'a> {
    /// A new one, whose app gives TJ its tools when `open_to_tj`.
    fn open(model: &'a Model, client: Client, open_to_tj: bool) -> Self {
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
        };
        match client {
            Client::Claude => chat.app = Some(chat.claude("--session-id", &[])),
            Client::Codex => {
                let mut app = App::start(
                    &chat.profile,
                    &chat.github,
                    "codex",
                    &chat.folder,
                    &["app-server"],
                );
                app.initialize();
                let started = app.call("thread/start", &chat.codex());
                chat.id = started["thread"]["id"].clone();
                chat.app = Some(app);
            }
        }
        chat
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
        let program = self.profile.folder("program/tj-claude");
        let mut command = self.profile.command(program);
        command
            .current_dir(&self.folder)
            .env("TJ_TEST_GITHUB_API", self.github.api().as_str())
            .env("T3CODE_THREAD_ID", "sender")
            .args(["-p", "--input-format", "stream-json", "--verbose"])
            .args(["--output-format", "stream-json"])
            .args(["--permission-mode", "bypassPermissions"])
            .args([flag, self.id.as_str().unwrap()])
            .args(["--mcp-config", &servers.to_string()])
            .args(more);
        App::run(command)
    }

    /// What T3 Code opens its Codex thread with.
    fn codex(&self) -> Value {
        json!({"cwd": self.folder, "config": self.servers, "approvalPolicy": "never",
            "sandbox": "danger-full-access"})
    }

    /// Open it again as T3 Code does for a message on another model, which `selection` gives.
    fn reopen(&mut self, selection: &Value) {
        let on = selection["model"].as_str().unwrap();
        match self.client {
            Client::Claude => {
                self.app = None;
                let effort = selection["options"]["effort"].as_str().unwrap();
                self.app = Some(self.claude("--resume", &["--model", on, "--effort", effort]));
            }
            Client::Codex => {
                let mut thread = self.codex();
                thread["threadId"] = self.id.clone();
                thread["model"] = json!(on);
                self.app.as_mut().unwrap().call("thread/resume", &thread);
            }
        }
    }

    /// Send `prompt`, with the model and effort of `selection`, which Codex is given each turn.
    fn turn(&mut self, prompt: &str, selection: &Value) {
        let app = self.app.as_mut().unwrap();
        match self.client {
            Client::Claude => {
                let ended = super::claude::turn(app, self.id.as_str().unwrap(), prompt);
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

    /// Have its agent judge `work`, and answer with `place` on `lane`: what it is told.
    fn judges(&mut self, work: &str, place: &str, lane: &str) -> String {
        let said = self.calls("lane", "Judge the work.", json!({"work": work}));
        let judgement = judgement(&said);
        let answer = json!({"judgement": judgement, "place": place, "lane": lane,
            "reason": "an inventory"});
        self.calls("lane", "Now answer.", answer)
    }

    fn asked(&self) -> Value {
        self.asked
            .recv_timeout(Duration::from_secs(5))
            .expect("T3 Code was asked")
    }
}

/// The judgement that `said` asks for. Codex puts how long the call took before it.
fn judgement(said: &str) -> Value {
    let asked = said.find('{').map_or("", |start| &said[start..]);
    let mut asked = serde_json::Deserializer::from_str(asked).into_iter::<Value>();
    let asked = asked.next().and_then(Result::ok);
    asked.unwrap_or_else(|| panic!("nothing to judge by: {said}"))["judgement"].clone()
}

/// The model and effort `request` asks for.
fn runs_on(client: Client, request: &Value) -> (String, String) {
    let effort = match client {
        Client::Claude => &request["output_config"]["effort"],
        Client::Codex => &request["reasoning"]["effort"],
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    (text(&request["model"]), text(effort))
}

const CLIENTS: [Client; 2] = [Client::Claude, Client::Codex];

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn t3_code_moves_a_chat_onto_the_lane_its_work_was_judged_to_need() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client, true);
        chat.turn("What is the parser for?", &Value::Null);

        let told = chat.judges("Read the parser", "here", "L6");

        assert!(told.contains("End your turn"), "{client:?}: {told}");
        let (instance, on, option, effort) = match client {
            Client::Claude => ("my-claude", "claude-sonnet-5-6", "effort", "low"),
            Client::Codex => ("my-codex", "gpt-6.3-luna", "reasoningEffort", "medium"),
        };
        let configured = chat.asked();
        assert_eq!(
            configured,
            json!({"threadId": "sender", "modelSelection":
                {"instanceId": instance, "model": on, "options": {option: effort}}})
        );
        let sent = chat.asked();
        assert_eq!(sent["threadId"], "sender");
        assert_eq!(sent["mode"], "queue", "it would go into the turn that runs");
        assert!(sent["clientRequestId"].is_string(), "{sent}");
        let message = sent["message"].as_str().unwrap();
        assert!(message.starts_with("TJ restarted this session"), "{sent}");
        assert!(chat.asked.try_recv().is_err(), "{client:?}");

        let selection = &configured["modelSelection"];
        chat.reopen(selection);
        chat.turn(message, selection);

        let moved = model.request_with(message).unwrap();
        assert_eq!(runs_on(client, &moved), (on.to_owned(), effort.to_owned()));
        assert!(moved.to_string().contains("What is the parser for?"));
        // What it was due is done, so its agent can start other work, and stays for the same lane.
        let told = chat.judges("Read the lexer", "here", "L6");
        assert!(told.contains("already on"), "{client:?}: {told}");
    }
}

#[test]
#[ignore = "runs the pinned clients with a T3 Code stand-in"]
fn a_chat_that_t3_code_cannot_move_goes_on_as_it_is_and_can_be_judged_again() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client, true);
        chat.turn("What is the parser for?", &Value::Null);

        // The stand-in's catalog lacks this lane's model.
        let told = chat.judges("Read the parser", "here", "L3");

        assert!(told.contains("didn't restart"), "{client:?}: {told}");
        assert!(told.contains("T3 Code offers no"), "{client:?}: {told}");
        let told = chat.judges("Read the lexer", "here", "L6");
        assert!(told.contains("End your turn"), "{client:?}: {told}");
    }
}

#[test]
#[ignore = "runs the pinned clients"]
fn a_chat_whose_app_keeps_its_model_refuses_the_move_and_takes_another_answer() {
    for client in CLIENTS {
        let model = Model::start();
        let mut chat = Chat::open(&model, client, false);
        chat.turn("What is the parser for?", &Value::Null);
        let said = chat.calls("lane", "Judge it.", json!({"work": "Read the parser"}));
        let mut answer = json!({"judgement": judgement(&said), "place": "here", "lane": "L6",
            "reason": "an inventory"});

        let refused = chat.calls("lane", "Answer here.", answer.clone());

        assert!(
            refused.contains("lets TJ set no model"),
            "{client:?}: {refused}"
        );
        answer["place"] = json!("tab");
        answer["tab_title"] = json!("Parser inventory");
        let refused = chat.calls("lane", "Answer tab.", answer);
        assert!(refused.contains("no access"), "{client:?}: {refused}");
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn each_chat_of_one_codex_server_moves_by_itself() {
    let model = Model::start();
    let mut first = Chat::open(&model, Client::Codex, true);
    first.turn("What is the parser for?", &Value::Null);
    // The second chat of the same app-server, in another T3 thread.
    let mut thread = first.codex();
    thread["config"]["shell_environment_policy.set.T3CODE_THREAD_ID"] = json!("second");
    let app = first.app.as_mut().unwrap();
    first.id = app.call("thread/start", &thread)["thread"]["id"].clone();
    first.turn("What is the lexer for?", &Value::Null);

    let told = first.judges("Read the lexer", "here", "L6");

    assert!(told.contains("End your turn"), "{told}");
    assert_eq!(first.asked()["threadId"], "second");
    assert_eq!(first.asked()["threadId"], "second");
}
