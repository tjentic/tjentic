//! A session restarted in its own tab: what was said, the lane its work moved to and the
//! permissions it was switched to all come back, on each client's own screen.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::super::{
    client::Client,
    model::Model,
    profile::{Profile, succeeded},
};

/// How long one step of a client may take.
const STEP: Duration = Duration::from_mins(1);

/// `tj claude` or `tj codex` on a terminal of its own, which `tmux` holds.
struct Tab<'a> {
    client: Client,
    profile: &'a Profile,
    model: &'a Model,
    project: PathBuf,
}

impl<'a> Tab<'a> {
    fn open(client: Client, profile: &'a Profile, model: &'a Model) -> Self {
        let project = fs::canonicalize(profile.project("project", &[])).unwrap();
        client.admit(profile, &project);
        let tab = Self {
            client,
            profile,
            model,
            project,
        };
        let opens = format!("exec tj {}", client.name());
        let size = ["-x", "160", "-y", "50"];
        let mut command = tab.tmux();
        command
            .args(["new-session", "-d"])
            .args(size)
            .arg(opens)
            .current_dir(&tab.project);
        assert!(command.status().unwrap().success(), "tmux didn't start");
        tab.rests();
        tab
    }

    fn tmux(&self) -> Command {
        let mut command = self.profile.command("tmux");
        command
            .arg("-S")
            .arg(self.profile.folder("tmux"))
            .args(["-f", "/dev/null"])
            .env("TERM", "xterm-256color")
            .env_remove("TMUX")
            .stdin(Stdio::null());
        command
    }

    fn screen(&self) -> String {
        let shown = self.tmux().args(["capture-pane", "-p"]).output().unwrap();
        String::from_utf8_lossy(&shown.stdout).into_owned()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + STEP;
        while !done() {
            assert!(Instant::now() < deadline, "{what}:\n{}", self.screen());
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Wait until the client shows where to type, and nothing on its screen changes.
    fn rests(&self) {
        let composer = match self.client {
            Client::Claude => "❯",
            Client::Codex => "›",
        };
        self.until("the client never showed its composer", || {
            let shown = self.screen();
            thread::sleep(Duration::from_millis(700));
            shown.contains(composer) && self.screen() == shown
        });
    }

    fn key(&self, name: &str) {
        assert!(
            self.tmux()
                .args(["send-keys", name])
                .status()
                .unwrap()
                .success()
        );
    }

    /// Send `prompt`, and wait for the turn it starts to end.
    fn say(&self, prompt: &str) {
        let typed = self.tmux().args(["send-keys", "-l", prompt]).status();
        assert!(typed.unwrap().success());
        // Codex takes a return that comes at once for part of a paste.
        thread::sleep(Duration::from_millis(500));
        self.key("Enter");
        self.until("the model was never asked", || {
            self.model.request_with(prompt).is_some()
        });
        self.rests();
    }

    /// Have the agent call the `lane` tool with `arguments`, in a turn that `prompt` starts:
    /// what it is told.
    fn calls_lane(&self, prompt: &str, arguments: Value) -> String {
        let call = self.model.call_tj("lane", arguments);
        self.say(prompt);
        self.until("the lane tool never answered", || {
            self.model.output(&call).is_some()
        });
        self.model.output(&call).unwrap()
    }

    /// The conversation on the screen.
    fn conversation(&self) -> Uuid {
        let folder = self.profile.folder(self.client.name());
        let saved = match self.client {
            Client::Claude => folder.join("projects"),
            Client::Codex => folder.join("sessions"),
        };
        let mut found = Vec::new();
        files(&saved, &mut found);
        let names = found.iter().filter_map(|file| {
            let name = file.file_stem()?.to_str()?;
            Uuid::parse_str(&name[name.len().checked_sub(36)?..]).ok()
        });
        let found: Vec<Uuid> = names.collect();
        let [only] = found[..] else {
            panic!("not one conversation: {found:?}");
        };
        only
    }

    /// `tj restart` of this tab's conversation, from a shell.
    fn restart(&self) -> Output {
        let id = self.conversation().to_string();
        self.profile.tj(&self.project, &["restart", &id])
    }
}

impl Drop for Tab<'_> {
    fn drop(&mut self) {
        let _ = self.tmux().arg("kill-server").output();
    }
}

/// Every file in `folder`, however deep.
fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

impl Client {
    /// Have `profile` answered what the client asks on its first screen in `project`.
    fn admit(self, profile: &Profile, project: &Path) {
        match self {
            Self::Claude => {
                let state = json!({
                    "hasCompletedOnboarding": true,
                    "theme": "dark",
                    "customApiKeyResponses": {"approved": ["fixture-only"], "rejected": []},
                    "projects": {project.to_str().unwrap(): {
                        "hasTrustDialogAccepted": true,
                        "hasCompletedProjectOnboarding": true,
                    }},
                });
                let folder = profile.folder("claude");
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join(".claude.json"), state.to_string()).unwrap();
                let settings = json!({"permissions": {"allow": ["mcp__tj"]}});
                fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
            }
            Self::Codex => {
                let config = profile.folder("codex").join("config.toml");
                let own = fs::read_to_string(&config).unwrap();
                let project = json!(project);
                // The model here calls only TJ's tools.
                let text = format!(
                    "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n{own}\n\
                     [projects.{project}]\ntrust_level = \"trusted\"\n"
                );
                fs::write(config, text).unwrap();
            }
        }
    }

    /// The model and effort `request` asks for.
    fn runs_on(self, request: &Value) -> (String, String) {
        let effort = match self {
            Self::Claude => &request["output_config"]["effort"],
            Self::Codex => &request["reasoning"]["effort"],
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (text(&request["model"]), text(effort))
    }
}

fn a_conversation_moves_onto_its_lane_and_keeps_it(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let tab = Tab::open(client, &profile, &model);

    tab.say("What is the parser for?");
    let asked = tab.calls_lane("Judge the work.", json!({"work": "Read the parser"}));
    // Codex puts how long the call took before what it said.
    let asked = asked.find('{').map_or("", |start| &asked[start..]);
    let mut asked = serde_json::Deserializer::from_str(asked).into_iter::<Value>();
    let asked = asked.next().expect("the tool said nothing").unwrap();
    let told = tab.calls_lane(
        "Now answer.",
        json!({
            "judgement": asked["judgement"],
            "place": "here",
            "lane": "L6",
            "reason": "an inventory",
        }),
    );
    assert!(told.contains("End your turn"), "{told}");

    let went_on = || {
        let mut requests = model.requests().into_iter();
        requests.rfind(|request| request.to_string().contains("TJ restarted this session"))
    };
    tab.until("the conversation never went on", || went_on().is_some());
    let moved = client.runs_on(&went_on().unwrap());
    let (family, effort) = match client {
        Client::Claude => ("sonnet", "low"),
        Client::Codex => ("luna", "medium"),
    };
    assert!(moved.0.contains(family) && moved.1 == effort, "{moved:?}");
    tab.rests();
    let again = tab.restart();
    assert_eq!(succeeded(&again, "tj restart"), "Restarted.\n");
    tab.rests();
    tab.say("And the lexer?");

    let last = model.request_with("And the lexer?").unwrap();
    assert_eq!(client.runs_on(&last), moved, "a restart lost the lane");
    assert!(
        last.to_string().contains("What is the parser for?"),
        "a restart lost what was said"
    );
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_conversation_moves_onto_its_lane_and_keeps_it() {
    a_conversation_moves_onto_its_lane_and_keeps_it(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_conversation_moves_onto_its_lane_and_keeps_it() {
    a_conversation_moves_onto_its_lane_and_keeps_it(Client::Codex);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_session_switched_to_plan_mode_restarts_in_it() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let tab = Tab::open(Client::Claude, &profile, &model);
    tab.say("What is the parser for?");
    let plans = || tab.screen().contains("plan mode on");
    for _ in 0..4 {
        if !plans() {
            tab.key("BTab");
            tab.rests();
        }
    }
    assert!(plans(), "{}", tab.screen());

    succeeded(&tab.restart(), "tj restart");

    tab.until("it came back in another mode", plans);
}
