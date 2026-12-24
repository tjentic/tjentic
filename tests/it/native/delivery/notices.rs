//! A notice of TJ's monitor plugin reaching the model from Claude's own screen. Claude runs no
//! monitor in print mode, so this case drives the screen `tj claude` opens, through `tmux`.

use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    super::{model::Model, profile::Profile},
    occurrences,
};
use crate::Reaper;

/// How long Claude's screen may take to open, and a notice to reach the model.
const DEADLINE: Duration = Duration::from_mins(1);
const POLL: Duration = Duration::from_millis(200);

/// `tj claude` in a terminal of its own, ended with the case.
struct Screen<'a> {
    profile: &'a Profile,
    socket: PathBuf,
}

impl<'a> Screen<'a> {
    /// In `folder`, once it shows `ready`.
    fn open(profile: &'a Profile, folder: &str, ready: &str) -> Self {
        let screen = Self {
            profile,
            socket: profile.folder("tmux"),
        };
        let tj = env!("CARGO_BIN_EXE_tj");
        screen.tmux(&[
            "new-session",
            "-d",
            "-x",
            "160",
            "-y",
            "50",
            "-c",
            folder,
            tj,
            "claude",
        ]);
        let deadline = Instant::now() + DEADLINE;
        while !screen.text().contains(ready) {
            assert!(
                Instant::now() < deadline,
                "Claude's screen never showed {ready:?}:\n{}",
                screen.text()
            );
            thread::sleep(POLL);
        }
        screen
    }

    fn text(&self) -> String {
        self.tmux(&["capture-pane", "-p"])
    }

    /// Type `prompt` and send it.
    fn say(&self, prompt: &str) {
        self.tmux(&["send-keys", "-l", prompt]);
        // Claude takes keys that arrive together as pasted text, whose line break sends nothing.
        thread::sleep(Duration::from_secs(1));
        self.tmux(&["send-keys", "Enter"]);
    }

    fn tmux(&self, arguments: &[&str]) -> String {
        let output = self
            .profile
            .command("tmux")
            .arg("-S")
            .arg(&self.socket)
            .args(["-f", "/dev/null"])
            .args(arguments)
            .env("TERM", "xterm-256color")
            .env_remove("TMUX")
            .output()
            .expect("tmux on PATH");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_gives_the_model_the_notice_of_a_change_in_another_repository() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let root = profile.folder("");
    // `tj watch` starts the background runtime, which outlives the screen.
    let _reaper = Reaper(&root);
    let project = fs::canonicalize(profile.project("project", &[])).unwrap();
    let project = project.to_str().unwrap();
    let other = profile.project("other", &[]);
    // What Claude asks at a first start, answered.
    let answers = json!({
        "hasCompletedOnboarding": true,
        "customApiKeyResponses": {"approved": ["fixture-only"], "rejected": []},
        "projects": {project: {"hasTrustDialogAccepted": true}},
    });
    let settings = json!({"permissions": {"allow": ["Bash"]}});
    let mode = "[claude]\npermission_mode = \"default\"\n".to_owned();
    for (file, text) in [
        ("claude/.claude.json", answers.to_string()),
        ("claude/settings.json", settings.to_string()),
        ("config/tjentic/config.toml", mode),
    ] {
        let file = profile.folder(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let commit = format!(
        "git -C '{}' -c user.name=T -c user.email=t@example.invalid commit -q --allow-empty -m x",
        other.display()
    );
    let screen = Screen::open(&profile, project, "2 monitors");
    model.call_claude("Bash", json!({"command": commit, "description": "Commit"}));

    screen.say("Commit in the other repository.");

    let notice = "This conversation started a change in other (a commit), which isn't this session's repository, project.";
    let deadline = Instant::now() + DEADLINE;
    let told = loop {
        let carries = |request: &Value| occurrences(request, notice) > 0;
        if let Some(request) = model.requests().into_iter().find(carries) {
            break request;
        }
        assert!(
            Instant::now() < deadline,
            "no request carries the notice: {:#?}\n{}",
            model.requests().last(),
            screen.text()
        );
        thread::sleep(POLL);
    };
    assert_eq!(occurrences(&told, notice), 1, "{told:#}");
}
