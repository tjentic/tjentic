//! Native session recovery: `tj recover` finds the conversations the real clients record. Until
//! `tj recover <id>` reopens one through its client's `Driver`, the cases prove that TJ reads
//! each pinned client's history: a conversation the client held in a project is resolved by its
//! ID with its client and folder, and a Claude one is listed from that project. A print-mode
//! Codex thread isn't listed, since Codex's `thread/list` leaves `exec` threads out by default;
//! stage 6a's interactive sessions are.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    client::{Client, Turn},
    model::Model,
    profile::{Profile, same_folder, succeeded},
};

/// A print-mode conversation `client` held in a new project, with that project.
fn hold(client: Client, profile: &Profile) -> (Turn, PathBuf) {
    let project = profile.project("project", &[]);
    let turn = client.print(profile, &project, "Start a conversation to recover.");
    (turn, project)
}

/// Fails unless `candidate`, from `tj recover`, names `client` and `project`.
fn names(candidate: &Value, client: Client, project: &Path) {
    assert_eq!(candidate["provider"], client.name(), "{candidate:#}");
    let folder = candidate["cwd"].as_str().unwrap();
    assert!(same_folder(folder.as_ref(), project), "{candidate:#}");
}

fn resolves_a_conversation_by_its_id(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let (turn, project) = hold(client, &profile);

    let resolved = profile.tj(&project, &["recover", "--resolve", &turn.session]);
    let resolved: Value =
        serde_json::from_str(&succeeded(&resolved, "tj recover --resolve")).unwrap();

    assert_eq!(resolved["id"], turn.session.as_str());
    names(&resolved, client, &project);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_recover_resolves_a_claude_conversation_by_its_id() {
    resolves_a_conversation_by_its_id(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_recover_resolves_a_codex_conversation_by_its_id() {
    resolves_a_conversation_by_its_id(Client::Codex);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_recover_lists_a_claude_conversation_held_in_the_project() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let (turn, project) = hold(Client::Claude, &profile);

    let listed = succeeded(&profile.tj(&project, &["recover", "--json"]), "tj recover");

    let listed: Vec<Value> = serde_json::from_str(&listed).unwrap();
    let found = listed
        .iter()
        .find(|candidate| candidate["id"] == turn.session.as_str())
        .unwrap_or_else(|| panic!("tj recover didn't list {}: {listed:#?}", turn.session));
    names(found, Client::Claude, &project);
}
