//! `tj claude` through its launcher, with a stand-in `claude` that records how it was started,
//! a local GitHub serving the marketplace and the plugins' tarballs, and a real store.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use tempfile::TempDir;
use tj::{domain::session::Handle, sqlite::Store};
use uuid::Uuid;

use super::{Reaper, plugins::GitHub, scratch, state};

const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
const DESIGN: &str = "dddddddddddddddddddddddddddddddddddddddd";
const PERSONAL: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const RUST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// What the stand-in exits with, so the case sees `tj claude` pass it on.
const EXIT: i32 = 7;

/// The stand-in `claude`: it writes each argument on a line of `args`, its folder to `cwd`, the
/// session markers it was given to `markers`, and TJ's instructions to `instructions`, all in
/// the folder named by its own location's parent, then exits with [`EXIT`]. With `STAND_IN_WAIT`
/// set it writes its process ID to `pid` instead and runs until it is ended.
const STAND_IN: &str = r#"#!/bin/sh
out="$(dirname "$0")/.."
printf '%s\n' "$PWD" > "$out/cwd"
printf '%s|%s|%s\n' "$CLAUDECODE" "$CLAUDE_CODE_SESSION_ID" "$CODEX_THREAD_ID" > "$out/markers"
: > "$out/args"
next=
for argument in "$@"; do
    printf '%s\n' "$argument" >> "$out/args"
    if [ "$next" = instructions ]; then cp "$argument" "$out/instructions"; fi
    next=
    if [ "$argument" = --append-system-prompt-file ]; then next=instructions; fi
done
if [ -n "$STAND_IN_WAIT" ]; then
    printf '%s\n' "$$" > "$out/pid.part" && mv "$out/pid.part" "$out/pid"
    exec sleep 600
fi
exit 7
"#;

/// A scratch user with the stand-in first on `PATH`, a local GitHub and a project that selects
/// `rust`.
struct Rig {
    root: TempDir,
    github: GitHub,
    project: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let stand_in = bin.join("claude");
        fs::write(&stand_in, STAND_IN).unwrap();
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
        // No `gh` login: the launcher asks GitHub without a token.
        let gh = bin.join("gh");
        fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let github = GitHub::start();
        github.marketplace(
            MARKETPLACE,
            &[("design", DESIGN), ("personal", PERSONAL), ("rust", RUST)],
        );
        for (plugin, pin) in [("design", DESIGN), ("personal", PERSONAL), ("rust", RUST)] {
            github.publish(
                plugin,
                pin,
                &[(
                    "skills/conventions/rules/SKILL.md",
                    &format!("---\nname: rules\n---\n{plugin}'s rule at {pin}.\n"),
                )],
                &[],
            );
        }
        let project = root.path().join("project");
        let settings = r#"{"enabledPlugins": {"rust@tjentic": true, "old@tjentic-rust": true, "other@elsewhere": true}}"#;
        let codex = "[plugins.\"rust@tjentic\"]\nenabled = true\n";
        for (path, text) in [
            (".claude/settings.json", settings),
            (".codex/config.toml", codex),
        ] {
            let file = project.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        git(&project, &["init", "--quiet"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "--quiet", "-m", "Select rust"]);
        Self {
            root,
            github,
            project,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// `tj claude` in `folder`, from a plain shell, or from inside the Claude session `inside`.
    fn claude(&self, folder: &Path, inside: Option<&str>) -> Output {
        self.command(folder, inside).output().unwrap()
    }

    /// The command [`Self::claude`] runs.
    fn command(&self, folder: &Path, inside: Option<&str>) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.root.path());
        let path = std::env::join_paths(
            std::iter::once(self.path("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        command
            .arg("claude")
            .current_dir(folder)
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("TJ_GITHUB_API", self.github.api().as_str())
            .stdin(Stdio::null());
        if let Some(session) = inside {
            command
                .env("CLAUDECODE", "1")
                .env("CLAUDE_CODE_SESSION_ID", session);
        }
        command
    }

    fn arguments(&self) -> Vec<String> {
        fs::read_to_string(self.path("args"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn git(folder: &Path, arguments: &[&str]) {
    fs::create_dir_all(folder).unwrap();
    let status = Command::new("git")
        .args(["-c", "user.name=TJ", "-c", "user.email=tj@example.com"])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success(), "git {arguments:?}");
}

/// The value after the first `flag` in `arguments`.
fn after<'a>(arguments: &'a [String], flag: &str) -> &'a str {
    let at = arguments
        .iter()
        .position(|argument| argument == flag)
        .unwrap_or_else(|| panic!("no {flag} in {arguments:#?}"));
    &arguments[at + 1]
}

#[test]
fn claude_starts_in_the_folder_on_the_pinned_plugins_and_passes_on_its_exit_code() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let folder = rig.project.join("src");
    fs::create_dir_all(&folder).unwrap();

    let output = rig.claude(&folder, None);

    assert_eq!(
        output.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::canonicalize(fs::read_to_string(rig.path("cwd")).unwrap().trim()).unwrap(),
        fs::canonicalize(&folder).unwrap()
    );
    let arguments = rig.arguments();
    let session: Uuid = after(&arguments, "--session-id").parse().unwrap();
    assert_eq!(after(&arguments, "--system-prompt-snapshot"), "off");
    let folders: Vec<&String> = arguments
        .iter()
        .zip(arguments.iter().skip(1))
        .filter(|(flag, _)| *flag == "--plugin-dir")
        .map(|(_, folder)| folder)
        .collect();
    let revisions = state(rig.root.path()).join("revisions");
    for plugin in ["design", "personal", "rust"] {
        assert!(
            folders
                .iter()
                .any(|folder| Path::new(folder).starts_with(revisions.join(plugin))),
            "{plugin} isn't loaded from TJ's copy: {folders:#?}"
        );
    }
    // The monitor plugin, which runs this build's `tj watch`.
    let monitor = folders.last().unwrap();
    let monitors =
        fs::read_to_string(Path::new(monitor).join("monitors").join("monitors.json")).unwrap();
    assert!(monitors.contains(" watch"), "{monitors}");
    let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
    for identity in [
        "design@tjentic",
        "personal@tjentic",
        "rust@tjentic",
        "old@tjentic-rust",
    ] {
        assert_eq!(settings["enabledPlugins"][identity], false, "{settings}");
    }
    assert!(settings["enabledPlugins"].get("other@elsewhere").is_none());
    let tools: Value = serde_json::from_str(after(&arguments, "--mcp-config")).unwrap();
    assert_eq!(
        tools["mcpServers"]["tj"]["args"],
        serde_json::json!(["mcp"])
    );
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    for (plugin, pin) in [("design", DESIGN), ("personal", PERSONAL), ("rust", RUST)] {
        assert_eq!(
            instructions
                .matches(&format!("{plugin}'s rule at {pin}."))
                .count(),
            1,
            "{instructions}"
        );
    }
    assert!(instructions.contains("tj handoff"));
    // The launch was recorded and ended, with the session it started.
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let recorded = store
        .session(Handle::new(tj::domain::client::Client::Claude, session))
        .unwrap()
        .expect("the session is recorded");
    assert!(matches!(
        recorded.state(),
        tj::domain::session::State::Ended { .. }
    ));
    assert!(store.groups().unwrap().is_empty());
    // The launch's own folder went with it.
    assert_eq!(
        fs::read_dir(state(rig.root.path()).join("launches"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn a_session_inside_another_gets_none_of_its_markers() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let parent = Uuid::new_v4().to_string();

    let output = rig.claude(&rig.project, Some(&parent));

    assert_eq!(output.status.code(), Some(EXIT), "{output:?}");
    assert_eq!(fs::read_to_string(rig.path("markers")).unwrap(), "||\n");
    assert_ne!(after(&rig.arguments(), "--session-id"), parent);
}

#[test]
fn a_plugin_that_cannot_be_downloaded_refuses_the_start_and_names_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.github.unpublish("rust", RUST);

    let output = rig.claude(&rig.project, None);

    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("rust") && errors.contains(RUST), "{errors}");
    assert!(!rig.path("args").exists(), "Claude started anyway");
}

/// Waits up to a minute for `done`, failing with `what` if it never holds.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_mins(1);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the process `pid` still exists.
fn exists(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn a_killed_launch_s_client_holds_and_group_go_with_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let mut command = rig.command(&rig.project, None);
    command
        .env("STAND_IN_WAIT", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut launch = command.spawn().unwrap();
    eventually("the stand-in never started", || rig.path("pid").exists());
    let client = fs::read_to_string(rig.path("pid"))
        .unwrap()
        .trim()
        .to_owned();
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    assert!(
        !store.holds().unwrap().is_empty(),
        "the launch holds no copies"
    );
    assert_eq!(store.groups().unwrap().len(), 1);

    launch.kill().unwrap();
    launch.wait().unwrap();

    eventually("the runtime never ended the client", || !exists(&client));
    eventually("the client's group is still recorded", || {
        store.groups().unwrap().is_empty()
    });
    eventually("the killed launch still holds copies", || {
        store.holds().unwrap().is_empty()
    });
}
