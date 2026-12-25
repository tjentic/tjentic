//! Native item creation: TJ's tools called from inside a client's session, served by `tj mcp`.
//! `create_item` creates an item once in a stand-in GitHub, and the same request again returns
//! the recorded item. `watch_pull_request` records a wait for the session that called it, as its
//! client names it. `tj handoff` asks each client for its limits.

use std::{env, fs, path::Path, process::Command};

use serde_json::{Value, json};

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

/// The item record `create_item` returned. Codex puts its own lines before a tool's text and
/// `Output:` before its first line, so the record starts at a line's first `{`.
fn record(output: &str) -> Value {
    output
        .lines()
        .filter_map(|line| line.find('{').map(|start| &line[start..]))
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find(|value| value.get("outcome").is_some())
        .unwrap_or_else(|| panic!("no item record in the tool's output:\n{output}"))
}

fn creates_an_item_once_through_tjs_tool(client: Client) {
    let model = Model::start();
    let profile = Profile::new(&model);
    gh(&profile.bin());
    let project = profile.project(
        "project",
        &[
            (".tjentic/tracker.toml", SELECTION),
            (".tjentic/config.toml", "parts = [\"review\"]\n"),
        ],
    );
    let request = "019a0000-0000-7000-8000-00000000c0de";
    let arguments = json!({
        "tracker": "issues",
        "request_id": request,
        "title": format!("{}-native-item", client.name()),
        "type": "Task",
        "priority": "P3",
        "affects": ["review"],
        "needs": ["none"],
        "problem": "The fixture needs an item.",
        "done_when": ["The item exists"],
        "owner": "none",
    });

    let mut outcomes = Vec::new();
    for _ in 0..2 {
        let call = model.call_tj("create_item", arguments.clone());
        client.print_with_tools(&profile, &project, "Create the fixture's item.");
        let output = model
            .output(&call)
            .unwrap_or_else(|| panic!("{client:?} returned no result for create_item"));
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
fn a_claude_session_creates_an_item_once_through_create_item() {
    creates_an_item_once_through_tjs_tool(Client::Claude);
}

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_session_creates_an_item_once_through_create_item() {
    creates_an_item_once_through_tjs_tool(Client::Codex);
}

/// A wait is recorded for the conversation that called the tool: Claude names it in the
/// environment it gives `tj mcp`, and Codex in each call's `_meta`. Unix only: on Windows a
/// runtime the tool starts inherits the server's output (#391) until stage 5a's launcher of the
/// runtime.
#[cfg(unix)]
fn waits_for_the_calling_conversation(client: Client) {
    use diesel::{RunQueryDsl, dsl, sql_types::Text};

    let model = Model::start();
    let profile = Profile::new(&model);
    let root = profile.folder("");
    let _reaper = super::super::Reaper(&root);
    gh(&profile.bin());
    let project = profile.project("project", &[]);
    let mut git = profile.command("git");
    git.args([
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "start",
    ])
    .current_dir(&project);
    super::profile::succeeded(&super::profile::run(git), "git commit");
    let mut head = profile.command("git");
    head.args(["rev-parse", "HEAD"]).current_dir(&project);
    let head = super::profile::succeeded(&super::profile::run(head), "git rev-parse");
    let links = json!({"totalCount": 1, "nodes": [
        {"url": super::super::PR, "headRefOid": head.trim(), "state": "OPEN", "mergeCommit": null}
    ]});
    let forge =
        json!({"data": {"repository": {"issue": {"closedByPullRequestsReferences": links}}}});
    fs::write(profile.bin().join("forge.json"), forge.to_string()).unwrap();

    let call = model.call_tj(
        "watch_pull_request",
        json!({"issue": super::super::ISSUE, "item": "widget"}),
    );
    let turn = client.print_with_tools(&profile, &project, "Wait for the fixture's PR.");
    let output = model
        .output(&call)
        .unwrap_or_else(|| panic!("{client:?} returned no result for watch_pull_request"));

    assert!(output.contains("Registered widget"), "{output}");
    let store = profile
        .folder("state")
        .join("tjentic")
        .join("store.sqlite3");
    let waits: Vec<(String, String)> =
        dsl::sql::<(Text, Text)>("SELECT host, thread FROM pr_waits")
            .load(&mut super::super::read_only(&store))
            .unwrap();
    assert_eq!(waits, [(client.name().to_owned(), turn.session)]);
}

#[cfg(unix)]
#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_claude_sessions_wait_is_for_its_own_conversation() {
    waits_for_the_calling_conversation(Client::Claude);
}

#[cfg(unix)]
#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn a_codex_sessions_wait_is_for_its_own_thread() {
    waits_for_the_calling_conversation(Client::Codex);
}

/// Each client still takes TJ's question about its limits. The scratch user has no plan, so each
/// says that, where a client that dropped the question would refuse or not answer it.
#[cfg(unix)]
#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn each_client_answers_what_its_account_has_left() {
    for (client, answer) in [
        (Client::Claude, "isn't signed in with a plan"),
        (Client::Codex, "authentication required"),
    ] {
        let model = Model::start();
        let profile = Profile::new(&model);
        let root = profile.folder("");
        let _reaper = super::super::Reaper(&root);
        let terminal = "[terminal]\ncommand = [\"echo\", \"{command}\"]\n";
        let settings = profile.folder("config").join("tjentic");
        fs::create_dir_all(&settings).unwrap();
        fs::write(settings.join("config.toml"), terminal).unwrap();
        let project = profile.project("project", &[]);

        let output = profile.tj(
            &project,
            &[
                "handoff",
                "Read the limits",
                "--title=Limits",
                "--lane=L1",
                "--reason=A native case",
                "--host",
                client.name(),
            ],
        );

        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains(answer), "{client:?}: {said}");
    }
}
