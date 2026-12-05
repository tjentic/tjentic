//! Native item creation: an item created from inside a client's session. Until TJ's tools reach
//! a session through `tj mcp`, the case proves the harness's scripted tool call: the model asks
//! the client's own shell tool to run `tj item create`, the item is created once in a stand-in
//! GitHub, and the same request again returns the recorded item.

use std::{env, fs, path::Path, process::Command};

use serde_json::Value;

use super::{client::Client, model::Model, profile::Profile};

const SELECTION: &str =
    "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n";

const POST: &str = "POST repos/paper/widget/issues ";

/// Compiles the GitHub CLI stand-in the item tests use into `bin`.
fn gh(bin: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/gh.rs");
    let program = bin.join(format!("gh{}", env::consts::EXE_SUFFIX));
    let status = Command::new("rustc")
        .arg("--edition=2024")
        .arg(source)
        .arg("-o")
        .arg(program)
        .status()
        .unwrap();
    assert!(status.success(), "compile the gh stand-in");
}

/// The item record `tj item create` printed, in the text the client's shell tool returned.
fn record(output: &str) -> Value {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find(|value| value.get("outcome").is_some())
        .unwrap_or_else(|| panic!("no item record in the tool's output:\n{output}"))
}

fn creates_an_item_once_through_the_clients_shell(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    gh(&profile.bin());
    let project = profile.project("project", &[(".tjentic/tracker.toml", SELECTION)]);
    let request = "019a0000-0000-7000-8000-00000000c0de";
    let line = format!(
        "tj item create --tracker issues --request-id {request} --title {}-native-item",
        client.name()
    );

    let mut outcomes = Vec::new();
    for _ in 0..2 {
        let call = model.run_shell(&line);
        client.print(&profile, &project, "Create the fixture's item.");
        let output = model
            .output(&call)
            .unwrap_or_else(|| panic!("{client:?} returned no result for {line}"));
        let item = record(&output);
        assert_eq!(item["ref"], "github:github.com/paper/widget:1", "{item:#}");
        assert_eq!(item["request"], request, "{item:#}");
        outcomes.push(item["outcome"].as_str().unwrap().to_owned());
    }

    assert_eq!(outcomes, ["created", "recorded"]);
    let calls = fs::read_to_string(profile.bin().join("calls")).unwrap();
    assert_eq!(
        calls.lines().filter(|call| call.starts_with(POST)).count(),
        1,
        "{calls}"
    );
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_session_creates_an_item_once_through_tj_item_create() {
    creates_an_item_once_through_the_clients_shell(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_session_creates_an_item_once_through_tj_item_create() {
    creates_an_item_once_through_the_clients_shell(Client::Codex);
}
