//! Claude's own trust question, which only a terminal shows.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    super::{
        model::Model,
        profile::{Profile, succeeded},
    },
    launch::say_yes,
};

/// How long a program may take to show its first screen.
const DEADLINE: Duration = Duration::from_mins(1);

/// A terminal of the case's own, which a program of `profile`'s user fills.
struct Terminal<'a> {
    profile: &'a Profile,
    socket: PathBuf,
}

impl<'a> Terminal<'a> {
    /// One that runs `command` in `folder`.
    fn running(profile: &'a Profile, folder: &Path, command: &str) -> Self {
        let terminal = Self {
            profile,
            socket: profile.folder("tmux"),
        };
        let folder = folder.to_str().unwrap();
        terminal.tmux(&[
            "new-session",
            "-d",
            "-x",
            "160",
            "-y",
            "50",
            "-c",
            folder,
            command,
        ]);
        terminal
    }

    fn tmux(&self, arguments: &[&str]) -> String {
        let output = self
            .profile
            .command("tmux")
            // Claude would ask about an API key it doesn't know, but takes a token.
            .env_remove("ANTHROPIC_API_KEY")
            .env("ANTHROPIC_AUTH_TOKEN", "fixture-only")
            .arg("-S")
            .arg(&self.socket)
            .args(["-f", "/dev/null"])
            .args(arguments)
            .output()
            .unwrap();
        succeeded(&output, "tmux")
    }

    /// The first screen that shows one of `texts`.
    fn screen(&self, texts: &[&str]) -> String {
        let end = Instant::now() + DEADLINE;
        loop {
            let screen = self.tmux(&["capture-pane", "-p"]);
            if texts.iter().any(|text| screen.contains(text)) {
                return screen;
            }
            assert!(Instant::now() < end, "none of {texts:?} in:\n{screen}");
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Terminal<'_> {
    fn drop(&mut self) {
        let _ = self
            .profile
            .command("tmux")
            .arg("-S")
            .arg(&self.socket)
            .arg("kill-server")
            .output();
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_asks_its_own_trust_question_but_not_after_your_yes_to_tj() {
    // What each screen says, whichever Claude version draws it.
    let (question, opened) = ("trust", "Claude Code v");
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[]);
    let record = profile.folder("claude").join(".claude.json");
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    // A user who has opened Claude before.
    let known = json!({"hasCompletedOnboarding": true, "theme": "dark", "later": {"kept": 1}});
    fs::write(&record, known.to_string()).unwrap();
    say_yes(&profile, &project);

    let plain = Terminal::running(&profile, &project, "claude");
    let screen = plain.screen(&[question, opened]);
    drop(plain);
    assert!(screen.contains(question), "{screen}");

    let tj = Terminal::running(&profile, &project, "tj claude");
    let screen = tj.screen(&[question, opened]);
    assert!(!screen.contains(question), "{screen}");
    drop(tj);
    let kept: Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    assert_eq!(kept["later"], known["later"], "{kept}");
}
