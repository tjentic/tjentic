//! Native standards delivery: what a client's first request carries. Until the launchers start
//! the clients through their `Driver`, the clients start on their own, and the case proves the
//! harness: a client's first request reaches the loopback model with the prompt and the
//! project's instructions, once each.

#[cfg(unix)]
mod apps;
/// TJ's hook from a folder whose name a shell would split, on both platforms.
mod hook;
/// The Claude launcher's cases, through `tj claude`.
#[cfg(unix)]
mod launch;
/// The skill that covers a step, in each client's own screen.
#[cfg(unix)]
pub(super) mod skills;
#[cfg(unix)]
mod trust;

use super::{
    client::Client,
    model::{Model, occurrences},
    profile::Profile,
};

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
