//! The skill that covers a step, put in front of the model before the step: TJ's hook in each
//! client's own screen, which `tmux` holds, since Claude runs hooks another way in print mode.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use serde_json::json;

use super::{
    super::{client::Client, model::Model, profile::Profile},
    launch, occurrences,
};
use crate::local_github::GitHub;

const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
const NOTES: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// How long the screen may take to open or to answer.
const DEADLINE: Duration = Duration::from_mins(1);

/// The last line of the covering skill, whose text is far longer than either client passes on
/// from a hook without being told to.
pub(super) const LAST: &str = "Marker: the last line of the pages skill.";

/// The last line of a skill that covers no step, so an agent has it only by opening it. Its text
/// is longer than Claude takes from a hook at once.
pub(super) const REPORTS_LAST: &str = "Marker: the last line of the reports skill.";

/// The last line of a skill that covers no step and that no agent opens.
pub(super) const UNOPENED_LAST: &str = "Marker: the last line of the unopened skill.";

/// A local GitHub whose marketplace pins `notes`, with a skill for pages, and two that cover no
/// step.
pub(in crate::native) fn github() -> GitHub {
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[("notes", NOTES)]);
    let skill = format!(
        "---\nname: pages\ndescription: Use when writing a page.\nmetadata:\n  \
         covers-files: \"docs/**\"\n---\n{}{LAST}\n",
        "Write each page for the reader who has never seen it before.\n".repeat(1_600)
    );
    let reports = format!(
        "---\nname: reports\ndescription: Use when reporting.\n---\n{}{REPORTS_LAST}\n",
        "Open each report with what is different for its reader.\n".repeat(400)
    );
    let unopened =
        format!("---\nname: unopened\ndescription: Use when asked.\n---\n{UNOPENED_LAST}\n");
    let manifest = r#"{"name": "notes"}"#;
    github.publish(
        "notes",
        NOTES,
        &[
            (".claude-plugin/plugin.json", manifest),
            (".codex-plugin/plugin.json", manifest),
            ("skills/pages/SKILL.md", &skill),
            ("skills/reports/SKILL.md", &reports),
            ("skills/unopened/SKILL.md", &unopened),
        ],
        &[],
    );
    github
}

/// A trusted project that selects `notes` and has a `docs` folder. Its own Claude hook records each
/// call.
pub(in crate::native) fn project(profile: &Profile) -> PathBuf {
    let settings = json!({
        "extraKnownMarketplaces": {"acme": {"source": {"source": "github", "repo": "acme/marketplace"}}},
        "enabledPlugins": {"notes@acme": true},
        "permissions": {"allow": ["Write", "Edit", "Bash(git push:*)"]},
        "hooks": {"PreToolUse": [{"matcher": "Write", "hooks": [
            {"type": "command", "command": "echo call >> \"$CLAUDE_PROJECT_DIR/seen\""},
        ]}]},
    });
    let project = profile.project(
        "project",
        &[
            (".claude/settings.json", &settings.to_string()),
            (
                ".codex/config.toml",
                "[plugins.\"notes@acme\"]\nenabled = true\n",
            ),
            (
                ".tjentic/config.toml",
                "[gates.skills.unread]\nmode = \"refuse\"\n\
                 [gates.skills.unchecked]\nmode = \"refuse\"\n",
            ),
            ("docs/first.md", "x\n"),
        ],
    );
    launch::say_yes(profile, &project);
    project
}

/// A client's own screen, as `tj claude` or `tj codex` opens it, in a `tmux` server of the case's own.
struct Screen {
    tmux: PathBuf,
}

impl Screen {
    /// The screen of `client` in `folder`, whose first questions the user has answered.
    fn open(client: Client, profile: &Profile, github: &GitHub, folder: &Path) -> Self {
        let answers = json!({
            "hasCompletedOnboarding": true,
            "customApiKeyResponses": {"approved": ["fixture-only"], "rejected": []},
        });
        fs::create_dir_all(profile.folder("claude")).unwrap();
        fs::write(profile.folder("claude/.claude.json"), answers.to_string()).unwrap();
        let config = profile.folder("codex/config.toml");
        let settings = format!(
            "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n{}",
            fs::read_to_string(&config).unwrap()
        );
        fs::write(config, settings).unwrap();
        let screen = Self {
            tmux: profile.folder("tmux"),
        };
        let (name, ready) = match client {
            Client::Claude => ("claude", '❯'),
            Client::Codex => ("codex", '›'),
        };
        let started = screen
            .command(profile.command("tmux"))
            .args([
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-x",
                "160",
                "-y",
                "50",
            ])
            .args([env!("CARGO_BIN_EXE_tj"), name, "--github-api"])
            .arg(github.api().as_str())
            .current_dir(folder)
            .status()
            .unwrap();
        assert!(started.success());
        screen.wait("the screen isn't ready", || screen.shown().contains(ready));
        screen
    }

    fn command(&self, mut tmux: Command) -> Command {
        tmux.arg("-S").arg(&self.tmux).env_remove("TMUX");
        tmux
    }

    fn tmux(&self, arguments: &[&str]) -> String {
        let output = self
            .command(Command::new("tmux"))
            .args(arguments)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn shown(&self) -> String {
        self.tmux(&["capture-pane", "-p"])
    }

    /// Wait until `done`, failing with what the screen shows.
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + DEADLINE;
        while !done() {
            assert!(Instant::now() < deadline, "{what}:\n{}", self.shown());
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Wait until the turn has ended, since a client refuses a command of its own before.
    fn rests(&self) {
        self.wait("the turn never ended", || {
            let shown = self.shown();
            thread::sleep(Duration::from_millis(700));
            !shown.contains("to interrupt") && self.shown() == shown
        });
    }

    /// Type `prompt` and send it.
    fn send(&self, model: &Model, prompt: &str) {
        model.only_when_asked(prompt);
        self.tmux(&["send-keys", "-l", prompt]);
        self.wait("the prompt isn't typed", || self.shown().contains(prompt));
        self.tmux(&["send-keys", "Enter"]);
    }

    /// Send `prompt`, and wait for the result of the call `call` that its turn makes.
    fn ask(&self, model: &Model, prompt: &str, call: &str) -> String {
        self.send(model, prompt);
        self.wait("the call has no result", || model.output(call).is_some());
        model.output(call).unwrap()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

fn stops_a_covered_step_once_with_the_whole_skill_until_a_compaction(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = github();
    let project = project(&profile);
    let page = project.join("docs/page.md");
    let write = || match client {
        Client::Claude => model.call_claude("Write", json!({"file_path": page, "content": "x"})),
        Client::Codex => {
            let command = json!({"cmd": "echo x > docs/page.md"});
            model.call_codex(None, "exec_command", command)
        }
    };
    let screen = Screen::open(client, &profile, &github, &project);

    let answer = screen.ask(&model, "Write the page.", &write());

    assert!(
        answer.contains("notes:pages covers docs/page.md"),
        "{answer}"
    );
    let given = model
        .requests()
        .iter()
        .any(|request| occurrences(request, LAST) == 1);
    assert!(given, "no request has the skill's text whole: {answer}");
    assert!(!page.exists());

    let answer = screen.ask(&model, "Write it again.", &write());

    assert!(page.exists(), "{answer}");
    let requests = model.requests();
    let most = requests.iter().map(|request| occurrences(request, LAST));
    assert_eq!(most.max(), Some(1), "the skill is given once");

    // The hook keeps what each agent has had in the launch's folder, and forgets it there.
    let had = || {
        let state = crate::state(&profile.folder(""));
        let launches = fs::read_dir(state.join("launches")).unwrap();
        launches.flatten().any(|launch| {
            let files = fs::read_dir(launch.path()).unwrap().flatten();
            files
                .map(|file| file.file_name())
                .any(|name| name.to_string_lossy().starts_with("had-"))
        })
    };
    assert!(had());
    screen.rests();
    screen.send(&model, "/compact");
    screen.wait("nothing is forgotten", || !had());
    // Claude refuses to write over a file whose text the compaction dropped, before any hook.
    fs::remove_file(&page).unwrap();
    screen.ask(&model, "Write it once more.", &write());
    assert!(had() && !page.exists(), "the call wasn't stopped again");

    if matches!(client, Client::Claude) {
        // The project's own hook ran beside TJ's.
        let seen = fs::read_to_string(project.join("seen")).unwrap();
        assert_eq!(seen.lines().count(), 3);
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_s_screen_stops_a_covered_step_once_with_the_whole_skill_until_a_compaction() {
    stops_a_covered_step_once_with_the_whole_skill_until_a_compaction(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_s_screen_stops_a_covered_step_once_with_the_whole_skill_until_a_compaction() {
    stops_a_covered_step_once_with_the_whole_skill_until_a_compaction(Client::Codex);
}

fn stops_a_push_once_until_its_files_are_checked(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = github();
    let project = project(&profile);
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.args(["-c", "user.name=T", "-c", "user.email=t@example.com"]);
        git.args(arguments).current_dir(&project).output().unwrap()
    };
    let origin = profile.folder("origin.git");
    let origin = origin.to_str().unwrap();
    fs::write(project.join("docs/page.md"), "x\n").unwrap();
    for arguments in [
        &["add", ".", ":!docs/page.md"][..],
        &["commit", "--message=Start"],
        &["branch", "--move", "main"],
        &["clone", "--bare", ".", origin],
        &["remote", "add", "origin", origin],
        &["fetch", "origin"],
        &["remote", "set-head", "origin", "main"],
        &["checkout", "-b", "work"],
        &["add", "docs/page.md"],
        &["commit", "--message=Add the page"],
    ] {
        let output = git(arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }
    let pushed = || {
        let found = git(&["ls-remote", "origin", "refs/heads/work"]);
        !found.stdout.is_empty()
    };
    let push = || match client {
        Client::Claude => model.call_claude("Bash", json!({"command": "git push origin work"})),
        Client::Codex => {
            model.call_codex(None, "exec_command", json!({"cmd": "git push origin work"}))
        }
    };
    let screen = Screen::open(client, &profile, &github, &project);

    let answer = screen.ask(&model, "Push the branch.", &push());

    for needed in ["- docs/page.md: notes:pages", LAST] {
        let mut requests = model.requests().into_iter();
        let given = requests.any(|request| occurrences(&request, needed) > 0);
        assert!(given, "no request has {needed:?}: {answer}");
    }
    assert!(!pushed());

    let answer = screen.ask(&model, "Push it again.", &push());

    assert!(pushed(), "{answer}");
    assert!(
        crate::state(&profile.folder(""))
            .join("skills-checked")
            .exists()
    );
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_s_screen_stops_a_push_once_until_its_files_are_checked() {
    stops_a_push_once_until_its_files_are_checked(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_s_screen_stops_a_push_once_until_its_files_are_checked() {
    stops_a_push_once_until_its_files_are_checked(Client::Codex);
}
