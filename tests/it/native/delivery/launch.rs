//! `tj claude` through its launcher and Driver, with the real Claude Code in print mode: the
//! design's tests case 1 and case 5, and core step 8's standards discovery. A wrapper first on
//! `PATH` runs the pinned client with TJ's arguments plus print mode's, so everything else is
//! what an interactive launch passes. Plugins come from a local GitHub at their pins.

use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

use serde_json::Value;

use super::{
    super::{
        model::Model,
        profile::{self, Profile},
    },
    occurrences,
};
use crate::local_github::GitHub;

const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
const DESIGN: &str = "dddddddddddddddddddddddddddddddddddddddd";
const PERSONAL: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const EXAMPLE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The prompt the wrapper gives Claude.
const PROMPT: &str = "Check what the first request of this launch carries.";

/// `tj claude` in `folder` for `profile`, with plugins from `github`, through a wrapper that
/// starts the real `claude` in print mode with TJ's arguments, and the init event it printed.
fn launch(profile: &Profile, github: &GitHub, folder: &Path) -> Value {
    let real = which::which("claude").expect("the pinned Claude Code on PATH");
    let wrapper = profile.bin().join("claude");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec '{}' \"$@\" -p '{PROMPT}' --output-format stream-json --verbose --allowedTools Bash\n",
            real.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = profile.command(env!("CARGO_BIN_EXE_tj"));
    command
        .args(["claude", "--github-api", github.api().as_str()])
        .current_dir(folder);
    let output = profile::run(command);
    let printed = profile::succeeded(&output, "tj claude in print mode");
    printed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|event| event["type"] == "system" && event["subtype"] == "init")
        .unwrap_or_else(|| panic!("Claude printed no init event:\n{printed}"))
}

/// A local GitHub whose marketplace pins `design`, `personal` and `example`, each with one
/// convention naming its pin. A project here selects only `example`.
fn github() -> GitHub {
    let github = GitHub::start();
    let pins = [
        ("design", DESIGN),
        ("personal", PERSONAL),
        ("example", EXAMPLE),
    ];
    github.marketplace(MARKETPLACE, &pins);
    for (plugin, pin) in pins {
        github.publish(
            plugin,
            pin,
            &[
                (
                    ".claude-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}"}}"#),
                ),
                (
                    "skills/conventions/rules/SKILL.md",
                    &format!("---\nname: rules\ndescription: {plugin}'s rules\n---\n{plugin}'s rule at {pin}.\n"),
                ),
            ],
            &[],
        );
    }
    github
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_starts_on_the_selected_plugins_at_their_pins_with_their_conventions_once() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = github();
    let settings = r#"{"enabledPlugins": {"example@tjentic": true}}"#;
    let project = profile.project(
        "project",
        &[
            (".claude/settings.json", settings),
            (
                ".codex/config.toml",
                "[plugins.\"example@tjentic\"]\nenabled = true\n",
            ),
        ],
    );
    // A stale record of Claude's own: example installed in a worktree since deleted (case 5).
    let installs = profile.folder("claude").join("plugins");
    fs::create_dir_all(&installs).unwrap();
    fs::write(
        installs.join("installed_plugins.json"),
        format!(
            r#"{{"version": 2, "plugins": {{"example@tjentic": [{{"scope": "local", "projectPath": "{gone}", "installPath": "{gone}/example", "version": "0", "gitCommitSha": "{stale}"}}]}}}}"#,
            gone = profile.folder("deleted-worktree").display(),
            stale = "9".repeat(40),
        ),
    )
    .unwrap();

    let init = launch(&profile, &github, &project);

    let loaded: Vec<(String, String)> = init["plugins"]
        .as_array()
        .unwrap_or_else(|| panic!("no plugins in {init:#}"))
        .iter()
        .map(|plugin| {
            (
                plugin["name"].as_str().unwrap_or_default().to_owned(),
                plugin["path"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let revisions = profile.folder("state").join("tjentic").join("revisions");
    let held = |plugin: &str, pin: &str| {
        loaded.iter().any(|(_, path)| {
            Path::new(path).starts_with(revisions.join(plugin)) && path.contains(&pin[..7])
        })
    };
    assert!(
        held("example", EXAMPLE),
        "example isn't loaded at its pin: {loaded:#?}"
    );
    // TJ loads exactly what the project selects, and adds no plugin of its own.
    for (plugin, pin) in [("design", DESIGN), ("personal", PERSONAL)] {
        assert!(!held(plugin, pin), "{plugin} is loaded: {loaded:#?}");
    }
    assert!(
        !loaded
            .iter()
            .any(|(_, path)| path.contains("deleted-worktree")),
        "Claude loaded its own stale copy: {loaded:#?}"
    );
    let request = model.request_with(PROMPT).unwrap_or_else(|| {
        panic!(
            "Claude sent no request with the prompt: {:#?}",
            model.requests()
        )
    });
    for (plugin, pin, expected) in [
        ("design", DESIGN, 0),
        ("personal", PERSONAL, 0),
        ("example", EXAMPLE, 1),
    ] {
        assert_eq!(
            occurrences(&request, &format!("{plugin}'s rule at {pin}.")),
            expected,
            "{plugin}'s convention: {request:#}"
        );
    }
}
