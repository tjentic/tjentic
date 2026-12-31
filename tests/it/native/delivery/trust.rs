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

/// The paths and the reach of Claude's own answers, which TJ goes by.
#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_asks_only_where_its_answer_would_cover_more_than_your_yes() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let record = profile.folder("claude").join(".claude.json");
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    let known = json!({"hasCompletedOnboarding": true, "theme": "dark"});
    fs::write(&record, known.to_string()).unwrap();
    let source = profile.project("source", &[("a", "")]);
    let git = |folder: &Path, arguments: &[&str]| {
        let mut command = profile.command("git");
        command.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
        let output = command.args(arguments).current_dir(folder).output();
        succeeded(&output.unwrap(), "git");
    };
    git(&source, &["commit", "-q", "--allow-empty", "-m", "first"]);
    for (bare, worktree) in [
        ("app.git", "of-app"),
        ("work/.bare", "work/main"),
        ("beside/.git", "beside/main"),
        ("hidden", "of-hidden"),
    ] {
        let [bare, worktree] = [bare, worktree].map(|name| profile.folder(name));
        let from = source.to_str().unwrap();
        git(
            &source,
            &["clone", "-q", "--bare", from, bare.to_str().unwrap()],
        );
        let tree = worktree.to_str().unwrap();
        git(&bare, &["worktree", "add", "-q", "-b", "tree", tree]);
    }
    profile.project("re\u{301}sume\u{301}", &[]);
    let alone = profile.folder("alone");
    fs::create_dir_all(&alone).unwrap();
    fs::write(alone.join("CLAUDE.md"), "").unwrap();

    for (folder, asks) in [
        ("of-app", false),
        ("work/main", false),
        // Claude's composed name for it is another folder except on macOS.
        ("re\u{301}sume\u{301}", !cfg!(target_os = "macos")),
        ("beside/main", true),
        ("of-hidden", true),
        ("alone", true),
    ] {
        let folder = profile.folder(folder);
        say_yes(&profile, &folder);

        let tj = Terminal::running(&profile, &folder, "tj claude");
        let screen = tj.screen(&["trust", "Claude Code v"]);

        assert_eq!(screen.contains("trust"), asks, "{screen}");
    }
}
