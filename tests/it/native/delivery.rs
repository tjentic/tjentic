//! Native standards delivery: what a client's first request carries. Until the launchers start
//! the clients through their `Driver`, the clients start on their own, and the case proves the
//! harness: a client's first request reaches the loopback model with the prompt and the
//! project's instructions, once each.

use std::fs;

use serde_json::Value;

/// How Claude finds what a plugin needs among TJ's copies.
mod dependencies;
/// The Claude launcher's cases, through `tj claude`.
#[cfg(unix)]
mod launch;
/// Claude's question before a plugin's hooks run.
#[cfg(unix)]
mod trust;

use super::{client::Client, model::Model, profile::Profile};

/// A line only this project's instructions hold.
const RULE: &str = "Name every fixture after the loopback model.";

fn sends_the_prompt_with_the_projects_instructions_once(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let instructions = format!("# Working here\n\n{RULE}\n");
    let project = profile.project(
        "project",
        &[("AGENTS.md", &instructions), ("CLAUDE.md", "@AGENTS.md\n")],
    );
    let prompt = "Check what this project's first request carries.";

    client.print(&profile, &project, prompt);

    let request = model.request_with(prompt).unwrap_or_else(|| {
        panic!(
            "{client:?} sent no request with the prompt; it sent {:#?}",
            model.requests()
        )
    });
    assert_eq!(occurrences(&request, RULE), 1, "{client:?}: {request:#}");
}

/// How many times `text` occurs in the strings anywhere in `value`.
fn occurrences(value: &Value, text: &str) -> usize {
    match value {
        Value::String(string) => string.matches(text).count(),
        Value::Array(items) => items.iter().map(|item| occurrences(item, text)).sum(),
        Value::Object(fields) => fields.values().map(|item| occurrences(item, text)).sum(),
        _ => 0,
    }
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_sends_the_prompt_with_the_projects_instructions_once() {
    sends_the_prompt_with_the_projects_instructions_once(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_sends_the_prompt_with_the_projects_instructions_once() {
    sends_the_prompt_with_the_projects_instructions_once(Client::Codex);
}

/// A plugin's name may hold a `.`, which a marketplace's may not in Codex. The copy is laid out
/// and enabled as TJ's own are.
#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_loads_a_plugin_whose_name_holds_a_dot() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[("README.md", "demo\n")]);
    let codex = profile.folder("codex");
    let copy = codex.join("plugins/cache/tj-fixture-1/my.notes/aaaaaaa");
    for (path, text) in [
        (
            ".codex-plugin/plugin.json",
            r#"{"name": "my.notes", "version": "1.0.0", "skills": "./skills/"}"#,
        ),
        (
            "skills/pace/SKILL.md",
            "---\nname: pace\ndescription: Use when the fixture keeps pace.\n---\nSlow.\n",
        ),
    ] {
        let path = copy.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let config = codex.join("config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{text}[plugins.\"my.notes@tj-fixture-1\"]\nenabled = true\n"),
    )
    .unwrap();
    let prompt = "Check which skills this project's first request lists.";

    Client::Codex.print(&profile, &project, prompt);

    let request = model.request_with(prompt).expect("Codex sent the prompt");
    assert_eq!(
        occurrences(&request, "Use when the fixture keeps pace."),
        1,
        "{request:#}"
    );
}
