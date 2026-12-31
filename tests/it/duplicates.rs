//! The `[gates.items.duplicates]` gate: an item like one already in the tracker is filed only once its
//! filer says how it differs, as `tj item create` and the `create_item` tool run it.

use std::{
    fs,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};

use super::{
    github::{PARTS, Project, SELECTION, failure, json as printed},
    mcp::{Server, item, mcp},
};

const POST: &str = "POST repos/paper/widget/issues ";
const LIST: &str = "GET graphql ";

/// This repository's #505, which an agent filed again as #629.
const FIRST: &str =
    "tj handoff opens the recipient's tab on Linux, macOS and Windows, not only in Kitty";
const AGAIN: &str = "tj handoff: open the recipient's tab in any terminal, not only Kitty";

/// A project whose `[gates.items.duplicates]` gate is `mode`, or unset.
fn project(mode: Option<&str>) -> Project {
    let project = Project::new(Some(SELECTION));
    let gate = mode.map_or_default(|mode| format!("[gates.items.duplicates]\nmode = \"{mode}\"\n"));
    fs::write(
        project.checkout().join(".tjentic/config.toml"),
        format!("{PARTS}{gate}"),
    )
    .unwrap();
    project
}

/// Hold issue `number` titled `title`, closed `days` ago or still open.
fn hold(project: &Project, number: u64, title: &str, days: Option<i64>) {
    let closed = days.map(|days| (Utc::now() - TimeDelta::days(days)).to_rfc3339());
    let issue = json!({
        "number": number,
        "id": 1000 + number,
        "html_url": format!("https://github.com/paper/widget/issues/{number}"),
        "title": title,
        "body": null,
        "created_at": "2026-11-27T12:00:00Z",
        "state": if closed.is_some() { "closed" } else { "open" },
        "closed_at": closed,
    });
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    fs::write(issues.join(format!("{number}.json")), issue.to_string()).unwrap();
}

/// `tj item create`'s arguments for an item titled `title`.
fn titled<'a>(title: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut arguments = super::github::with("--title", title);
    arguments.extend_from_slice(extra);
    arguments
}

#[test]
fn an_item_like_an_open_one_is_refused_until_its_filer_says_how_it_differs() {
    let project = project(Some("refuse"));
    hold(&project, 505, FIRST, None);
    for title in [FIRST, AGAIN] {
        let error = failure(&project.run(&titled(title, &[])));
        for part in [
            "nothing was created",
            "https://github.com/paper/widget/issues/505",
            "add what is new there",
            "--differs '#505=WHY'",
        ] {
            assert!(error.contains(part), "{error}");
        }
    }
    assert_eq!(project.calls(POST), 0);
    assert_eq!(project.requests(), 0);

    let other = titled(AGAIN, &["--differs", "#7=It is about notes"]);
    assert!(failure(&project.run(&other)).contains("#505=WHY"));
    let empty = titled(AGAIN, &["--differs", "#505= "]);
    assert!(failure(&project.run(&empty)).contains("say how the new item differs"));

    let differs = titled(AGAIN, &["--differs", "#505=It adds Ghostty alone"]);
    let filed = printed(&project.run(&differs));
    assert_eq!(filed["outcome"], "created");
    assert_eq!(filed["warning"], Value::Null);
    let body = project.issue(506)["body"].as_str().unwrap().to_owned();
    assert!(
        body.ends_with("Differs from #505: It adds Ghostty alone\n"),
        "{body}"
    );

    // Its own item is now like it, and a repeat still returns that item.
    let again = printed(&project.run(&differs));
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(again["ref"], filed["ref"]);
    assert_eq!(project.calls(POST), 1);
}

#[test]
fn an_item_is_not_filed_where_a_gate_is_one_tj_does_not_know() {
    let project = project(None);
    fs::write(
        project.checkout().join(".tjentic/config.toml"),
        format!("{PARTS}[gates.reviews.stale]\nmode = \"refuse\"\n"),
    )
    .unwrap();

    let error = failure(&project.run(&titled(FIRST, &[])));

    assert!(error.contains("fix it there"), "{error}");
    assert_eq!(project.calls(POST), 0);
}

#[test]
fn only_an_item_closed_recently_still_counts() {
    let project = project(Some("refuse"));
    hold(&project, 4, FIRST, Some(3));
    let error = failure(&project.run(&titled(AGAIN, &[])));
    assert!(error.contains("issues/4"), "{error}");
    assert!(error.contains("reopen it if it is closed"), "{error}");

    hold(&project, 4, FIRST, Some(40));
    printed(&project.run(&titled(AGAIN, &[])));
}

#[test]
fn a_repository_that_only_warns_files_the_item_and_names_the_one_it_is_like() {
    let project = project(None);
    hold(&project, 505, FIRST, None);
    let filed = printed(&project.run(&titled(AGAIN, &[])));
    let warning = filed["warning"].as_str().unwrap();
    assert!(warning.contains("issues/505"), "{warning}");
}

#[test]
fn a_repository_that_turns_the_gate_off_searches_nothing() {
    let project = project(Some("off"));
    hold(&project, 505, FIRST, None);
    let filed = printed(&project.run(&titled(AGAIN, &[])));
    assert_eq!(filed["warning"], Value::Null);
    assert_eq!(project.calls(LIST), 0);
}

#[test]
fn a_tracker_that_cannot_be_searched_stops_an_item_only_where_the_gate_refuses() {
    for (mode, files) in [("refuse", false), ("warn", true)] {
        let project = project(Some(mode));
        project.once("list", "fail");
        let output = project.run(&titled(AGAIN, &[]));
        let said = if files {
            printed(&output)["warning"].as_str().unwrap().to_owned()
        } else {
            failure(&output)
        };
        assert!(
            said.contains("can't tell whether this item is already filed"),
            "{said}"
        );
        assert_eq!(project.calls(POST), usize::from(files));
    }
}

#[test]
fn a_repeat_sent_while_the_first_is_filed_returns_its_item() {
    let project = project(Some("refuse"));
    project.once("list", "pause");
    let repeat = project
        .command(&titled(AGAIN, &[]))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(50);
    while !project.fixture().join("posting").exists() {
        assert!(Instant::now() < deadline, "the repeat never searched");
        thread::sleep(Duration::from_millis(10));
    }
    let first = printed(&project.run(&titled(AGAIN, &[])));
    assert_eq!(first["outcome"], "created");
    fs::write(project.fixture().join("release"), "").unwrap();

    let repeated = printed(&repeat.wait_with_output().unwrap());
    assert_eq!(repeated["outcome"], "recorded");
    assert_eq!(repeated["ref"], first["ref"]);
}

#[test]
fn a_warning_is_given_though_the_item_could_not_be_finished() {
    let project = project(None);
    hold(&project, 505, FIRST, None);
    project.once("link", "fail");
    let error = failure(&project.run(&titled(AGAIN, &["--parent", "#505"])));
    assert!(error.contains("this item looks like"), "{error}");
    assert_eq!(project.calls(POST), 1, "{error}");
}

#[test]
fn a_refused_request_with_its_own_id_needs_another() {
    let project = project(Some("refuse"));
    hold(&project, 505, FIRST, None);
    let id = "bdad00c3-2cb6-45da-ad44-9995fdf85de1";
    let error = failure(&project.run(&titled(AGAIN, &["--request-id", id])));
    assert!(error.contains("with another --request-id"), "{error}");
}

#[test]
fn the_tool_refuses_a_likely_duplicate_and_names_its_own_argument() {
    let project = project(Some("refuse"));
    hold(&project, 505, FIRST, None);
    let mut server = Server::start(
        mcp(
            project.root.path(),
            &project.checkout(),
            &["--host", "codex"],
        )
        .env("PATH", project.path()),
    );
    let mut again = item();
    again["title"] = json!(AGAIN);
    let (failed, text) = server.call("create_item", &again, None);
    assert!(failed, "{text}");
    assert!(text.contains("issues/505"), "{text}");
    assert!(text.contains(r##"`differs`: {"#505": "WHY"}"##), "{text}");

    again["differs"] = json!({"#505": "It adds Ghostty alone"});
    let (failed, text) = server.call("create_item", &again, None);
    assert!(!failed, "{text}");
}
