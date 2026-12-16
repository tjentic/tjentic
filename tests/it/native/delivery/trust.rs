//! That Claude asks whether you trust a folder before it runs a plugin's hooks there, on a resume
//! too. TJ's Driver asks nothing itself, so it relies on this.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use serde_json::json;

use super::super::{client::Client, model::Model, profile::Profile};

/// How long Claude may take to draw its question, or to run the hook once answered.
const WITHIN: Duration = Duration::from_secs(60);

/// A `tmux` server of the case's own, so it never reaches yours.
struct Terminal<'a> {
    profile: &'a Profile,
    socket: PathBuf,
}

impl Terminal<'_> {
    fn tmux(&self) -> Command {
        let mut command = self.profile.command("tmux");
        command
            .arg("-S")
            .arg(&self.socket)
            .args(["-f", "/dev/null"])
            .env_remove("TMUX");
        command
    }

    fn send(&self, key: &str) {
        let sent = self.tmux().args(["send-keys", key]).status().unwrap();
        assert!(sent.success(), "send {key}");
    }

    fn screen(&self) -> String {
        let output = self.tmux().args(["capture-pane", "-p"]).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Waits until `met`, failing with what the terminal shows.
    fn wait(&self, what: &str, met: impl Fn() -> bool) {
        let deadline = Instant::now() + WITHIN;
        while !met() {
            assert!(Instant::now() < deadline, "{what}:\n{}", self.screen());
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Terminal<'_> {
    fn drop(&mut self) {
        let _ = self.tmux().arg("kill-server").status();
    }
}

/// A plugin whose one hook writes `ran` as a session starts.
fn plugin(folder: &Path, ran: &Path) {
    for (path, value) in [
        (".claude-plugin/plugin.json", json!({"name": "example"})),
        (
            "hooks/hooks.json",
            json!({"hooks": {"SessionStart": [{"hooks": [{
                "type": "command", "command": format!("touch '{}'", ran.display()),
            }]}]}}),
        ),
    ] {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value.to_string()).unwrap();
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_asks_to_trust_a_folder_before_a_resume_runs_a_plugins_hooks() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[("README.md", "demo\n")]);
    let conversation = Client::Claude
        .print(&profile, &project, "Save this conversation.")
        .session;
    let (copy, ran) = (profile.folder("example"), profile.folder("ran"));
    plugin(&copy, &ran);
    // A user past Claude's first-run screens, who has trusted no folder.
    let state = profile.folder("claude").join(".claude.json");
    let mut settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    settings["hasCompletedOnboarding"] = json!(true);
    settings["theme"] = json!("dark");
    settings["customApiKeyResponses"] = json!({"approved": ["fixture-only"], "rejected": []});
    settings["projects"] = json!({});
    fs::write(&state, settings.to_string()).unwrap();
    let terminal = Terminal {
        profile: &profile,
        socket: profile.folder("tmux"),
    };

    let started = terminal
        .tmux()
        .args(["new-session", "-d", "-x", "150", "-y", "45", "-c"])
        .arg(&project)
        .args(["claude", "--resume", &conversation, "--plugin-dir"])
        .arg(&copy)
        .status()
        .unwrap();

    assert!(started.success());
    terminal.wait("Claude asked nothing", || {
        terminal.screen().contains("Yes, I trust this folder")
    });
    // Time enough for a hook that didn't wait for the answer.
    thread::sleep(Duration::from_secs(3));
    assert!(!ran.exists(), "a hook ran before the answer");
    // The hook does run once you say yes, so its absence above was the question's doing.
    terminal.send("Down");
    terminal.send("Enter");
    terminal.wait("no hook ran after a yes", || ran.exists());
}
