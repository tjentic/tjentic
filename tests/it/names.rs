//! What `tj` calls a session's tab: the items it works on first, then what the work is.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    process::{Command, Output, Stdio},
};

use chrono::Utc;
use serde_json::Value;
use tj::{
    domain::{
        client::Client,
        session::{Handle, Role},
        tracker::Reference,
    },
    sqlite::Store,
};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{EXIT, Rig, after, eventually},
    scratch, state,
};

/// Kitty's remote control for one tab, whose name is the file `tab`.
const KITTEN: &str = r#"#!/bin/sh
tab="$(dirname "$0")/../tab"
for last; do :; done
case "$4" in
ls) printf '[{"tabs":[{"title":"%s"}]}]' "$(cat "$tab")" ;;
set-tab-title) printf '%s' "$last" > "$tab" ;;
esac
"#;

/// A scratch user whose project selects the issues of `paper/widget`.
fn rig() -> Rig {
    let rig = Rig::new();
    let folder = rig.project.join(".tjentic");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("tracker.toml"),
        "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\n",
    )
    .unwrap();
    fs::create_dir_all(rig.path("home")).unwrap();
    rig
}

/// The issue `number` of the project.
fn issue(number: u32) -> Reference {
    Reference::parse(
        &format!("https://github.com/paper/widget/issues/{number}"),
        None,
    )
    .unwrap()
}

/// Hand `item` off from a new session, titled `Comment split`.
fn hand_off(rig: &Rig, item: &str) -> Output {
    rig.handoff(
        &Uuid::new_v4().to_string(),
        &[
            item,
            "--next",
            "Fix it",
            "--title",
            "Comment split",
            "--lane",
            "L4",
            "--reason",
            "r",
        ],
    )
}

/// The transfer `offered` recorded.
fn transfer(offered: &Output) -> String {
    assert!(
        offered.status.success(),
        "{}",
        String::from_utf8_lossy(&offered.stderr)
    );
    let receipt: Value = serde_json::from_slice(&offered.stdout).unwrap();
    receipt["transfer"].as_str().unwrap().to_owned()
}

/// `tj claude` as the recipient of `transfer`.
fn recipient(rig: &Rig, transfer: &str) -> Command {
    let mut command = rig.command(&rig.path("home"), None);
    command.args(["--handoff", transfer]);
    command
}

/// `tj recover session`, from a plain shell.
fn recover(rig: &Rig, session: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut command, rig.root.path());
    let path = std::env::var_os("PATH").unwrap();
    let path = std::iter::once(rig.path("bin")).chain(std::env::split_paths(&path));
    command
        .args([
            "recover",
            session,
            "--github-api",
            rig.github.api().as_str(),
        ])
        .current_dir(&rig.project)
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("HOME", rig.path("home"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// The name the stand-in client was last given.
fn named(rig: &Rig) -> Option<String> {
    let arguments = rig.arguments();
    let name = arguments.iter().find_map(|a| a.strip_prefix("--name="));
    name.map(str::to_owned)
}

#[test]
fn a_tab_for_items_starts_with_each_when_handed_off_and_when_recovered() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());

    let offered = hand_off(&rig, "#620 https://github.com/paper/press/issues/14");
    let transfer = transfer(&offered);
    let opened = fs::read_to_string(rig.path("kitten-args")).unwrap();
    let opened: Vec<String> = opened.lines().map(str::to_owned).collect();
    let ran = recipient(&rig, &transfer).output().unwrap();

    let name = "#620 press#14 Comment split";
    assert_eq!(after(&opened, "--tab-title"), name);
    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(named(&rig).as_deref(), Some(name));
    let session = after(&rig.arguments(), "--session-id").to_owned();
    let handle = Handle::new(Client::Claude, session.parse().unwrap());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    assert_eq!(store.item_owner(&issue(620)).unwrap(), Some(handle));

    // What Claude calls it now stays, after the items the session owns now.
    let history = rig.path(&format!("claude/projects/stand-in/{session}.jsonl"));
    let renamed = serde_json::json!(
        {"type": "custom-title", "customTitle": "#620 press#14 Split it", "sessionId": session}
    );
    let kept = fs::read_to_string(&history).unwrap();
    fs::write(&history, format!("{kept}{renamed}\n")).unwrap();
    store
        .link(handle, issue(622), Role::owner(), Utc::now())
        .unwrap();
    drop(store);
    let ran = recover(&rig, &session);

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(named(&rig).as_deref(), Some("#620 press#14 #622 Split it"));
}

#[test]
fn a_recovered_session_with_no_item_is_named_only_when_tj_named_it() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    rig.claude(&rig.project, None);
    let plain = after(&rig.arguments(), "--session-id").to_owned();

    recover(&rig, &plain);

    assert_eq!(named(&rig), None);

    let transfer = transfer(&rig.handoff(
        &Uuid::new_v4().to_string(),
        &["Task", "--title", "A task", "--lane", "L4", "--reason", "r"],
    ));
    recipient(&rig, &transfer).output().unwrap();
    let task = after(&rig.arguments(), "--session-id").to_owned();
    let history = rig.path(&format!("claude/projects/stand-in/{task}.jsonl"));
    let kept = fs::read_to_string(&history).unwrap();
    let title =
        serde_json::json!({"type": "custom-title", "customTitle": "A task", "sessionId": task});
    fs::write(&history, format!("{kept}{title}\n")).unwrap();

    recover(&rig, &task);

    assert_eq!(named(&rig).as_deref(), Some("A task"));
}

#[test]
fn a_running_tab_keeps_its_items_first_whoever_renames_it_or_links_another() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let transfer = transfer(&hand_off(&rig, "#620"));
    let kitten = rig.path("bin/kitten");
    fs::write(&kitten, KITTEN).unwrap();
    fs::set_permissions(&kitten, fs::Permissions::from_mode(0o755)).unwrap();
    let tab = rig.path("tab");
    let called = |name: &str| fs::read_to_string(&tab).is_ok_and(|now| now == name);
    fs::write(&tab, "Renamed by the agent").unwrap();

    let mut running = recipient(&rig, &transfer)
        .env("STAND_IN_WAIT", "1")
        .env("KITTY_LISTEN_ON", "unix:/kitty")
        .env("KITTY_WINDOW_ID", "3")
        .env("KITTY_PID", std::process::id().to_string())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    eventually("the item never came back to the tab's name", || {
        called("#620 Renamed by the agent")
    });
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let mut owner = None;
    eventually("the recipient never owned its item", || {
        owner = store.item_owner(&issue(620)).unwrap();
        owner.is_some()
    });
    store
        .link(owner.unwrap(), issue(622), Role::owner(), Utc::now())
        .unwrap();
    eventually("the second item never reached the tab's name", || {
        called("#620 #622 Renamed by the agent")
    });
    running.kill().unwrap();
    running.wait().unwrap();
}

#[test]
fn an_item_a_session_owns_is_not_handed_off_however_it_is_written() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let owner = Handle::new(Client::Claude, Uuid::new_v4());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    store
        .register_discovered(owner, &rig.project, Utc::now())
        .unwrap();
    store
        .link(owner, issue(620), Role::owner(), Utc::now())
        .unwrap();
    drop(store);

    let refused = hand_off(&rig, "#7 https://github.com/paper/widget/issues/620");

    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains(&owner.native_id().to_string()), "{said}");
}
