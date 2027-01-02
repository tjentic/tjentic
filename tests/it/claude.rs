//! `tj claude` through its launcher, with a stand-in `claude` that records how it was started,
//! a local GitHub serving the marketplace and the plugins' tarballs, and a real store.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use newtype_uuid::TypedUuid;
use nix::sys::signal::Signal;
use serde_json::{Value, json};
use tempfile::TempDir;
use tj::{
    domain::{
        client::Client,
        session::{Handle, Host, Launch, Placement, Wrapper},
    },
    processes::Table,
    sqlite::Store,
};
use uuid::Uuid;

use super::{
    Reaper,
    local_github::{GitHub, settings},
    say_yes, scratch, signal, stand_in, state,
};

pub(super) const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
const ACME: &str = "dddddddddddddddddddddddddddddddddddddddd";
const LAMBDA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
pub(super) const EXAMPLE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// What the stand-in exits with, so the case sees `tj claude` pass it on.
pub(super) const EXIT: i32 = 7;

/// The stand-in `claude`: it writes each argument on a line of `args`, its folder to `cwd`, the
/// session markers it was given to `markers`, the `GIT_` variables it was given to `git-env`,
/// TJ's instructions to `instructions`, its subagents' to `subagents` and the clone's memory index
/// to `index`, all in the folder named by its own location's parent. A new conversation, or what it adds to a resumed one, it records in Claude's history,
/// as Claude does, unless
/// `STAND_IN_NO_RECORD` is set. It runs `STAND_IN_AGENT`, if set, as its agent's shell would, with
/// what that prints in `agent`. Run without a screen, as a subagent, it writes its arguments to
/// `subagent-args` and TJ's instructions to `subagent-instructions`, and becomes the script
/// `STAND_IN_SUBAGENT`. Otherwise it exits with [`EXIT`]. With `STAND_IN_WAIT` set it writes
/// its process ID to `pid` instead and runs until it is ended. Asked for its limits, it only
/// prints `usage.json` from the same folder, which says it is at none until a test writes another,
/// and writes a setting of a test's own, then the variables it must not get, to `usage-env`.
const STAND_IN: &str = r#"#!/bin/sh
out="$(dirname "$0")/.."
case " $* " in
*" --input-format=stream-json "*) printf '%s|%s|%s|%s\n' "$TJ_TEST_SETTING" "$CLAUDECODE" "$CLAUDE_CODE_SESSION_ID" "$GIT_INDEX_FILE" > "$out/usage-env"; cat "$out/usage.json" 2> /dev/null; exit 0 ;;
esac
if [ "$1" = -p ]; then
    printf '%s\n' "$@" > "$out/subagent-args"
    next=
    for argument in "$@"; do
        if [ "$next" = instructions ]; then cp "$argument" "$out/subagent-instructions"; fi
        if [ "$next" = session ]; then session="$argument"; fi
        next=
        if [ "$argument" = --append-system-prompt-file ]; then next=instructions; fi
        if [ "$argument" = --session-id ]; then next=session; fi
    done
    export out CLAUDECODE=1 CLAUDE_CODE_SESSION_ID="$session"
    exec sh -c "$STAND_IN_SUBAGENT"
fi
printf '%s\n' "$PWD" > "$out/cwd"
printf '%s|%s|%s\n' "$CLAUDECODE" "$CLAUDE_CODE_SESSION_ID" "$CODEX_THREAD_ID" > "$out/markers"
env | grep '^GIT_' | sort > "$out/git-env" || true
: > "$out/args"
# The memory index as this start finds it.
git="$(git rev-parse --path-format=absolute --git-common-dir 2> /dev/null || true)"
cp "$git/tjentic/memory/notes/MEMORY.md" "$out/index" 2> /dev/null || rm -f "$out/index"
next=
session=
for argument in "$@"; do
    printf '%s\n' "$argument" >> "$out/args"
    if [ "$next" = instructions ]; then cp "$argument" "$out/instructions"; fi
    if [ "$next" = subagents ]; then cp "$argument" "$out/subagents"; fi
    if [ "$next" = session ]; then session="$argument"; fi
    next=
    if [ "$argument" = --append-system-prompt-file ]; then next=instructions; fi
    if [ "$argument" = --append-subagent-system-prompt-file ]; then next=subagents; fi
    if [ "$argument" = --session-id ] || [ "$argument" = --resume ]; then next=session; fi
done
if [ -n "$session" ] && [ -z "$STAND_IN_NO_RECORD" ]; then
    mkdir -p "$CLAUDE_CONFIG_DIR/projects/stand-in"
    file="$(ls "$CLAUDE_CONFIG_DIR"/projects/*/"$session.jsonl" 2> /dev/null || true)"
    file="${file:-$CLAUDE_CONFIG_DIR/projects/stand-in/$session.jsonl}"
    printf '{"type":"user","sessionId":"%s","cwd":"%s","message":{"content":"go"}}\n' \
        "$session" "$PWD" >> "$file"
fi
if [ -n "$STAND_IN_AGENT" ]; then
    export out CLAUDECODE=1 CLAUDE_CODE_SESSION_ID="$session" CLIENT="$$"
    sh -c "$STAND_IN_AGENT" > "$out/agent" 2>&1
fi
if [ -n "$STAND_IN_WAIT" ]; then
    printf '%s\n' "$$" > "$out/pid.part" && mv "$out/pid.part" "$out/pid"
    exec sleep 600
fi
exit 7
"#;

/// A scratch user with the stand-in first on `PATH`, a local GitHub whose marketplace lists
/// `acme`, `lambda` and `example`, each with an always-on skill and an ordinary one, and a
/// project that selects only `example`, which the user trusts.
pub(super) struct Rig {
    pub(super) root: TempDir,
    pub(super) github: GitHub,
    pub(super) project: PathBuf,
}

impl Rig {
    pub(super) fn new() -> Self {
        let rig = Self::untrusted();
        rig.trust(&rig.project);
        rig
    }

    /// As [`Self::new`], before the user trusts the project.
    pub(super) fn untrusted() -> Self {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let stand_in = bin.join("claude");
        fs::write(&stand_in, STAND_IN).unwrap();
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
        let usage = r#"{"type":"control_response","response":{"subtype":"success","response":{"rate_limits":{"limits":[]}}}}"#;
        fs::write(root.path().join("usage.json"), usage).unwrap();
        // No `gh` login: the launcher asks GitHub without a token.
        let gh = bin.join("gh");
        fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let github = GitHub::start();
        github.marketplace(
            MARKETPLACE,
            &[("acme", ACME), ("lambda", LAMBDA), ("example", EXAMPLE)],
        );
        for (plugin, pin) in [("acme", ACME), ("lambda", LAMBDA), ("example", EXAMPLE)] {
            github.publish(
                plugin,
                pin,
                &[
                    (".claude-plugin/plugin.json", MANIFEST),
                    (
                        "skills/conventions/rules/SKILL.md",
                        &format!(
                            "---\nname: rules\nmetadata:\n  always-on: true\n---\n{plugin}'s rule at {pin}.\n"
                        ),
                    ),
                    (
                        "skills/tasks/guide/SKILL.md",
                        &format!("---\nname: guide\n---\n{plugin}'s guide at {pin}.\n"),
                    ),
                ],
                &[],
            );
        }
        let project = root.path().join("project");
        let settings = &settings(&["example@acme", "other@elsewhere"]);
        let codex = "[plugins.\"example@acme\"]\nenabled = true\n";
        for (path, text) in [
            (".claude/settings.json", settings.as_str()),
            (".codex/config.toml", codex),
        ] {
            let file = project.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        git(&project, &["init", "--quiet"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "--quiet", "-m", "Select example"]);
        Self {
            root,
            github,
            project,
        }
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Say yes to an agent's start in `folder`.
    pub(super) fn trust(&self, folder: &Path) {
        say_yes(self.root.path(), &state(self.root.path()), folder);
    }

    /// `tj claude` in `folder`, from a plain shell, or from inside the Claude session `inside`.
    pub(super) fn claude(&self, folder: &Path, inside: Option<&str>) -> Output {
        self.command(folder, inside).output().unwrap()
    }

    /// The command [`Self::claude`] runs.
    pub(super) fn command(&self, folder: &Path, inside: Option<&str>) -> Command {
        self.launcher("claude", folder, inside)
    }

    /// `tj codex` in `folder`, from a plain shell, as [`Self::with_codex`] sets up.
    pub(super) fn codex_command(&self, folder: &Path) -> Command {
        self.launcher("codex", folder, None)
    }

    /// `tj` in `folder`, from a plain shell, with the rig's clients on `PATH`.
    pub(super) fn tj(&self, folder: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.root.path());
        let path = std::env::join_paths(
            std::iter::once(self.path("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        command
            .current_dir(folder)
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .stdin(Stdio::null());
        command
    }

    /// `tj <client>` in `folder`, from a plain shell, or from inside the Claude session `inside`.
    fn launcher(&self, client: &str, folder: &Path, inside: Option<&str>) -> Command {
        let mut command = self.tj(folder);
        command.args([client, "--github-api", self.github.api().as_str()]);
        if let Some(session) = inside {
            command
                .env("CLAUDECODE", "1")
                .env("CLAUDE_CODE_SESSION_ID", session);
        }
        command
    }

    /// Put a stand-in `codex` among the executables: an app-server double that answers what a
    /// launch asks and logs the environment it started with to `app-server.env`.
    pub(super) fn with_codex(&self) {
        stand_in("app_server", &self.path("bin/codex"));
    }

    /// The arguments Codex's stand-in last started its screen with.
    pub(super) fn codex_arguments(&self) -> Vec<String> {
        fs::read_to_string(self.path("codex-args"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn arguments(&self) -> Vec<String> {
        fs::read_to_string(self.path("args"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Rig {
    /// Have the clone's personal layer select `notes@journal`, and Claude's record hold the
    /// installs `records` of it, written beside a tree whose one always-on skill is `pace`, beside
    /// an ordinary skill `quiz`.
    fn personal_notes(&self, records: &[Value]) {
        self.personal("notes@journal", records);
    }

    /// As [`Self::personal_notes`], for the plugin `identity`.
    pub(super) fn personal(&self, identity: &str, records: &[Value]) {
        let layer = self.project.join(".git").join("tjentic");
        fs::create_dir_all(&layer).unwrap();
        fs::write(
            layer.join("config.toml"),
            format!("plugins = [\"{identity}\"]\n"),
        )
        .unwrap();
        let manifest = self.path("installs/notes/.claude-plugin/plugin.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(manifest, MANIFEST).unwrap();
        let skill = self.path("installs/notes/skills/conventions/pace/SKILL.md");
        fs::create_dir_all(skill.parent().unwrap()).unwrap();
        // As a checkout on Windows may hold it.
        fs::write(
            &skill,
            "---\r\nname: pace\r\nmetadata:\r\n  always-on: true\r\n---\r\nnotes' rule.\r\n",
        )
        .unwrap();
        let quiz = self.path("installs/notes/skills/tasks/quiz/SKILL.md");
        fs::create_dir_all(quiz.parent().unwrap()).unwrap();
        fs::write(&quiz, "---\nname: quiz\n---\nnotes' quiz.\n").unwrap();
        let record = self.path("claude/plugins/installed_plugins.json");
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        let installs = serde_json::json!({"version": 2, "plugins": {identity: records}});
        fs::write(record, installs.to_string()).unwrap();
    }
}

/// A plugin's manifest for Claude, naming its skills' folders as the publishers' do.
pub(super) const MANIFEST: &str = r#"{"skills": ["./skills/conventions/", "./skills/tasks/"]}"#;

pub(super) fn git(folder: &Path, arguments: &[&str]) {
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
pub(super) fn after<'a>(arguments: &'a [String], flag: &str) -> &'a str {
    let at = arguments
        .iter()
        .position(|argument| argument == flag)
        .unwrap_or_else(|| panic!("no {flag} in {arguments:#?}"));
    &arguments[at + 1]
}

#[test]
fn codex_trusts_a_copys_hooks_only_where_the_default_branch_declares_its_marketplace() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.with_codex();
    let launched = || {
        let output = rig.codex_command(&rig.project).output().unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{said}");
        let arguments = rig.codex_arguments().join("\n");
        assert!(arguments.contains("example@tj-"), "{arguments}");
        (arguments, said)
    };

    let (arguments, _) = launched();
    assert!(arguments.contains("trusted_hash"), "{arguments}");

    // The default branch, `origin`'s, declares nothing, so only this branch does.
    let upstream = rig.path("upstream");
    git(&upstream, &["init", "--quiet", "-b", "main"]);
    git(
        &upstream,
        &["commit", "--quiet", "--allow-empty", "-m", "Start"],
    );
    git(&rig.project, &["remote", "add", "origin", "../upstream"]);
    git(&rig.project, &["fetch", "--quiet", "origin"]);
    git(&rig.project, &["remote", "set-head", "origin", "main"]);
    let (arguments, said) = launched();
    assert!(!arguments.contains("trusted_hash"), "{arguments}");
    assert!(said.contains("only this branch takes"), "{said}");
}

#[test]
fn claude_starts_in_the_folder_on_the_pinned_plugins_and_passes_on_its_exit_code() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let folder = rig.project.join("src");
    fs::create_dir_all(&folder).unwrap();
    let asked = rig.record_gh();

    let output = rig.claude(&folder, None);

    assert_eq!(
        output.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(asked.exists(), "gh was not asked for a token");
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
    // The runtime names its copies without links, and macOS's temporary folder is behind one.
    let revisions = fs::canonicalize(state(rig.root.path()))
        .unwrap()
        .join("revisions");
    let loads = |plugin: &str| {
        folders
            .iter()
            .any(|folder| Path::new(folder).starts_with(revisions.join(plugin)))
    };
    assert!(
        loads("example"),
        "example isn't loaded from TJ's copy: {folders:#?}"
    );
    // TJ loads exactly what the project selects, and adds no plugin of its own.
    for plugin in ["acme", "lambda"] {
        assert!(!loads(plugin), "{plugin} is loaded: {folders:#?}");
    }
    // The monitor plugin, which runs this build's `tj watch`.
    let monitor = folders.last().unwrap();
    let monitors =
        fs::read_to_string(Path::new(monitor).join("monitors").join("monitors.json")).unwrap();
    assert!(monitors.contains(" watch"), "{monitors}");
    let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
    // An install of the plugin never takes the place of TJ's copy, and another marketplace's
    // plugin is left as the client has it.
    assert_eq!(
        settings["enabledPlugins"],
        serde_json::json!({"example@acme": false})
    );
    let tools: Value = serde_json::from_str(after(&arguments, "--mcp-config")).unwrap();
    assert_eq!(
        tools["mcpServers"]["tj"]["args"],
        serde_json::json!(["mcp"])
    );
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    assert_eq!(
        instructions
            .matches(&format!("example's rule at {EXAMPLE}."))
            .count(),
        1,
        "{instructions}"
    );
    // Only an always-on skill's text: the client lists the others by name.
    assert!(!instructions.contains("example's guide"), "{instructions}");
    assert!(!instructions.contains("acme's rule"), "{instructions}");
    assert!(!instructions.contains("lambda's rule"), "{instructions}");
    assert!(instructions.contains("tj handoff"));
    // A subagent gets the always-on skills and nothing else.
    assert_eq!(
        fs::read_to_string(rig.path("subagents")).unwrap(),
        format!("<skill name=\"example:rules\">\nexample's rule at {EXAMPLE}.\n</skill>\n")
    );
    // The lane sentence, whole, as the hint and `Lane::purposes` compose it.
    assert!(
        instructions.contains(
            "LANE is the capability the work needs, from L1, the most capable, to L6; TJ sets the \
             model and effort. The lanes: L1 for critical design or an equally consequential \
             evaluation, L2 for high-stakes judgment or review, L3 for investigation or an open \
             local design choice, L4 for specified implementation or an ordinary review, L5 for \
             mechanical work and L6 for clerical work.\n"
        ),
        "{instructions}"
    );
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
    assert_eq!(store.groups().unwrap(), []);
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
    rig.github.unpublish("example", EXAMPLE);

    let output = rig.claude(&rig.project, None);

    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("example") && errors.contains(EXAMPLE),
        "{errors}"
    );
    assert!(!rig.path("args").exists(), "Claude started anyway");
}

#[test]
fn a_skill_whose_keys_tj_can_not_use_is_named_and_the_session_starts() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let winds = "---\nname: winds\nmetadata:\n  covers-dreams: x\n---\nW\n";
    let files = [
        (".claude-plugin/plugin.json", MANIFEST),
        ("skills/tasks/winds/SKILL.md", winds),
    ];
    rig.github.publish("example", EXAMPLE, &files, &[]);

    rig.claude(&rig.project, None);
    let output = rig.claude(&rig.project, None);

    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(EXIT), "{errors}");
    let report = rig.tj(&rig.project).arg("report").output().unwrap();
    let report = String::from_utf8_lossy(&report.stdout);
    assert_eq!(report.matches("covers-dreams").count(), 1, "{report}");
    for said in [errors, report] {
        assert!(
            said.contains("example:winds") && said.contains("covers-dreams"),
            "{said}"
        );
    }
}

/// Waits up to a minute for `done`, failing with `what` if it never holds.
pub(super) fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_mins(1);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the process `pid` still exists.
pub(super) fn exists(pid: &str) -> bool {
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

/// A stand-in `kitten` that writes its arguments to `kitten-args` beside its folder and answers
/// with a new window's number, as Kitty's remote control does.
const KITTEN: &str = r#"#!/bin/sh
out="$(dirname "$0")/.."
: > "$out/kitten-args"
for argument in "$@"; do printf '%s\n' "$argument" >> "$out/kitten-args"; done
echo 42
"#;

impl Rig {
    /// `tj handoff` with `arguments` in the project, from inside the Claude session `sender`,
    /// in a Kitty window with the stand-in `kitten`.
    pub(super) fn handoff(&self, sender: &str, arguments: &[&str]) -> Output {
        self.handoff_as(
            &[("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", sender)],
            arguments,
        )
    }

    /// As [`Self::handoff`], from the session `markers` name, which answers the judgement TJ
    /// asks for with the lane and reason in `arguments`.
    pub(super) fn handoff_as(&self, markers: &[(&str, &str)], arguments: &[&str]) -> Output {
        let asked = self.hand_off(markers, arguments);
        let judgement = serde_json::from_slice::<Value>(&asked.stdout)
            .ok()
            .and_then(|said| said["judgement"].as_str().map(str::to_owned));
        match judgement {
            Some(judgement) => {
                self.hand_off(markers, &[arguments, &["--judgement", &judgement]].concat())
            }
            None => asked,
        }
    }

    /// One `tj handoff` with `arguments`, from the session `markers` name.
    pub(super) fn hand_off(&self, markers: &[(&str, &str)], arguments: &[&str]) -> Output {
        self.tj_in_kitty(markers, &[&["handoff"], arguments].concat())
    }

    /// `tj` with `arguments` in the project, in a Kitty window, from the session `markers` name.
    pub(super) fn tj_in_kitty(&self, markers: &[(&str, &str)], arguments: &[&str]) -> Output {
        self.tj_from(&self.project, markers, arguments)
    }

    /// [`Self::tj_in_kitty`], from `folder`.
    pub(super) fn tj_from(
        &self,
        folder: &Path,
        markers: &[(&str, &str)],
        arguments: &[&str],
    ) -> Output {
        self.kitten();
        let path = std::env::join_paths(
            std::iter::once(self.path("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.root.path());
        command
            .args(arguments)
            .current_dir(folder)
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .envs(markers.iter().copied())
            .stdin(Stdio::null());
        in_kitty(&mut command);
        command.output().unwrap()
    }

    /// Put the stand-in `kitten` among the executables.
    pub(super) fn kitten(&self) {
        let kitten = self.path("bin/kitten");
        fs::write(&kitten, KITTEN).unwrap();
        fs::set_permissions(&kitten, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// `tj item status ITEM --json` in the project.
    pub(super) fn status(&self, item: &str) -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.root.path());
        let output = command
            .args(["item", "status", item, "--json"])
            .current_dir(&self.project)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

#[test]
fn a_handoff_opens_claude_as_the_recipient_which_takes_the_item_on_its_lane() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();

    let offered = rig.handoff(
        &sender,
        &[
            "Review the parser change",
            "--title",
            "Parser review",
            "--lane",
            "L4",
            "--reason",
            "Ordinary review of an agreed change",
        ],
    );

    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap().to_owned();
    let tab: Vec<String> = fs::read_to_string(rig.path("kitten-args"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(after(&tab, "--tab-title"), "Parser review");
    assert_eq!(after(&tab, "--match"), "window_id:3");
    let script = fs::read_to_string(tab.last().unwrap()).unwrap();
    assert!(
        script.contains(&format!(" claude --handoff {transfer}\n")),
        "{script}"
    );
    let status = rig.status("Review the parser change");
    assert_eq!(
        status["owner"],
        Value::Null,
        "a new task is no one's until taken"
    );
    assert_eq!(status["transfers"][0]["state"], "offered");
    assert_eq!(status["transfers"][0]["lane"], "L4");
    assert_eq!(status["transfers"][0]["model"], "sonnet");
    assert_eq!(status["transfers"][0]["effort"], "high");

    // The tab runs this, from the sender's environment.
    let mut recipient = rig.command(&rig.path("home"), None);
    recipient.args(["--handoff", &transfer]);
    fs::create_dir_all(rig.path("home")).unwrap();
    let ran = recipient.output().unwrap();

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(
        fs::canonicalize(fs::read_to_string(rig.path("cwd")).unwrap().trim()).unwrap(),
        fs::canonicalize(&rig.project).unwrap()
    );
    let arguments = rig.arguments();
    assert_eq!(after(&arguments, "--model"), "sonnet");
    assert_eq!(after(&arguments, "--effort"), "high");
    assert!(
        arguments.contains(&"--name=Parser review".to_owned()),
        "{arguments:#?}"
    );
    // The stand-in writes one line per line of an argument, so the prompt starts after `--`.
    let prompt = &arguments[arguments
        .iter()
        .position(|argument| argument == "--")
        .unwrap()
        + 1];
    assert!(
        prompt.starts_with(&format!("TJ handoff {transfer}")),
        "{prompt}"
    );
    let recipient = after(&arguments, "--session-id").to_owned();
    let status = rig.status("Review the parser change");
    assert_eq!(status["owner"], recipient.as_str());
    assert_eq!(status["transfers"][0]["state"], "accepted");
    assert_eq!(status["transfers"][0]["recipient"], recipient.as_str());

    // The recipient now owns it, so it can't hand the same item off again.
    let again = rig.handoff(
        &recipient,
        &[
            "Review the parser change",
            "--lane",
            "L4",
            "--reason",
            "again",
        ],
    );
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("this session owns"));
}

#[test]
fn a_handoff_without_a_lane_or_a_screen_is_refused_before_anything_is_recorded() {
    let rig = Rig::new();
    let sender = Uuid::new_v4().to_string();

    let unlaned = rig.handoff(&sender, &["Task", "--title", "A task"]);

    assert!(!unlaned.status.success());
    assert!(String::from_utf8_lossy(&unlaned.stderr).contains("--lane and --reason"));
    let refused = rig
        .plain_handoff()
        .env("PATH", rig.path("bin"))
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("install tmux"));
}

/// Have `command` run as in a Kitty window.
pub(super) fn in_kitty(command: &mut Command) {
    command
        .env_remove("TMUX")
        .env("KITTY_LISTEN_ON", "unix:/kitty")
        .env("KITTY_WINDOW_ID", "3")
        .env("KITTY_PID", std::process::id().to_string());
}

/// Runs the command it is given, then again with the judgement that asked for, as an agent does.
const JUDGED: &str = r#"#!/bin/sh
judgement="$("$@" | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
exec "$@" --judgement "$judgement"
"#;

impl Rig {
    /// `tj handoff` of a task from a plain shell, with no terminal.
    fn plain_handoff(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
        scratch(&mut command, self.root.path());
        command
            .args([
                "handoff", "Task", "--title", "A task", "--lane", "L4", "--reason", "r", "--host",
                "claude",
            ])
            .current_dir(&self.project)
            .env("HOME", self.path("home"))
            .stdin(Stdio::null());
        command
    }

    /// The program that runs a command as an agent does, [`JUDGED`].
    pub(super) fn judged(&self) -> PathBuf {
        self.path_with(&["judged"], JUDGED);
        self.path("bin/judged")
    }

    /// [`Self::plain_handoff`] from a Claude session, which answers the judgement TJ asks for.
    fn session_handoff(&self) -> Command {
        let plain = self.plain_handoff();
        let mut command = Command::new(self.judged());
        scratch(&mut command, self.root.path());
        command
            .arg(plain.get_program())
            .args(plain.get_args())
            .current_dir(&self.project)
            .env("HOME", self.path("home"))
            .env("CLAUDECODE", "1")
            .env("CLAUDE_CODE_SESSION_ID", Uuid::new_v4().to_string())
            .stdin(Stdio::null());
        command
    }

    /// The `PATH` with the stand-in `script` first on it as each of `names`.
    pub(super) fn path_with(&self, names: &[&str], script: &str) -> std::ffi::OsString {
        for name in names {
            let program = self.path("bin").join(name);
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::env::join_paths(
            std::iter::once(self.path("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap()
    }
}

#[test]
fn a_handoff_in_any_other_terminal_opens_the_recipient_in_the_user_s_default() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    // macOS's opener and Linux's, saying what they were given and whose session they are in.
    let path = rig.path_with(
        &["open", "xdg-terminal-exec"],
        "#!/bin/sh\nfor last; do :; done\ncp \"$last\" \"$(dirname \"$0\")/../opened\"\n\
         echo \"$CLAUDECODE\" > \"$(dirname \"$0\")/../marker\"\n",
    );

    let offered = rig
        .session_handoff()
        .env("PATH", path)
        .env_remove("SSH_CONNECTION")
        .env("DISPLAY", ":0")
        .output()
        .unwrap();

    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let script = fs::read_to_string(rig.path("opened")).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap();
    assert!(
        script.contains(&format!(" claude --handoff {transfer}\n")),
        "{script}"
    );
    assert_eq!(fs::read_to_string(rig.path("marker")).unwrap(), "\n");
}

#[test]
fn a_terminal_gets_the_variables_the_sender_s_tj_started_with() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let path = rig.path_with(
        &["my-terminal"],
        "#!/bin/sh\nprofiles=$(grep -c '^export CLAUDE_CONFIG_DIR=' \"$2\")\n\
         echo \"$THE_USER_S|$ONLY_THE_CLIENT_S|$CLAUDECODE|$GIT_PREFIX|$profiles\" \
         >> \"$(dirname \"$0\")/../given\"\n",
    );
    // Claude, which adds a variable to the commands it runs and hands a task off: as itself, as a
    // thread TJ hasn't recorded yet, as a new Codex one is, and from a shell that ends first. It
    // keeps its profile's folder from them all.
    let client = format!(
        "#!/bin/sh\nout=\"$(dirname \"$0\")/..\"\n\
         case \" $* \" in *\" --input-format=stream-json \"*) exit 1 ;; esac\n\
         while [ \"$1\" != --session-id ]; do shift; done\n\
         export ONLY_THE_CLIENT_S=1\nunset CLAUDE_CONFIG_DIR\n\
         CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=\"$2\" judged '{tj}' handoff Task --title 'A task' \
         --lane L4 --reason r > \"$out/said\" 2>&1\n\
         CODEX_THREAD_ID={thread} judged '{tj}' handoff Other --title 'Another' \
         --lane L4 --reason r >> \"$out/said\" 2>&1\n\
         CLAUDECODE=1 CLAUDE_CODE_SESSION_ID=\"$2\" sh -c '(\n\
         while kill -0 $$ 2> /dev/null; do sleep 0.1; done\n\
         judged \"$0\" handoff Third --title Third --lane L4 --reason r >> \"$1/said\" 2>&1\n\
         : > \"$1/finished\") &' '{tj}' \"$out\"\n\
         tries=0\n\
         while [ ! -e \"$out/finished\" ] && [ $tries -lt 300 ]; do\n\
         sleep 0.1; tries=$((tries + 1))\n\
         done\n",
        tj = env!("CARGO_BIN_EXE_tj"),
        thread = Uuid::new_v4()
    );
    rig.path_with(&["claude"], &client);
    rig.path_with(&["judged"], JUDGED);
    let config = super::settings(rig.root.path());
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[terminal]\ncommand = [\"my-terminal\", \"{command}\"]\n",
    )
    .unwrap();

    let ran = rig
        .command(&rig.project, None)
        .env("PATH", path)
        .env("THE_USER_S", "a b")
        .env("GIT_PREFIX", "a-hook-s")
        .output()
        .unwrap();

    let said = fs::read_to_string(rig.path("said"))
        .unwrap_or_else(|_| String::from_utf8_lossy(&ran.stderr).into_owned());
    // `tj handoff` doesn't wait for the terminal it starts.
    let given = || fs::read_to_string(rig.path("given")).unwrap_or_default();
    eventually(&format!("three terminals to start: {said}"), || {
        given().lines().count() == 3
    });
    assert_eq!(given(), "a b||||1\n".repeat(3), "{said}");
}

#[test]
fn a_terminal_that_refuses_is_followed_by_the_default_one_and_one_that_may_have_opened_is_not() {
    for (kitten, opens) in [("exit 1", true), ("sleep 30", false)] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        rig.path_with(&["kitten"], &format!("#!/bin/sh\n{kitten}\n"));
        let path = rig.path_with(
            &["open", "xdg-terminal-exec"],
            "#!/bin/sh\n: > \"$(dirname \"$0\")/../opened\"\n",
        );

        let offered = rig
            .plain_handoff()
            .env("PATH", path)
            .env_remove("SSH_CONNECTION")
            .env("DISPLAY", ":0")
            .env("KITTY_LISTEN_ON", "unix:/kitty")
            .env("KITTY_WINDOW_ID", "3")
            .env("KITTY_PID", std::process::id().to_string())
            .output()
            .unwrap();

        let said = String::from_utf8_lossy(&offered.stderr);
        assert_eq!(offered.status.success(), opens, "{said}");
        assert_eq!(rig.path("opened").exists(), opens, "{said}");
        let why = if opens {
            "trying another way"
        } else {
            "did not confirm"
        };
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_handoff_uses_the_command_the_config_gives_before_any_terminal() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let path = rig.path_with(
        &["my-terminal"],
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/../given\"\n",
    );
    let config = super::settings(rig.root.path());
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[terminal]\ncommand = [\"my-terminal\", \"--\", \"{command}\"]\n",
    )
    .unwrap();
    let offered = rig
        .session_handoff()
        .env("PATH", path)
        .env("T3CODE_THREAD_ID", "sender")
        .env("T3CODE_CLI_PATH", "/sender/t3")
        .output()
        .unwrap();

    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    // TJ leaves the command running, as one that is itself the terminal.
    eventually("the command never ran", || {
        fs::read_to_string(rig.path("given")).is_ok_and(|given| given.lines().count() == 3)
    });
    let given = fs::read_to_string(rig.path("given")).unwrap();
    let script = given.trim().strip_prefix("--\nsh\n").unwrap();
    let script = fs::read_to_string(script).unwrap();
    assert!(script.contains(" claude --handoff "), "{script}");
    for name in ["T3CODE_THREAD_ID", "T3CODE_CLI_PATH"] {
        assert!(
            script.lines().any(|line| line == format!("unset {name}")),
            "{script}"
        );
    }
}

#[test]
fn a_session_in_a_terminal_inside_an_app_hands_off_through_the_terminal() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.path_with(
        &["my-terminal"],
        "#!/bin/sh\n: > \"$(dirname \"$0\")/../given\"\n",
    );
    let config = super::settings(rig.root.path());
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        format!(
            "[terminal]\ncommand = [{:?}, \"{{command}}\"]\n",
            rig.path("bin/my-terminal")
        ),
    )
    .unwrap();
    let sender = Uuid::new_v4();
    let placement = Placement {
        client: Client::Claude,
        cwd: rig.project.clone(),
        worktree: None,
        host: Some(Host::new("t3", Some("sender")).unwrap()),
        title: None,
        item: None,
        parent: None,
        copy_of: None,
    };
    let wrapper = Wrapper::running(std::process::id(), &Table)
        .unwrap()
        .unwrap();
    let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, Utc::now());
    Store::open(&state(rig.root.path()))
        .unwrap()
        .open_launch(
            launch,
            Some(Handle::new(Client::Claude, sender)),
            &Table,
            Utc::now(),
        )
        .unwrap();

    // Such a session is asked for the work's lane first, as in any terminal.
    let offered = rig
        .session_handoff()
        .env("T3CODE_THREAD_ID", "sender")
        .env("CLAUDE_CODE_SESSION_ID", sender.to_string())
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&offered.stderr);
    assert!(offered.status.success(), "{said}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !rig.path("given").exists() {
        assert!(Instant::now() < deadline, "the terminal never started");
        thread::sleep(Duration::from_millis(20));
    }
}

/// With no terminal of its own, and with one that fails. Every program `tj` opens a tab with, but
/// tmux, is a stand-in that says it was run.
#[test]
fn a_handoff_no_test_gave_a_working_terminal_fails_and_opens_nothing() {
    for kitten in [None, Some("#!/bin/sh\nexit 1\n")] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        let path = rig.path_with(
            &[
                "osascript",
                "open",
                "ghostty",
                "xdg-terminal-exec",
                "x-terminal-emulator",
            ],
            "#!/bin/sh\necho \"$0\" >> \"$(dirname \"$0\")/../opened\"\n",
        );
        let mut handoff = rig.plain_handoff();
        handoff.env("PATH", path);
        if let Some(kitten) = kitten {
            rig.path_with(&["kitten"], kitten);
            handoff
                .env("KITTY_LISTEN_ON", "unix:/kitty")
                .env("KITTY_WINDOW_ID", "3")
                .env("KITTY_PID", std::process::id().to_string());
        }

        let offered = handoff.output().unwrap();

        let said = String::from_utf8_lossy(&offered.stderr);
        let opened = fs::read_to_string(rig.path("opened")).unwrap_or_default();
        assert_eq!(opened, "", "{said}");
        assert!(!offered.status.success(), "{said}");
    }
}

/// A tmux server of a test's own, whose session `sender` hands a task off to a Claude that runs
/// a stand-in, which opens it in the window `A task`.
struct SentInTmux {
    folder: tempfile::TempDir,
}

impl SentInTmux {
    /// Hand the task off, with `claude` as the stand-in's script, and wait until the handoff ends.
    fn new(rig: &Rig, claude: &str) -> Self {
        let sent = Self {
            folder: tempfile::tempdir_in("/tmp").unwrap(),
        };
        let path = rig.path_with(&["claude"], claude);
        // The tab's `tj` reads GitHub's own pins, so the project selects no plugin.
        fs::write(rig.project.join(".claude/settings.json"), "{}").unwrap();
        fs::write(rig.project.join(".codex/config.toml"), "").unwrap();
        git(
            &rig.project,
            &["commit", "--quiet", "-am", "Select nothing"],
        );
        let mut handoff = rig.plain_handoff();
        handoff.env("PATH", path).env_remove("XDG_CACHE_HOME");
        let quoted =
            |text: &std::ffi::OsStr| format!("'{}'", text.to_str().unwrap().replace('\'', r"'\''"));
        let mut sender = vec![format!("cd {}", quoted(rig.project.as_os_str()))];
        for (name, value) in handoff.get_envs() {
            let name = name.to_str().unwrap();
            // tmux sets its own in the pane.
            if name == "TMUX" {
                continue;
            }
            sender.push(match value {
                Some(value) => format!("export {name}={}", quoted(value)),
                None => format!("unset {name}"),
            });
        }
        let words: Vec<String> = std::iter::once(handoff.get_program())
            .chain(handoff.get_args())
            .map(quoted)
            .collect();
        let said = rig.path("said");
        // The tab waits for a key for ever, so the server ends itself when this test is killed.
        sender.push(format!(
            "{} > {} 2>&1\necho \"gave $?\" >> {1}\n\
             while kill -0 {} 2> /dev/null; do sleep 1; done\ntmux kill-server\n",
            words.join(" "),
            quoted(said.as_os_str()),
            std::process::id()
        ));
        let script = rig.path("sender.sh");
        fs::write(&script, sender.join("\n")).unwrap();

        // The server has a folder the sender hasn't, which the recipient must not take over.
        let elsewhere = format!("XDG_CACHE_HOME={}", rig.path("elsewhere").display());
        sent.tmux(&[
            "new-session",
            "-d",
            "-s",
            "sender",
            "-e",
            &elsewhere,
            "sh",
            script.to_str().unwrap(),
        ]);

        let output = || fs::read_to_string(&said).unwrap_or_default();
        eventually("the handoff never ended", || {
            output().lines().any(|line| line.starts_with("gave "))
        });
        assert!(output().contains("gave 0"), "{}", output());
        sent
    }

    /// What the recipient's window shows.
    fn tab(&self) -> String {
        self.tmux(&["capture-pane", "-p", "-t", "sender:A task"])
    }

    /// What `tmux` says to `arguments`.
    fn tmux(&self, arguments: &[&str]) -> String {
        let output = Command::new("tmux")
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.folder.path())
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
}

impl Drop for SentInTmux {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.folder.path())
            .arg("kill-server")
            .stderr(Stdio::null())
            .status();
    }
}

#[test]
fn a_handoff_in_tmux_opens_a_window_there_and_keeps_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());

    // The recipient's Claude ends at once, which leaves only the wait at the end.
    let sent = SentInTmux::new(
        &rig,
        "#!/bin/sh\n\
         case \" $* \" in *\" --input-format=stream-json \"*) exit 1 ;; esac\n\
         echo \"${XDG_CACHE_HOME-none}\" > \"$(dirname \"$0\")/../cache-home\"\nexit 3\n",
    );

    let windows = sent.tmux(&["list-windows", "-t", "sender", "-F", "#{window_name}"]);
    assert!(windows.lines().any(|name| name == "A task"), "{windows}");
    eventually("the window did not wait at its end", || {
        sent.tab().contains("[Press Enter to close]")
    });
    let cache_home = fs::read_to_string(rig.path("cache-home")).unwrap_or_default();
    assert_eq!(cache_home, "none\n", "{}", sent.tab());
}

/// The recipient's `tj` isn't the tab's first process, the only one a closing terminal tells
/// beside the client. A terminal closes the tab, or first asks that process to end.
#[test]
fn closing_a_recipient_s_tab_ends_what_its_claude_left_in_a_group_of_its_own() {
    for asks_first in [false, true] {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        // Claude takes a moment to end.
        let sent = SentInTmux::new(
            &rig,
            "#!/bin/sh\nout=\"$(dirname \"$0\")/..\"\n\
             case \" $* \" in *\" --input-format=stream-json \"*) exit 1 ;; esac\n\
             trap 'sleep 1; exit 0' HUP TERM\n\
             set -m\n\
             sh -c 'trap \"\" HUP; while :; do sleep 0.2; done' &\n\
             set +m\n\
             echo $! > \"$out/left.part\" && mv \"$out/left.part\" \"$out/left\"\n\
             while :; do sleep 0.1; done\n",
        );
        let left = rig.path("left");
        eventually("the recipient's Claude never started", || left.exists());
        let left = fs::read_to_string(left).unwrap().trim().to_owned();
        assert!(exists(&left));

        if asks_first {
            let first = sent.tmux(&[
                "display-message",
                "-p",
                "-t",
                "sender:A task",
                "#{pane_pid}",
            ]);
            signal(first.parse().unwrap(), Signal::SIGHUP);
        } else {
            sent.tmux(&["kill-window", "-t", "sender:A task"]);
        }

        eventually("the closed tab left a process running", || !exists(&left));
    }
}

#[test]
fn a_recipient_whose_claude_records_no_conversation_leaves_the_offer_waiting() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let offered = rig.handoff(
        &sender,
        &[
            "Review the lexer change",
            "--title",
            "Lexer review",
            "--lane",
            "L4",
            "--reason",
            "Ordinary review of an agreed change",
        ],
    );
    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap().to_owned();
    fs::create_dir_all(rig.path("home")).unwrap();

    // Claude exits before it records anything, as at a dialog the user closed.
    let ran = rig
        .command(&rig.path("home"), None)
        .args(["--handoff", &transfer])
        .env("STAND_IN_NO_RECORD", "1")
        .output()
        .unwrap();

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let status = rig.status("Review the lexer change");
    assert_eq!(status["owner"], Value::Null);
    assert_eq!(status["transfers"][0]["state"], "offered");
}

/// Claude's history can't be read, as when it holds two transcripts of one conversation.
#[test]
fn a_recipient_whose_history_cannot_be_read_takes_the_item_only_while_claude_runs() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let recipient = Uuid::new_v4().to_string();
    let saved = |folder: &str| {
        let path = rig.path(&format!("claude/projects/{folder}/{recipient}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let record = serde_json::json!(
            {"type": "user", "sessionId": recipient, "cwd": rig.project, "message": {"content": "hi"}}
        );
        fs::write(path, format!("{record}\n")).unwrap();
    };
    saved("one");
    let offered = rig.handoff(
        &Uuid::new_v4().to_string(),
        &[
            "Task", "--title", "A task", "--to", &recipient, "--lane", "L4", "--reason", "r",
        ],
    );
    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap().to_owned();
    fs::create_dir_all(rig.path("home")).unwrap();
    saved("two");
    let launch = || {
        let mut command = rig.command(&rig.path("home"), None);
        command
            .args(["--handoff", &transfer])
            .env("STAND_IN_NO_RECORD", "1");
        command
    };

    let exited = launch().output().unwrap();

    let said = String::from_utf8_lossy(&exited.stderr);
    assert!(said.contains("is still offered"), "{said}");
    assert_eq!(rig.status("Task")["transfers"][0]["state"], "offered");

    let mut running = launch().env("STAND_IN_WAIT", "1").spawn().unwrap();
    eventually("the recipient never took the item", || {
        rig.status("Task")["owner"] == recipient.as_str()
    });
    running.kill().unwrap();
    running.wait().unwrap();
}

/// A profile on a network drive can take its files' times from a clock ahead of this one.
#[test]
fn a_saved_conversation_dated_ahead_does_not_count_as_the_recipient_starting() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let recipient = Uuid::new_v4().to_string();
    let path = rig.path(&format!("claude/projects/one/{recipient}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let record = serde_json::json!(
        {"type": "user", "sessionId": recipient, "cwd": rig.project, "message": {"content": "hi"}}
    );
    fs::write(&path, format!("{record}\n")).unwrap();
    let ahead = std::time::SystemTime::now() + Duration::from_hours(1);
    fs::File::options()
        .append(true)
        .open(&path)
        .unwrap()
        .set_modified(ahead)
        .unwrap();
    let offered = rig.handoff(
        &Uuid::new_v4().to_string(),
        &[
            "Task", "--title", "A task", "--to", &recipient, "--lane", "L4", "--reason", "r",
        ],
    );
    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    fs::create_dir_all(rig.path("home")).unwrap();
    let launch = || {
        let mut command = rig.command(&rig.path("home"), None);
        command.args(["--handoff", receipt["transfer"].as_str().unwrap()]);
        command
    };

    launch().env("STAND_IN_NO_RECORD", "1").output().unwrap();
    assert_eq!(rig.status("Task")["transfers"][0]["state"], "offered");

    // Claude's next record is dated by this clock, so earlier than the last.
    launch().output().unwrap();
    assert_eq!(rig.status("Task")["owner"], recipient.as_str());
}

#[test]
fn a_clone_s_settings_cannot_set_the_permission_mode_or_the_terminal() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let clone = rig.project.join(".git/tjentic");
    fs::create_dir_all(&clone).unwrap();
    for (table, key) in [
        ("[claude]", "permission_mode = \"plan\""),
        ("[terminal]", "command = [\"t\", \"{command}\"]"),
    ] {
        fs::write(clone.join("config.toml"), format!("{table}\n{key}\n")).unwrap();

        let ran = rig.command(&rig.project, None).output().unwrap();

        assert_ne!(ran.status.code(), Some(EXIT));
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(said.contains(table), "{said}");
        assert!(said.contains("your TJ settings folder"), "{said}");
    }
}

#[test]
fn claude_finds_your_yes_to_tj_as_the_answer_to_its_own_trust_question() {
    let rig = Rig::untrusted();
    let _reaper = Reaper(rig.root.path());
    let record = rig.path("claude/.claude.json");
    fs::create_dir_all(rig.path("claude")).unwrap();
    let before = r#"{"oauthAccount": {"name": "you"}, "projects": {"/other": {}}}"#;
    fs::write(&record, before).unwrap();

    let refused = rig.claude(&rig.project, None);

    assert_ne!(refused.status.code(), Some(EXIT));
    assert_eq!(fs::read_to_string(&record).unwrap(), before);

    rig.trust(&rig.project);
    let ran = rig.claude(&rig.project, None);

    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(EXIT), "{said}");
    assert!(!said.contains("trust"), "{said}");
    let project = fs::canonicalize(&rig.project).unwrap();
    let after: Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    let answered =
        json!({project.to_str().unwrap(): {"hasTrustDialogAccepted": true}, "/other": {}});
    assert_eq!(
        after,
        json!({"oauthAccount": {"name": "you"}, "projects": answered})
    );

    // One Claude can't read is Claude's to deal with.
    fs::write(&record, "{").unwrap();
    let ran = rig.claude(&rig.project, None);
    assert_eq!(ran.status.code(), Some(EXIT));
    assert_eq!(fs::read_to_string(&record).unwrap(), "{");
}

#[test]
fn claude_opens_in_the_permission_mode_the_config_sets() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let config = super::settings(rig.root.path());
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[claude]\npermission_mode = \"plan\"\n",
    )
    .unwrap();

    let ran = rig.command(&rig.project, None).output().unwrap();

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(
        rig.arguments()
            .contains(&"--permission-mode=plan".to_owned()),
        "{:?}",
        rig.arguments()
    );
}

#[test]
fn a_named_recipient_resumes_in_its_own_folder_of_this_worktree_and_no_other() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let saved = |id: &str, cwd: &Path| {
        let path = rig.path(&format!("claude/projects/saved/{id}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let record = serde_json::json!(
            {"type": "user", "sessionId": id, "cwd": cwd, "message": {"content": "hi"}}
        );
        fs::write(path, format!("{record}\n")).unwrap();
    };
    let offer = |to: &str| {
        rig.handoff(
            &sender,
            &[
                "Review the lexer change",
                "--title",
                "Lexer review",
                "--to",
                to,
                "--lane",
                "L4",
                "--reason",
                "Ordinary review of an agreed change",
            ],
        )
    };
    // A session recorded in a worktree nested in this one is another worktree's.
    let nested = rig.project.join(".worktrees/other");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "--quiet"]);
    let elsewhere = Uuid::new_v4().to_string();
    saved(&elsewhere, &nested);

    let refused = offer(&elsewhere);

    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("isn't in this worktree"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    // A session recorded in a folder of this worktree resumes there.
    let folder = rig.project.join("src");
    fs::create_dir_all(&folder).unwrap();
    let recipient = Uuid::new_v4().to_string();
    saved(&recipient, &folder);
    let offered = offer(&recipient);
    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap().to_owned();
    fs::create_dir_all(rig.path("home")).unwrap();

    // Claude refuses the permission mode and exits, having recorded nothing more.
    let refused = rig
        .command(&rig.path("home"), None)
        .args(["--handoff", &transfer])
        .env("STAND_IN_NO_RECORD", "1")
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(EXIT));
    let status = rig.status("Review the lexer change");
    assert_eq!(status["owner"], Value::Null);
    assert_eq!(status["transfers"][0]["state"], "offered");

    let ran = rig
        .command(&rig.path("home"), None)
        .args(["--handoff", &transfer])
        .output()
        .unwrap();

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(
        fs::canonicalize(fs::read_to_string(rig.path("cwd")).unwrap().trim()).unwrap(),
        fs::canonicalize(&folder).unwrap()
    );
    assert_eq!(after(&rig.arguments(), "--resume"), recipient);
    assert_eq!(
        rig.status("Review the lexer change")["owner"],
        recipient.as_str()
    );
}

#[test]
fn a_launch_asked_to_end_while_it_starts_never_starts_claude() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.github.state().stall = true;
    let mut launch = rig.command(&rig.project, None).spawn().unwrap();
    eventually("the launch never asked for the pins", || {
        rig.github.state().stalled > 0
    });

    signal(launch.id(), Signal::SIGTERM);
    let ended = exit_within(&mut launch, ENDS_WITHIN);
    rig.github.state().stall = false;
    let _ = launch.kill();

    assert_eq!(ended.and_then(|status| status.code()), Some(143));
    assert!(!rig.path("args").exists(), "Claude started");
}

/// How long a launch asked to end while it starts may take to do so: far less than the five
/// minutes a plugin download is given.
pub(super) const ENDS_WITHIN: Duration = Duration::from_secs(8);

/// Waits up to `limit` for `child` to exit, and returns how, `None` while it runs.
pub(super) fn exit_within(child: &mut std::process::Child, limit: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        thread::sleep(Duration::from_millis(50));
    }
    None
}

#[test]
fn ctrl_c_ends_a_launch_that_waits_on_a_plugin_download_without_waiting_for_it() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.github.state().stall_archives = true;
    let mut launch = rig.command(&rig.project, None).spawn().unwrap();
    eventually("the launch never asked for a plugin", || {
        rig.github.state().stalled > 0
    });

    signal(launch.id(), Signal::SIGINT);
    let ended = exit_within(&mut launch, ENDS_WITHIN);
    rig.github.state().stall_archives = false;
    let _ = launch.kill();

    assert_eq!(ended.and_then(|status| status.code()), Some(143));
    assert!(!rig.path("args").exists(), "Claude started");
}

#[test]
fn a_personal_plugin_from_another_marketplace_adds_the_always_on_skills_claude_installed() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let worktree = rig.path("linked");
    git(
        &rig.project,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked",
            worktree.to_str().unwrap(),
        ],
    );
    // Installed at local scope in the main worktree, which applies in every worktree.
    rig.personal_notes(&[serde_json::json!({
        "scope": "local",
        "projectPath": rig.project,
        "installPath": rig.path("installs/notes"),
    })]);

    let output = rig.claude(&worktree, None);

    assert_eq!(
        output.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    assert!(
        instructions.contains("<skill name=\"notes:pace\">\nnotes' rule.\n</skill>"),
        "{instructions}"
    );
    assert!(!instructions.contains("notes' quiz"), "{instructions}");
    assert!(instructions.contains(&format!("example's rule at {EXAMPLE}.")));
    // TJ neither pins it nor turns Claude's own copy off.
    let arguments = rig.arguments();
    let settings: Value = serde_json::from_str(after(&arguments, "--settings")).unwrap();
    assert!(settings["enabledPlugins"].get("notes@journal").is_none());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("notes@journal"),
        "the start doesn't name it"
    );
}

#[test]
fn a_personal_plugin_claude_has_not_installed_here_stops_the_start() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let elsewhere = rig.path("elsewhere");
    git(&elsewhere, &["init", "--quiet"]);
    // Claude installed it only for another repository.
    rig.personal_notes(&[serde_json::json!({
        "scope": "local",
        "projectPath": elsewhere,
        "installPath": rig.path("installs/notes"),
    })]);

    let output = rig.claude(&rig.project, None);

    assert_ne!(output.status.code(), Some(EXIT));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("run `claude plugin install notes@journal --scope local`"),
        "{errors}"
    );
    assert!(!rig.path("args").exists(), "Claude started");
}

#[test]
fn a_refused_personal_plugin_stops_the_start_naming_its_cause_once() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    rig.personal_notes(&[serde_json::json!({
        "scope": "user",
        "installPath": rig.path("installs/notes"),
    })]);
    fs::write(
        rig.path("installs/notes/skills/conventions/pace/SKILL.md"),
        "---\nname: pace\nmetadata:\n  always-on: 1\n---\nP",
    )
    .unwrap();

    let output = rig.claude(&rig.project, None);

    assert_ne!(output.status.code(), Some(EXIT));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("cannot use the skills of notes@journal"),
        "{errors}"
    );
    assert_eq!(errors.matches("always-on takes").count(), 1, "{errors}");
    assert!(!rig.path("args").exists(), "Claude started");
}

#[test]
fn a_personal_plugin_named_by_its_own_marketplace_s_rules_names_its_skills() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    // An underscore and a capital, which tjentic's names don't allow.
    rig.personal(
        "My_notes@journal",
        &[serde_json::json!({"scope": "user", "installPath": rig.path("installs/notes")})],
    );

    let output = rig.claude(&rig.project, None);

    assert_eq!(
        output.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let instructions = fs::read_to_string(rig.path("instructions")).unwrap();
    assert!(
        instructions.contains("<skill name=\"My_notes:pace\">\nnotes' rule.\n</skill>"),
        "{instructions}"
    );
}
