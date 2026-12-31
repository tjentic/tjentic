//! Exercise the installed entry point with only stand-in clients and a local settings file.

use std::{
    env::{self, consts::EXE_SUFFIX},
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{Reaper, local_github::GitHub, output_of_a_copy, say_yes, scratch, stand_in, state};

struct Machine {
    #[cfg(target_os = "macos")]
    _guard: std::sync::MutexGuard<'static, ()>,
    root: TempDir,
    programs: PathBuf,
    settings: PathBuf,
}

impl Machine {
    fn new() -> Self {
        // Concurrent first launches of copied binaries on macOS can exhaust the
        // relay probe's deadline before the process starts.
        #[cfg(target_os = "macos")]
        static LAUNCH: std::sync::Mutex<()> = std::sync::Mutex::new(());
        #[cfg(target_os = "macos")]
        let guard = LAUNCH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = tempfile::tempdir().unwrap();
        let programs = root.path().join("installed programs");
        let settings = root.path().join("T3 home/userdata/settings.json");
        fs::create_dir(&programs).unwrap();
        let programs = dunce::canonicalize(programs).unwrap();
        fs::create_dir(root.path().join("home")).unwrap();
        fs::create_dir(root.path().join("project")).unwrap();
        let machine = Self {
            #[cfg(target_os = "macos")]
            _guard: guard,
            root,
            programs,
            settings,
        };
        fs::copy(env!("CARGO_BIN_EXE_tj"), machine.program("tj")).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_tj-agent"), machine.program("tj-agent")).unwrap();
        machine
    }

    fn program(&self, name: &str) -> PathBuf {
        self.programs.join(format!("{name}{EXE_SUFFIX}"))
    }

    fn clients(&self) {
        // The stand-in records its arguments and exits without opening a session.
        for client in ["codex", "claude"] {
            stand_in("setup", &self.program(client));
        }
    }

    fn command(&self) -> Command {
        let root = self.root.path();
        let git = which::which("git").unwrap();
        let mut command = Command::new(self.program("tj"));
        scratch(&mut command, root)
            .current_dir(root.join("project"))
            .env("HOME", root.join("home"))
            .env("USERPROFILE", root.join("home"))
            .env("T3CODE_HOME", root.join("T3 home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("TJ_FIXTURE_DIR")
            .env(
                "PATH",
                env::join_paths([self.programs.as_path(), git.parent().unwrap()]).unwrap(),
            )
            .arg("setup");
        command
    }

    fn run(&self) -> Output {
        output_of_a_copy(&mut self.command())
    }
}

#[test]
fn fresh_commands_and_provider_paths_survive_a_repeat_without_rewriting_settings() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let first = machine.run();
    assert!(first.status.success(), "{first:?}");
    let root = machine.root.path();
    assert_eq!(
        fs::read_to_string(root.join("codex-args")).unwrap(),
        "--version"
    );
    let settings = fs::read(&machine.settings).unwrap();
    let parsed: Value = serde_json::from_slice(&settings).unwrap();
    for (driver, agent) in [("codex", "codex"), ("claudeAgent", "claude")] {
        let path = dunce::canonicalize(machine.program(&format!("tj-{agent}"))).unwrap();
        assert_eq!(
            parsed["providerInstances"][driver],
            json!({"driver":driver, "config":{"binaryPath":path}})
        );
    }
    let id = file_id::get_file_id(&machine.settings).unwrap();
    let second = machine.run();
    assert!(second.status.success(), "{second:?}");
    assert_eq!(id, file_id::get_file_id(&machine.settings).unwrap());
    assert_eq!(fs::read(&machine.settings).unwrap(), settings);
    let output = String::from_utf8(second.stdout).unwrap();
    assert!(
        output.contains("Outside Git") && output.contains("first-request"),
        "{output}"
    );
}

#[test]
fn only_native_commands_change_across_multiple_profiles() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let mut expected = json!({
        "providerInstances": {
            "codex":{"driver":"codex","config":{"setupMode":"managed"}},
            "personal":{"driver":"codex","config":{"binaryPath":"codex","homePath":"personal","shadowHomePath":"shadow"},
                "environment":[{"name":"KEY","value":"secret-value","sensitive":true}]},
            "other":{"driver":"codex","config":{"binaryPath":"my-wrapper","launchArgs":"--option"}},
            "disabled":{"driver":"codex","enabled":false},
            "claudeAgent":{"driver":"claudeAgent","config":{"enabled":false}},
            "work":{"driver":"claudeAgent","config":{"homePath":"work"}},
            "third":{"driver":"third-party","config":{"binaryPath":"codex"}}
        },
        "projectSettingsOverrides":{"foo":{"providerInstances":{"personal":{"enabled":false}}}},
        "theme":"dark"
    });
    fs::write(&machine.settings, expected.to_string()).unwrap();
    let result = machine.run();
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    for status in [
        "managed runtime",
        "custom command",
        "stays disabled",
        "personal",
        "work",
    ] {
        assert!(output.contains(status), "{output}");
    }
    assert!(!output.contains("secret-value"));
    assert!(!String::from_utf8_lossy(&result.stderr).contains("secret-value"));
    for (id, name) in [("personal", "tj-codex"), ("work", "tj-claude")] {
        expected["providerInstances"][id]["config"]["binaryPath"] =
            json!(dunce::canonicalize(machine.program(name)).unwrap());
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(machine.settings).unwrap()).unwrap(),
        expected
    );
}

#[test]
fn legacy_settings_and_an_instance_level_command_keep_their_meaning() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let original = json!({
        "providers":{"codex":{"homePath":"old-profile","binaryPath":"wrapper"}},
        "providerInstances":{
            "codex":{"driver":"codex","enabled":true},
            "claudeAgent":{"driver":"claudeAgent","binaryPath":"other-wrapper"}
        }
    })
    .to_string();
    fs::write(&machine.settings, &original).unwrap();
    let result = machine.run();
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("legacy settings") && output.contains("custom command"));
    assert_eq!(fs::read_to_string(machine.settings).unwrap(), original);
}

#[test]
fn a_different_tj_on_path_stops_before_creating_commands() {
    let machine = Machine::new();
    let first = machine.root.path().join("first");
    fs::create_dir(&first).unwrap();
    fs::copy(machine.program("tj"), first.join(format!("tj{EXE_SUFFIX}"))).unwrap();
    let path = env::join_paths([&first, &machine.programs]).unwrap();
    let result = output_of_a_copy(machine.command().env("PATH", path));
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("first on PATH"));
    assert!(!machine.program("tj-codex").exists());
}

#[test]
fn missing_prerequisites_and_custom_executables_do_not_create_a_profile() {
    let machine = Machine::new();
    let output = output_of_a_copy(machine.command().env("PATH", &machine.programs));
    assert!(!output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Install Git") && text.contains("No usable native CLI"),
        "{text}"
    );
    assert!(!machine.settings.exists());
    fs::remove_file(machine.program("tj-codex")).unwrap();
    fs::write(machine.program("tj-codex"), "custom").unwrap();
    let output = machine.run();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("kept"));
    assert_eq!(fs::read(machine.program("tj-codex")).unwrap(), b"custom");
}

#[test]
fn a_broken_settings_file_is_left_intact_and_a_terminal_needs_no_app() {
    let machine = Machine::new();
    machine.clients();
    let result = machine.run();
    assert!(result.status.success(), "{result:?}");
    assert!(!machine.settings.exists());
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    for invalid in [
        r#"{"secret":"never-print", "#,
        r#"{"providerInstances":[]}"#,
        r#"{"providerInstances":{"work":{"driver":"codex","config":{"binaryPath":false}}}}"#,
    ] {
        fs::write(&machine.settings, invalid).unwrap();
        let output = machine.run();
        assert!(!output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.contains("Cannot configure T3 Code") && !text.contains("never-print"),
            "{text}"
        );
        assert_eq!(fs::read_to_string(&machine.settings).unwrap(), invalid);
    }
}

#[test]
fn only_a_trusted_project_fetches_and_reads_the_selected_pin() {
    let machine = Machine::new();
    machine.clients();
    let root = machine.root.path();
    let _reaper = Reaper(root);
    let folder = root.join("project");
    let github = GitHub::start();
    let pin = "a".repeat(40);
    github.marketplace(&"b".repeat(40), &[("paper", &pin)]);
    assert!(
        Command::new("git")
            .current_dir(&folder)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir(folder.join(".claude")).unwrap();
    fs::create_dir(folder.join(".codex")).unwrap();
    fs::write(
        folder.join(".claude/settings.json"),
        r#"{"enabledPlugins":{"paper@tommystandards":true}}"#,
    )
    .unwrap();
    fs::write(
        folder.join(".codex/config.toml"),
        "[plugins.'paper@tommystandards']\nenabled = true\n",
    )
    .unwrap();
    fs::write(machine.programs.join(".cargo-lock"), "").unwrap();
    let run = || {
        output_of_a_copy(
            machine
                .command()
                .arg("--github-api")
                .arg(github.api().as_str()),
        )
    };
    let refused = run();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stdout).contains("tj trust"),
        "{refused:?}"
    );
    assert_eq!(github.state().seen, vec![]);
    assert!(!machine.program("tj-codex").exists());
    say_yes(root, &state(root), &folder);
    let missing = run();
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stdout).contains("paper"),
        "{missing:?}"
    );
    github.publish(
        "paper",
        &pin,
        &[
            (".claude-plugin/plugin.json", r#"{"name":"paper"}"#),
            (
                "skills/habit/SKILL.md",
                "---\nmetadata:\n  always-on: true\n---\nA habit\n",
            ),
        ],
        &[],
    );
    let found = run();
    assert!(found.status.success(), "{found:?}");
    let text = String::from_utf8(found.stdout).unwrap();
    assert!(
        text.contains(&pin) && text.contains("1 always-on"),
        "{text}"
    );
}

#[test]
fn an_agent_cannot_run_setup_and_a_broken_client_never_becomes_a_provider() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let result = output_of_a_copy(machine.command().env("T3CODE_THREAD_ID", "agent"));
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("terminal of your own"));
    assert!(!machine.settings.exists());

    fs::remove_file(machine.program("claude")).unwrap();
    fs::copy(machine.program("tj-agent"), machine.program("claude")).unwrap();
    let result = machine.run();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("Cannot verify claude"));
    let settings: Value = serde_json::from_slice(&fs::read(machine.settings).unwrap()).unwrap();
    let providers = &settings["providerInstances"];
    assert_eq!(providers["codex"]["driver"], "codex");
    assert!(providers.get("claudeAgent").is_none());
}

#[cfg(unix)]
#[test]
fn a_linked_settings_file_is_neither_followed_nor_replaced() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let target = machine.root.path().join("dotfiles");
    fs::write(&target, "{}").unwrap();
    std::os::unix::fs::symlink(&target, &machine.settings).unwrap();

    let result = machine.run();
    assert!(!result.status.success());
    assert!(machine.settings.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"{}");
}

#[test]
fn neither_tj_nor_its_relay_can_be_a_native_command() {
    let machine = Machine::new();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    fs::hard_link(machine.program("tj"), machine.program("codex")).unwrap();
    fs::hard_link(machine.program("tj-agent"), machine.program("claude")).unwrap();
    let result = machine.run();
    assert!(!result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(output.matches("points back to TJ").count(), 2, "{output}");
    assert!(!machine.settings.exists());
}

#[test]
fn a_silent_success_is_not_a_version_but_a_forwarding_wrapper_works() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let silent = machine.root.path().join("silent");
    fs::write(&silent, "").unwrap();
    let result = machine.run();
    assert!(!result.status.success(), "{result:?}");
    assert!(!machine.settings.exists());
    fs::remove_file(silent).unwrap();
    fs::copy(machine.program("codex"), machine.program("native")).unwrap();
    let result = machine.run();
    assert!(result.status.success(), "{result:?}");
    assert!(machine.root.path().join("native-args").exists());
    let saved: Value = serde_json::from_slice(&fs::read(machine.settings).unwrap()).unwrap();
    assert_eq!(saved["providerInstances"]["codex"]["driver"], "codex");
}

#[test]
fn successful_diagnostics_and_wrong_client_banners_never_configure_providers() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let root = machine.root.path();
    for (claude, codex) in [
        (
            "/opt/claude: line 3: executable not found",
            "codex-cli 0.9.0 failed to start",
        ),
        ("bad 2.1.0 (Claude Code)", "codex-cli 0.9.invalid"),
        ("codex-cli 0.9.0", "2.1.0 (Claude Code)"),
    ] {
        fs::write(root.join("claude-output"), claude).unwrap();
        fs::write(root.join("codex-output"), codex).unwrap();
        let result = machine.run();
        assert!(!machine.settings.exists(), "{result:?}");
        assert!(!result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.contains("No usable native CLI"), "{output}");
        assert!(!output.contains(claude) && !output.contains(codex));
        fs::write(root.join("redirect"), "").unwrap();
    }
}

#[test]
fn native_banners_surrounded_by_diagnostics_work_on_either_stream() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let root = machine.root.path();
    for (name, banner) in [
        ("claude", "2.1.0 (Claude Code)"),
        ("codex", "codex-cli 0.9.0-alpha.1"),
    ] {
        fs::write(
            root.join(format!("{name}-output")),
            format!("before\r\n{banner}\r\nafter"),
        )
        .unwrap();
    }
    for _ in 0..2 {
        let result = machine.run();
        assert!(result.status.success(), "{result:?}");
        let saved: Value = serde_json::from_slice(&fs::read(&machine.settings).unwrap()).unwrap();
        for driver in ["codex", "claudeAgent"] {
            assert_eq!(saved["providerInstances"][driver]["driver"], driver);
        }
        fs::remove_file(&machine.settings).unwrap();
        fs::write(root.join("redirect"), "").unwrap();
    }
}

#[test]
fn matching_old_relays_cannot_configure_a_provider() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    for name in ["tj-agent", "tj-claude", "tj-codex"] {
        fs::copy(machine.program("codex"), machine.program(name)).unwrap();
    }
    let result = machine.run();
    assert!(!result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("incompatible"));
    assert!(!machine.settings.exists());
    assert!(!machine.root.path().join("tj-codex-args").exists());
}

#[test]
fn hard_linked_settings_keep_both_names() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.settings.parent().unwrap()).unwrap();
    let target = machine.root.path().join("dotfiles");
    fs::write(&target, "{}").unwrap();
    fs::hard_link(&target, &machine.settings).unwrap();
    let result = machine.run();
    assert!(!result.status.success(), "{result:?}");
    assert_eq!(fs::read(&target).unwrap(), b"{}");
    fs::write(&target, "changed").unwrap();
    assert_eq!(fs::read(&machine.settings).unwrap(), b"changed");
}

#[test]
fn a_personal_plugin_needs_a_local_install_even_with_no_pins() {
    let machine = Machine::new();
    machine.clients();
    let root = machine.root.path();
    let folder = root.join("project");
    assert!(
        Command::new("git")
            .current_dir(&folder)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    let layer = folder.join(".git/tjentic");
    fs::create_dir_all(&layer).unwrap();
    fs::write(layer.join("config.toml"), "plugins = ['notes@journal']\n").unwrap();
    say_yes(root, &root.join("state/tjentic"), &folder);
    let result = machine.run();
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(!result.status.success(), "{output}");
    assert!(
        output.contains("claude plugin install notes@journal --scope local"),
        "{output}"
    );
    let profile = root.join("claude/plugins");
    let install = root.join("installed notes");
    fs::create_dir_all(&profile).unwrap();
    fs::create_dir_all(install.join(".claude-plugin")).unwrap();
    fs::write(
        install.join(".claude-plugin/plugin.json"),
        r#"{"name":"notes"}"#,
    )
    .unwrap();
    let record = json!({"version":2,"plugins":{"notes@journal":[{"scope":"local","projectPath":folder,"installPath":install}]}});
    fs::write(profile.join("installed_plugins.json"), record.to_string()).unwrap();
    let result = machine.run();
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("notes@journal")
            && output.contains("Codex")
            && output.contains("unchecked"),
        "{output}"
    );
}

#[test]
fn a_development_build_needs_an_installed_tj_on_path_and_not_itself() {
    let machine = Machine::new();
    // Cargo leaves this folder beside the programs it builds.
    fs::create_dir(machine.programs.join("examples")).unwrap();
    let git = which::which("git").unwrap();
    let git = git.parent().unwrap();
    let other = machine.root.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::copy(machine.program("tj"), other.join(format!("tj{EXE_SUFFIX}"))).unwrap();

    for (path, installed) in [(vec![other.as_path(), git], true), (vec![git], false)] {
        let path = env::join_paths(path).unwrap();
        let result = output_of_a_copy(machine.command().env("PATH", path));

        assert_eq!(result.status.success(), installed, "{result:?}");
        let said = String::from_utf8_lossy(&result.stdout);
        assert!(said.contains("Development build"), "{said}");
        assert!(!said.contains("first on PATH"), "{said}");
        assert_eq!(said.contains("No installed tj"), !installed, "{said}");
    }
}

/// Make `folder` one that Git takes for a repository.
#[cfg(unix)]
fn repository(folder: &std::path::Path) {
    fs::create_dir_all(folder.join(".git/refs")).unwrap();
    fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
}

#[cfg(unix)]
#[test]
fn setup_asks_again_for_a_folder_mistyped_with_dots_in_it() {
    let machine = Machine::new();
    machine.clients();
    let home = fs::canonicalize(machine.root.path().join("home")).unwrap();
    fs::create_dir(home.join("code")).unwrap();

    let output = crate::launch::on_terminal(&mut machine.command(), "~/cdoe/../code\n~/code\n");

    let asked = String::from_utf8(output.stderr).unwrap();
    assert!(asked.contains("without . or .."), "{asked}");
    let said = String::from_utf8(output.stdout).unwrap();
    let folder = home.join("code");
    assert!(
        said.contains(&format!("You trust everything in {}", folder.display())),
        "{said}"
    );
}

#[cfg(unix)]
#[test]
fn setup_asks_no_second_time_about_a_folder_you_refused_and_still_about_another() {
    let machine = Machine::new();
    machine.clients();
    let home = fs::canonicalize(machine.root.path().join("home")).unwrap();
    let above = home.join("code");
    let (inside, other) = (above.join("team/app"), home.join("other"));
    for folder in [&inside, &other] {
        repository(folder);
    }
    fs::write(above.join("CLAUDE.md"), "").unwrap();
    let refused = format!("Do you trust {}?", above.display());
    let setup = |project: &PathBuf, typed: &str| {
        let output = crate::launch::on_terminal(machine.command().current_dir(project), typed);
        let [said, asked] =
            [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
        assert_eq!(asked.matches(&refused).count(), 1, "{asked}");
        (said, asked)
    };

    let (said, _) = setup(&inside, "~/code/team\nn\nn\n");
    let untrusted = format!("you haven't trusted {}", above.display());
    assert!(said.contains(&untrusted), "{said}");

    fs::remove_file(machine.root.path().join("state/tjentic/trust.json")).unwrap();
    let (said, asked) = setup(&other, "~/code/team\nn\ny\n");
    let question = format!("Do you trust {}?", other.display());
    assert!(asked.contains(&question), "{asked}");
    assert!(!said.contains("you haven't trusted"), "{said}");
}

#[cfg(unix)]
#[test]
fn setup_asks_once_for_the_folder_that_holds_your_projects_and_then_for_none_in_it() {
    use crate::launch::on_terminal;

    let question = "Which folder holds your projects?";
    let machine = Machine::new();
    machine.clients();
    let home = fs::canonicalize(machine.root.path().join("home")).unwrap();
    let project = home.join("code/project");
    repository(&project);
    fs::write(home.join("file"), "").unwrap();
    let above = home.parent().unwrap();
    fs::write(above.join("CLAUDE.md"), "").unwrap();
    let setup = || {
        let mut command = machine.command();
        command.current_dir(&project);
        command
    };
    let trust = state(machine.root.path()).join("trust.json");
    let installed = machine.root.path().join("state/tjentic/trust.json");

    let inside = on_terminal(setup().env("CLAUDECODE", "1"), "~/code\n");
    assert!(!inside.status.success());
    assert!(!String::from_utf8_lossy(&inside.stderr).contains(question));

    // Enter goes on to the project's own question.
    let skipped = on_terminal(&mut setup(), "\nn\n");
    let asked = String::from_utf8(skipped.stderr).unwrap();
    assert!(asked.contains(question), "{asked}");
    assert!(asked.contains("Do you trust "), "{asked}");
    assert!(!trust.exists() && !installed.exists());

    let answered = on_terminal(&mut setup(), "~/gone\n~/file\n~/code\ny\n");
    let asked = String::from_utf8(answered.stderr).unwrap();
    assert!(asked.contains("cannot find the folder"), "{asked}");
    assert!(asked.contains("isn't a folder"), "{asked}");
    // Only what is above the folder is asked about, since a start there loads it.
    let questions: Vec<_> = asked.matches("Do you trust ").collect();
    assert_eq!(questions.len(), 1, "{asked}");
    let question_above = format!("Do you trust {}?", above.display());
    assert!(asked.contains(&question_above), "{asked}");
    let said = String::from_utf8(answered.stdout).unwrap();
    let folder = home.join("code");
    assert!(
        said.contains(&format!("You trust everything in {}", folder.display())),
        "{said}"
    );

    // The answers end any question that comes back.
    let again = on_terminal(&mut setup(), "\nn\n");
    assert_eq!(String::from_utf8_lossy(&again.stderr), "");
}

#[test]
fn untrusted_setup_runs_neither_git_nor_any_probe() {
    let machine = Machine::new();
    machine.clients();
    fs::create_dir_all(machine.root.path().join("project/.claude")).unwrap();
    fs::write(
        machine.root.path().join("project/.claude/settings.json"),
        "{}",
    )
    .unwrap();
    for name in ["git", "tj-agent"] {
        fs::copy(machine.program("codex"), machine.program(name)).unwrap();
    }
    let result = machine.run();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("tj trust"),
        "{result:?}"
    );
    for name in ["git", "tj-agent", "claude", "codex"] {
        assert!(!machine.root.path().join(format!("{name}-args")).exists());
    }
}
