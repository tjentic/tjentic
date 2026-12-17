//! That Claude takes a `--plugin-dir` copy as the plugin another one needs, though the client's
//! own copy is turned off. TJ turns off a pinned plugin and loads its copy, so this is how a
//! plugin that names its marketplace, or one left to the client, still finds what it needs.

use std::{fs, path::Path};

use serde_json::{Value, json};

use super::super::{
    model::Model,
    profile::{self, Profile},
};

/// The plugin `name`, which needs `needs`, in `folder`.
fn plugin(folder: &Path, name: &str, needs: &[&str]) {
    let manifest = folder.join(".claude-plugin").join("plugin.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    let text = json!({"name": name, "version": "1.0.0", "dependencies": needs}).to_string();
    fs::write(manifest, text).unwrap();
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_takes_a_copy_for_the_turned_off_plugin_another_one_needs() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[("README.md", "demo\n")]);
    let marketplace = profile.folder("marketplace");
    plugin(&marketplace.join("shared"), "shared", &[]);
    plugin(&marketplace.join("loose"), "loose", &["shared"]);
    let manifest = json!({
        "name": "acme",
        "owner": {"name": "Acme"},
        "plugins": [
            {"name": "shared", "source": "./shared"},
            {"name": "loose", "source": "./loose"},
        ],
    });
    let folder = marketplace.join(".claude-plugin");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("marketplace.json"), manifest.to_string()).unwrap();
    let copies = profile.folder("copies");
    plugin(&copies.join("shared"), "shared", &[]);
    plugin(&copies.join("example"), "example", &["shared@acme"]);
    plugin(&copies.join("versioned"), "versioned", &["shared@^1.0"]);
    plugin(&copies.join("needing"), "needing", &["loose"]);
    let claude = |args: &[&str]| {
        let mut command = profile.command("claude");
        command.args(args).current_dir(&project);
        profile::succeeded(&profile::run(command), "claude")
    };
    claude(&[
        "plugin",
        "marketplace",
        "add",
        marketplace.to_str().unwrap(),
    ]);
    claude(&["plugin", "install", "loose@acme"]);
    // Which plugins a session loads with the copies in `with`, and which it can't.
    let session = |with: &[&str]| -> (Vec<String>, usize) {
        let off = json!({"enabledPlugins": {"shared@acme": false}}).to_string();
        let mut args = vec![
            "-p",
            "Hello.",
            "--output-format",
            "stream-json",
            "--verbose",
        ];
        args.extend(["--settings", &off]);
        let folders: Vec<_> = with.iter().map(|name| copies.join(name)).collect();
        for folder in &folders {
            args.extend(["--plugin-dir", folder.to_str().unwrap()]);
        }
        let printed = claude(&args);
        let start = printed
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|event| event["type"] == "system" && event["subtype"] == "init")
            .unwrap();
        let mut loaded: Vec<String> = start["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|plugin| plugin["source"].as_str())
            .filter(|source| !source.ends_with("@builtin"))
            .map(str::to_owned)
            .collect();
        loaded.sort();
        (
            loaded,
            start["plugin_errors"].as_array().map_or(0, Vec::len),
        )
    };

    assert_eq!(
        session(&["shared", "example", "versioned"]),
        (
            [
                "example@inline",
                "loose@acme",
                "shared@inline",
                "versioned@inline"
            ]
            .map(str::to_owned)
            .to_vec(),
            0
        )
    );
    // A copy finds a plugin TJ doesn't pin among the client's own.
    assert_eq!(
        session(&["shared", "needing"]),
        (
            ["loose@acme", "needing@inline", "shared@inline"]
                .map(str::to_owned)
                .to_vec(),
            0
        )
    );
    // Without the copy, what needs it can't load, so it was the copy that served.
    assert_eq!(session(&["example", "versioned"]), (Vec::new(), 3));
}
