//! A client on a screen of its own, which `tmux` holds, as the cases drive it.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::super::{client::Client, model::Model, profile::Profile, skills::MARKETPLACE};
use crate::local_github::GitHub;

/// How long one step of a client may take.
const STEP: Duration = Duration::from_mins(1);

/// `tj claude` or `tj codex` on a terminal of its own, which `tmux` holds.
pub(super) struct Tab<'a> {
    client: Client,
    profile: &'a Profile,
    model: &'a Model,
    pub(super) project: PathBuf,
}

impl<'a> Tab<'a> {
    pub(super) fn open(client: Client, profile: &'a Profile, model: &'a Model) -> Self {
        let github = GitHub::start();
        github.marketplace(MARKETPLACE, &[]);
        let project = profile.project("project", &[]);
        Self::selecting(client, profile, model, &project, &github)
    }

    /// One in `project`, whose plugins come from `github`.
    pub(super) fn selecting(
        client: Client,
        profile: &'a Profile,
        model: &'a Model,
        project: &Path,
        github: &GitHub,
    ) -> Self {
        let project = fs::canonicalize(project).unwrap();
        client.admit(profile, &project);
        let tab = Self {
            client,
            profile,
            model,
            project,
        };
        let opens = format!("exec tj {} --github-api {}", client.name(), github.api());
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

    pub(super) fn screen(&self) -> String {
        let shown = self.tmux().args(["capture-pane", "-p"]).output().unwrap();
        String::from_utf8_lossy(&shown.stdout).into_owned()
    }

    pub(super) fn until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + STEP;
        while !done() {
            assert!(Instant::now() < deadline, "{what}:\n{}", self.screen());
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Wait until the client shows where to type, and nothing on its screen changes.
    pub(super) fn rests(&self) {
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

    pub(super) fn key(&self, name: &str) {
        assert!(
            self.tmux()
                .args(["send-keys", name])
                .status()
                .unwrap()
                .success()
        );
    }

    /// Send `prompt`, and wait for the turn it starts to end.
    pub(super) fn say(&self, prompt: &str) {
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

    /// Have the agent call TJ's tool `name` with `arguments`, in a turn that `prompt` starts:
    /// what it is told.
    pub(super) fn calls(&self, name: &str, prompt: &str, arguments: Value) -> String {
        let call = self.model.call_tj(name, arguments);
        self.say(prompt);
        self.until("TJ's tool never answered", || {
            self.model.output(&call).is_some()
        });
        self.model.output(&call).unwrap()
    }

    /// Have the agent judge `work` and answer with the place `place` on L6: what it is told.
    pub(super) fn judges(&self, work: &str, place: &str) -> String {
        let asked = self.calls("lane", "Judge the work.", json!({"work": work}));
        // Codex puts how long the call took before what it said.
        let asked = asked.find('{').map_or("", |start| &asked[start..]);
        let mut asked = serde_json::Deserializer::from_str(asked).into_iter::<Value>();
        let asked = asked.next().expect("the tool said nothing").unwrap();
        let answer = json!({
            "judgement": asked["judgement"],
            "place": place,
            "lane": "L6",
            "reason": "an inventory",
        });
        self.calls("lane", "Now answer.", answer)
    }

    /// The conversation on the screen.
    pub(super) fn conversation(&self) -> Uuid {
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
    pub(super) fn restart(&self) -> Output {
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
                // A lane's model and effort win over these, and only a person says yes to Bash.
                let settings = json!({
                    "permissions": {"allow": ["mcp__tj"], "ask": ["Bash"]},
                    "env": {
                        "ANTHROPIC_MODEL": "claude-opus-5-6",
                        "CLAUDE_CODE_EFFORT_LEVEL": "high",
                    },
                });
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
    pub(super) fn runs_on(self, request: &Value) -> (String, String) {
        let effort = match self {
            Self::Claude => &request["output_config"]["effort"],
            Self::Codex => &request["reasoning"]["effort"],
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (text(&request["model"]), text(effort))
    }

    /// The model family and effort of L6 on this client.
    pub(super) fn clerical(self) -> (&'static str, &'static str) {
        match self {
            Self::Claude => ("sonnet", "low"),
            Self::Codex => ("luna", "medium"),
        }
    }
}
