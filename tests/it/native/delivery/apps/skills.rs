//! The skill that covers a step, put in front of the model before the step in a chat an app opens
//! through `tj-claude` or `tj-codex`.

use super::{
    super::{
        occurrences,
        skills::{LAST, github, project},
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
        user.model.call_when_asked(prompt);
        let call = user.write_with_claude();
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
    let mut params = json!({"cwd":folder,"approvalPolicy":"never","sandbox":"danger-full-access"});
    if let Some(id) = id {
        params["threadId"] = id.clone();
    }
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
        user.model.call_when_asked(prompt);
        let call = user.write_with_codex();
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
