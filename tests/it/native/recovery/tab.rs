//! A client on a terminal of its own, as the cases drive it.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    super::{client::Client, model::Model, profile::Profile, skills::MARKETPLACE},
    terminal::Terminal,
};
use crate::local_github::GitHub;

/// How long one step of a client may take.
const STEP: Duration = Duration::from_mins(1);

/// `tj claude` or `tj codex` on a terminal of its own.
pub(super) struct Tab<'a> {
    client: Client,
    profile: &'a Profile,
    model: &'a Model,
    pub(super) project: PathBuf,
    terminal: Terminal,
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
        client.admit(profile, &dunce::canonicalize(project).unwrap());
        Self::running(client, profile, model, project, github, &[])
    }

    /// The one a handoff in `project` opens for the transfer `transfer`.
    pub(super) fn recipient(
        client: Client,
        profile: &'a Profile,
        model: &'a Model,
        project: &Path,
        github: &GitHub,
        transfer: &str,
    ) -> Self {
        let handoff = ["--handoff", transfer];
        Self::running(client, profile, model, project, github, &handoff)
    }

    fn running(
        client: Client,
        profile: &'a Profile,
        model: &'a Model,
        project: &Path,
        github: &GitHub,
        arguments: &[&str],
    ) -> Self {
        let project = dunce::canonicalize(project).unwrap();
        let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
        command
            .args([client.name(), "--github-api", github.api().as_str()])
            .args(arguments)
            .current_dir(&project);
        let tab = Self {
            client,
            profile,
            model,
            project,
            terminal: Terminal::run(&command),
        };
        tab.rests();
        tab
    }

    pub(super) fn screen(&self) -> String {
        self.terminal.screen()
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

    /// Press `Shift+Tab`, which switches Claude's permission mode.
    pub(super) fn switch_mode(&self) {
        self.terminal.press("\x1b[Z");
        self.rests();
    }

    /// Send `prompt`, and wait for the turn it starts to end.
    pub(super) fn say(&self, prompt: &str) {
        self.send(prompt);
        self.rests();
    }

    /// Run the client's own `command`, such as `/new`, in the folder it is in.
    pub(super) fn runs(&self, command: &str) {
        self.terminal.press(command);
        self.rests();
        self.terminal.press("\r");
        self.rests();
        if self.screen().contains("Use current Git worktree") {
            self.terminal.press("\r");
            self.rests();
        }
    }

    /// Send `prompt`, and wait for the turn it starts to begin.
    pub(super) fn send(&self, prompt: &str) {
        let shown = || self.screen().matches(prompt).count();
        let before = shown();
        self.terminal.press(prompt);
        self.until("the client never took what was typed", || shown() > before);
        // Codex takes a return that comes at once for part of a paste.
        thread::sleep(Duration::from_millis(500));
        self.terminal.press("\r");
        self.until("the model was never asked", || {
            self.model.request_with(prompt).is_some()
        });
    }

    /// Have the agent call TJ's tool `name` with `arguments`, in a turn that `prompt` starts:
    /// what it is told.
    pub(super) fn calls(&self, name: &str, prompt: &str, arguments: Value) -> String {
        let call = self.model.call_tj(name, arguments);
        // A subagent of it may be asking the model something at the same moment.
        self.model.only_when_asked(prompt);
        self.say(prompt);
        self.until("TJ's tool never answered", || {
            self.model.output(&call).is_some()
        });
        self.model.output(&call).unwrap()
    }

    /// Have the agent judge `work` and answer with the place `place`, on L6 unless that names its
    /// lane: what it is told.
    pub(super) fn judges(&self, work: &str, place: &str) -> String {
        let answer = self.answer(work, json!({"place": place}));
        self.calls("lane", "Now answer.", answer)
    }

    /// Have the agent judge `work`: the arguments that answer with `place`, on L6 unless that names
    /// its lane.
    pub(super) fn answer(&self, work: &str, mut place: Value) -> Value {
        let asked = self.calls("lane", "Judge the work.", json!({"work": work}));
        // Codex puts how long the call took before what it said.
        let asked = asked.find('{').map_or("", |start| &asked[start..]);
        let mut asked = serde_json::Deserializer::from_str(asked).into_iter::<Value>();
        let asked = asked.next().expect("the tool said nothing").unwrap();
        place["judgement"] = asked["judgement"].clone();
        if !place["place"].to_string().contains("agents:") {
            place["lane"] = json!("L6");
        }
        place["reason"] = json!("an inventory");
        place
    }

    /// The only conversation its client has saved.
    pub(super) fn conversation(&self) -> Uuid {
        let found = self.conversations();
        let [only] = found[..] else {
            panic!("not one conversation: {found:?}");
        };
        only
    }

    /// Every conversation its client has saved.
    pub(super) fn conversations(&self) -> Vec<Uuid> {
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
        names.collect()
    }

    /// `tj restart` of this tab's conversation `id`, from a shell.
    pub(super) fn restart(&self, id: Uuid) -> Output {
        self.profile
            .tj(&self.project, &["restart", &id.to_string()])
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
    pub(super) fn admit(self, profile: &Profile, project: &Path) {
        match self {
            Self::Claude => {
                // Claude names a folder with forward slashes on Windows.
                let project = project.to_str().unwrap().replace('\\', "/");
                let state = json!({
                    "hasCompletedOnboarding": true,
                    "theme": "dark",
                    "customApiKeyResponses": {"approved": ["fixture-only"], "rejected": []},
                    "projects": {project: {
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
