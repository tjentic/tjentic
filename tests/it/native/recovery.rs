//! Native session recovery: TJ finds the conversations the real clients record. Until
//! `tj recover <id>` reopens one through its client's `Driver`, the cases prove that TJ reads
//! each pinned client's history: a conversation the client held in a project is found by its ID,
//! with its folder, when `tj sessions link` records it, and a Claude one is listed from that
//! project. A print-mode
//! Codex thread isn't listed, since Codex's `thread/list` leaves `exec` threads out by default;
//! stage 6a's interactive sessions are.

/// A copy of a conversation, in a tab and as a subagent.
mod fork;
/// Restarting a session on its own screen.
mod restart;
/// A session's subagents.
mod subagent;
mod tab;
mod terminal;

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

fn finds_a_conversation_by_its_id(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    let (turn, project) = hold(client, &profile);
    let session = format!("{}:{}", client.name(), turn.session);

    let link = [
        "sessions",
        "link",
        "--session",
        &session,
        "--item",
        "https://github.com/paper/widget/issues/7",
    ];
    succeeded(&profile.tj(&project, &link), "tj sessions link");
    let shown = succeeded(
        &profile.tj(&project, &["sessions", "show", &session]),
        "tj sessions show",
    );

    let row = |name: &str| {
        shown
            .lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .map_or_else(
                || panic!("tj sessions show has no {name}: {shown}"),
                str::trim,
            )
    };
    assert_eq!(row("session"), session);
    assert!(same_folder(row("folder").as_ref(), &project), "{shown}");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_finds_a_claude_conversation_by_its_id() {
    finds_a_conversation_by_its_id(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn tj_finds_a_codex_conversation_by_its_id() {
    finds_a_conversation_by_its_id(Client::Codex);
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

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn claude_says_when_a_turn_runs_so_tj_can_keep_the_computer_awake() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project("project", &[]);
    let since = chrono::Utc::now();
    let mut turn = profile
        .command("claude")
        .args(["-p", "Say whether you are working."])
        .current_dir(&project)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let recorded = tj::history::claude::Profile::new(profile.folder("claude"));

    let mut worked = false;
    while !worked && turn.try_wait().unwrap().is_none() {
        worked = recorded
            .activity(turn.id(), since)
            .is_some_and(|now| now.working);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let _ = turn.kill();
    turn.wait().unwrap();
    assert!(worked, "Claude never recorded that it was busy");
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_has_the_feature_that_keeps_the_computer_awake_for_a_turn() {
    let profile = Profile::new(&Model::start());
    let mut command = profile.command("codex");
    command.args(["-c", "features.prevent_idle_sleep=true", "features", "list"]);

    let listed = succeeded(&super::profile::run(command), "codex features list");

    let feature = listed
        .lines()
        .find(|line| line.starts_with("prevent_idle_sleep"))
        .unwrap_or_else(|| panic!("no such feature: {listed}"));
    assert!(feature.trim_end().ends_with("true"), "{feature}");
}
