//! Native standards delivery: what a client's first request carries. Until the launchers start
//! the clients through their `Driver`, the clients start on their own, and the case proves the
//! harness: a client's first request reaches the loopback model with the prompt and the
//! project's instructions, once each.

use serde_json::Value;

#[cfg(unix)]
mod apps;
/// TJ's hook from a folder whose name a shell would split, on both platforms.
mod hook;
/// The Claude launcher's cases, through `tj claude`.
#[cfg(unix)]
mod launch;
/// The skill that covers a step, in each client's own screen.
#[cfg(unix)]
mod skills;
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
