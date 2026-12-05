//! Native session recovery: `tj recover` finds the conversations the real clients record. Until
//! `tj recover <id>` reopens one through its client's `Driver`, the case proves that TJ reads
//! each pinned client's history: a conversation the client held in a project is listed from that
//! project, with its client and folder, and resolved by its ID.

use serde_json::Value;

use super::{
    client::Client,
    model::Model,
    profile::{Profile, same_folder, succeeded},
};

fn lists_and_resolves_a_conversation_held_in_the_project(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[]);

    let turn = client.print(&profile, &project, "Start a conversation to recover.");

    let listed = succeeded(&profile.tj(&project, &["recover", "--json"]), "tj recover");
    let listed: Vec<Value> = serde_json::from_str(&listed).unwrap();
    let found = listed
        .iter()
        .find(|candidate| candidate["id"] == turn.session.as_str())
        .unwrap_or_else(|| panic!("tj recover didn't list {}: {listed:#?}", turn.session));
    let check = |candidate: &Value| {
        assert_eq!(candidate["provider"], client.name(), "{candidate:#}");
        let folder = candidate["cwd"].as_str().unwrap();
        assert!(same_folder(folder.as_ref(), &project), "{candidate:#}");
    };
    check(found);

    let resolved = profile.tj(&project, &["recover", "--resolve", &turn.session]);
    let resolved: Value =
        serde_json::from_str(&succeeded(&resolved, "tj recover --resolve")).unwrap();
    assert_eq!(resolved["id"], turn.session.as_str());
    check(&resolved);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_recover_lists_and_resolves_a_claude_conversation_held_in_the_project() {
    lists_and_resolves_a_conversation_held_in_the_project(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_recover_lists_and_resolves_a_codex_conversation_held_in_the_project() {
    lists_and_resolves_a_conversation_held_in_the_project(Client::Codex);
}
