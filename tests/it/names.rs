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
    owners, scratch, state,
};

/// Kitty's remote control for one tab, whose name is the file `tab`, or while that is empty what
/// its window is called, the file `window`.
const KITTEN: &str = r#"#!/bin/sh
tab="$(dirname "$0")/../tab"
: > "$tab.queried"
window="$(cat "$(dirname "$0")/../window")"
for last; do :; done
case "$4" in
ls)
    name="$(cat "$tab")"
    [ -n "$name" ] && given=true || given=false
    printf '[{"tabs":[{"title":"%s","title_overridden":%s,"windows":[{"id":3,"title":"%s"}]}]}]' \
        "${name:-$window}" "$given" "$window" ;;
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
    hand_off_from(rig, &Uuid::new_v4().to_string(), item)
}

/// As [`hand_off`], from the session `sender`.
fn hand_off_from(rig: &Rig, sender: &str, item: &str) -> Output {
    rig.handoff(
        sender,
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
    recovering(rig, session).output().unwrap()
}

/// The command [`recover`] runs.
fn recovering(rig: &Rig, session: &str) -> Command {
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
        .stdin(Stdio::null());
    command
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

    // Claude's own title for it doesn't take the place of the recorded one.
    let recovered = recover(&rig, &session);

    assert_eq!(recovered.status.code(), Some(EXIT));
    assert_eq!(named(&rig).as_deref(), Some(name));

    // The name it was given since stays whole, after the items the session owns now.
    let history = rig.path(&format!("claude/projects/stand-in/{session}.jsonl"));
    let renamed = serde_json::json!(
        {"type": "custom-title", "customTitle": "#620 press#14 Split a comment that is too long for GitHub", "sessionId": session}
    );
    let kept = fs::read_to_string(&history).unwrap();
    fs::write(&history, format!("{kept}{renamed}\n")).unwrap();
    super::link(&mut store, handle, issue(622), Role::owner());
    drop(store);
    let ran = recover(&rig, &session);

    assert_eq!(
        ran.status.code(),
        Some(EXIT),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(
        named(&rig).as_deref(),
        Some("#620 press#14 #622 Split a comment that is too long for GitHub")
    );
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
    recover(&rig, &task);

    assert_eq!(named(&rig).as_deref(), Some("A task"));
}

/// Put `rig`'s Kitty in place, with a tab that shows what its window is called, `window`.
fn kitty(rig: &Rig, window: &str) {
    let kitten = rig.path("bin/kitten");
    fs::write(&kitten, KITTEN).unwrap();
    fs::set_permissions(&kitten, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(rig.path("tab"), "").unwrap();
    fs::write(rig.path("window"), window).unwrap();
}

/// Have `command` run its client in `rig`'s Kitty until it is ended.
fn in_kitty(command: &mut Command) -> &mut Command {
    command
        .env("STAND_IN_WAIT", "1")
        .env("KITTY_LISTEN_ON", "unix:/kitty")
        .env("KITTY_WINDOW_ID", "3")
        .env("KITTY_PID", std::process::id().to_string())
        .stdout(Stdio::null())
}

/// End the client that waits in `rig`, and wait for `running`, its `tj`.
fn close(rig: &Rig, mut running: std::process::Child) {
    let client = fs::read_to_string(rig.path("pid")).unwrap();
    let ended = Command::new("kill").arg(client.trim()).status().unwrap();
    assert!(ended.success());
    running.wait().unwrap();
}

#[test]
fn a_t3_thread_leaves_the_host_terminal_alone() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let transfer = transfer(&hand_off(&rig, "#620"));
    kitty(&rig, "Host terminal");
    let running = in_kitty(&mut recipient(&rig, &transfer))
        .env("T3CODE_THREAD_ID", "thread-42")
        .spawn()
        .unwrap();
    eventually("the client never started", || rig.path("pid").exists());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    eventually("the recipient never owned its item", || {
        store.item_owner(&issue(620)).unwrap().is_some()
    });
    close(&rig, running);
    assert!(!rig.path("tab.queried").exists());
}

#[test]
fn a_running_tab_keeps_its_items_first_whoever_renames_it_or_links_another() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let transfer = transfer(&hand_off(&rig, "#620"));
    kitty(&rig, "");
    let tab = rig.path("tab");
    let called = |name: &str| fs::read_to_string(&tab).is_ok_and(|now| now == name);
    fs::write(&tab, "Renamed by the agent").unwrap();

    let running = in_kitty(&mut recipient(&rig, &transfer)).spawn().unwrap();

    eventually("the item never came back to the tab's name", || {
        called("#620 Renamed by the agent")
    });
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let mut owner = None;
    eventually("the recipient never owned its item", || {
        owner = store.item_owner(&issue(620)).unwrap();
        owner.is_some()
    });
    let link = |store: &mut Store, number, role| {
        super::link(store, owner.unwrap(), issue(number), role);
    };
    link(&mut store, 622, Role::owner());
    eventually("the second item never reached the tab's name", || {
        called("#620 #622 Renamed by the agent")
    });
    link(&mut store, 620, Role::former_owner());
    link(&mut store, 622, Role::former_owner());
    eventually("the items it lost never left the tab's name", || {
        called("Renamed by the agent")
    });
    close(&rig, running);
}

/// `tj claude` in `rig`'s Kitty, once its tab, which the client names, starts with its item.
fn with_an_item(rig: &Rig) -> std::process::Child {
    kitty(rig, "* Fix the parser");
    let running = in_kitty(&mut rig.command(&rig.project, None))
        .spawn()
        .unwrap();
    eventually("the client never started", || rig.path("pid").exists());
    let session = after(&rig.arguments(), "--session-id").to_owned();
    let handle = Handle::new(Client::Claude, session.parse().unwrap());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    super::link(&mut store, handle, issue(620), Role::owner());
    eventually("the item never reached the tab's name", || {
        fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == "#620 Fix the parser")
    });
    running
}

#[test]
fn a_tab_the_client_names_follows_it_after_its_items_and_is_its_own_again_at_the_end() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let running = with_an_item(&rig);

    fs::write(rig.path("window"), "* Test the parser").unwrap();

    let called = |name: &str| fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == name);
    eventually(
        "the client's new title never reached the tab's name",
        || called("#620 Test the parser"),
    );
    close(&rig, running);
    assert!(called(""), "{:?}", fs::read_to_string(rig.path("tab")));
}

#[test]
fn a_name_the_user_gives_the_tab_stays_after_its_items_and_at_the_end() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let running = with_an_item(&rig);
    let called = |name: &str| fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == name);

    fs::write(rig.path("tab"), "Release").unwrap();
    eventually("the item never came back to the tab's name", || {
        called("#620 Release")
    });
    fs::write(rig.path("window"), "* Test the parser").unwrap();
    another_look();
    assert!(called("#620 Release"));

    // The last name given keeps the item, and the session ends before TJ sees it.
    fs::write(rig.path("tab"), "#620 Release two").unwrap();
    close(&rig, running);
    assert!(
        called("Release two"),
        "{:?}",
        fs::read_to_string(rig.path("tab"))
    );
}

/// Another session that runs in the tab, which this process stands in for, and owns `item`.
fn neighbour(rig: &Rig, item: &Reference) {
    let state = state(rig.root.path());
    let session = Uuid::new_v4().to_string();
    let other = owners::running(&state, Client::Claude, &session, &rig.project, "Other");
    super::link(
        &mut Store::open(&state).unwrap(),
        other,
        item.clone(),
        Role::owner(),
    );
}

/// Long enough for TJ to look at the tab's name again.
fn another_look() {
    std::thread::sleep(std::time::Duration::from_secs(6));
}

#[test]
fn a_tab_two_sessions_share_keeps_both_items_and_follows_the_client_once_one_has_left() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let running = with_an_item(&rig);
    let called = |name: &str| fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == name);
    // An item of another tracker, which only the store tells from any other word.
    neighbour(
        &rig,
        &Reference::parse("https://tracker.example/browse/KEY-3", None).unwrap(),
    );

    fs::write(rig.path("tab"), "KEY-3 #620 Fix the parser").unwrap();
    fs::write(rig.path("window"), "* Test the parser").unwrap();
    another_look();
    assert!(called("KEY-3 #620 Fix the parser"));

    // The other session ends and takes its item out.
    fs::write(rig.path("tab"), "#620 Fix the parser").unwrap();
    eventually("the tab never followed its client again", || {
        called("#620 Test the parser")
    });
    close(&rig, running);
    assert!(called(""), "{:?}", fs::read_to_string(rig.path("tab")));
}

#[test]
fn a_session_that_ends_leaves_the_other_one_s_item_in_a_name_the_user_gave() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let running = with_an_item(&rig);
    neighbour(&rig, &issue(7));

    fs::write(rig.path("tab"), "#7 \u{1f680} Release").unwrap();
    eventually("the item never came back to the tab's name", || {
        fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == "#620 #7 \u{1f680} Release")
    });
    close(&rig, running);

    assert_eq!(
        fs::read_to_string(rig.path("tab")).unwrap(),
        "#7 \u{1f680} Release"
    );
}

#[test]
fn a_recipient_shows_the_items_it_owns_beside_those_handed_to_it() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    rig.claude(&rig.project, None);
    let session = after(&rig.arguments(), "--session-id").to_owned();
    let handle = Handle::new(Client::Claude, session.parse().unwrap());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    super::link(&mut store, handle, issue(7), Role::owner());
    let transfer = transfer(&rig.handoff(
        &Uuid::new_v4().to_string(),
        &[
            "#620",
            "--next",
            "Fix it",
            "--title",
            "Comment split",
            "--to",
            &session,
            "--lane",
            "L4",
            "--reason",
            "r",
        ],
    ));

    recipient(&rig, &transfer).output().unwrap();

    assert_eq!(named(&rig).as_deref(), Some("#7 #620 Comment split"));
}

#[test]
fn a_recipient_s_tab_drops_an_item_another_session_took_while_the_offer_waited() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let transfer = transfer(&hand_off(&rig, "#620"));
    neighbour(&rig, &issue(620));
    kitty(&rig, "");
    fs::write(rig.path("tab"), "#620 Comment split").unwrap();

    let running = in_kitty(&mut recipient(&rig, &transfer)).spawn().unwrap();

    eventually("the item it never got stayed in the tab's name", || {
        fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == "Comment split")
    });
    close(&rig, running);
}

#[test]
fn an_item_of_any_tracker_that_a_session_owns_is_not_handed_off_by_its_address() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let address = "https://tracker.example/browse/KEY-3";
    let item = Reference::parse(address, None).unwrap();
    neighbour(&rig, &item);

    let offered = hand_off(&rig, address);

    assert!(!offered.status.success());
    let said = String::from_utf8_lossy(&offered.stderr);
    assert!(said.contains("KEY-3"), "{said}");
    for between in [" ", ",", ", "] {
        let two = format!("{address}{between}https://tracker.example/browse/KEY-4");
        let two = hand_off(&rig, &two);
        let said = String::from_utf8_lossy(&two.stderr);
        assert!(said.contains("give it alone"), "{said}");
    }
    let after_a_word = hand_off(&rig, &format!("KEY-4,{address}"));
    let said = String::from_utf8_lossy(&after_a_word.stderr);
    assert!(said.contains("give it alone"), "{said}");

    // The recipient owns one that no session has, and its tab says so.
    let free = "https://tracker.example/browse/KEY-4";
    let transfer = transfer(&hand_off(&rig, free));
    recipient(&rig, &transfer).output().unwrap();
    assert_eq!(named(&rig).as_deref(), Some("KEY-4 Comment split"));
    let session = after(&rig.arguments(), "--session-id").to_owned();
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    assert_eq!(
        store
            .item_owner(&Reference::parse(free, None).unwrap())
            .unwrap(),
        Some(Handle::new(Client::Claude, session.parse().unwrap()))
    );
}

#[test]
fn a_path_in_code_or_a_time_is_no_item_but_one_with_its_provider_and_scope_is() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let item = Reference::parse("jira:paper:KEY-3", None).unwrap();
    neighbour(&rig, &item);

    let owned = hand_off(&rig, "jira:paper:KEY-3");
    let said = String::from_utf8_lossy(&owned.stderr);
    assert!(!owned.status.success());
    assert!(said.contains("KEY-3"), "{said}");

    transfer(&hand_off(&rig, "Review std::fs::read callers at 10:30:45"));
    let path = transfer(&hand_off(&rig, "std::fs::read"));
    recipient(&rig, &path).output().unwrap();
    assert_eq!(named(&rig).as_deref(), Some("Comment split"));
}

#[test]
fn a_page_given_as_a_task_is_no_item() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let page = "https://tracker.example/browse/KEY-3";
    let neighbour_item = Reference::parse(page, None).unwrap();
    neighbour(&rig, &neighbour_item);

    transfer(&rig.handoff(
        &Uuid::new_v4().to_string(),
        &[page, "--title", "Read it", "--lane", "L4", "--reason", "r"],
    ));
}

#[test]
fn a_recovered_session_says_what_its_work_is_once_the_session_that_named_the_tab_leaves() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let offered = transfer(&rig.handoff(
        &Uuid::new_v4().to_string(),
        &["Task", "--title", "A task", "--lane", "L4", "--reason", "r"],
    ));
    recipient(&rig, &offered).output().unwrap();
    let session = after(&rig.arguments(), "--session-id").to_owned();
    neighbour(&rig, &issue(7));
    kitty(&rig, "* Fix the parser");
    fs::write(rig.path("tab"), "#7 Fix the parser").unwrap();
    fs::remove_file(rig.path("pid")).ok();
    let called = |name: &str| fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == name);

    let running = in_kitty(&mut recovering(&rig, &session)).spawn().unwrap();
    eventually("the client never started", || rig.path("pid").exists());
    another_look();
    assert!(called("#7 Fix the parser"));
    // The other session ends, and releases the name it took from its client.
    fs::write(rig.path("tab"), "").unwrap();

    eventually("the tab never said what the work is", || called("A task"));
    close(&rig, running);
    assert!(called(""), "{:?}", fs::read_to_string(rig.path("tab")));
}

#[test]
fn a_finished_item_stays_out_of_the_name_of_a_recovered_session_whose_title_starts_with_it() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    rig.claude(&rig.project, None);
    let session = after(&rig.arguments(), "--session-id").to_owned();
    let history = rig.path(&format!("claude/projects/stand-in/{session}.jsonl"));
    let title = serde_json::json!(
        {"type": "ai-title", "aiTitle": "#620 fix the parser", "sessionId": session}
    );
    let kept = fs::read_to_string(&history).unwrap();
    fs::write(&history, format!("{kept}{title}\n")).unwrap();
    let handle = Handle::new(Client::Claude, session.parse().unwrap());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let link = |store: &mut Store, role| {
        super::link(store, handle, issue(620), role);
    };
    link(&mut store, Role::owner());
    kitty(&rig, "");
    fs::remove_file(rig.path("pid")).ok();
    let called = |name: &str| fs::read_to_string(rig.path("tab")).is_ok_and(|now| now == name);

    let running = in_kitty(&mut recovering(&rig, &session)).spawn().unwrap();
    eventually("the client never started", || rig.path("pid").exists());
    eventually("the tab never said what the work is", || {
        called("#620 fix the parser")
    });
    link(&mut store, Role::former_owner());
    eventually("the item never left the tab's name", || {
        called("fix the parser")
    });
    another_look();

    assert!(
        called("fix the parser"),
        "{:?}",
        fs::read_to_string(rig.path("tab"))
    );
    close(&rig, running);
}

#[test]
fn an_item_a_session_owns_is_not_handed_off_however_it_is_written() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let sender = Uuid::new_v4().to_string();
    let waiting = transfer(&hand_off_from(&rig, &sender, "#620"));
    let owner = Handle::new(Client::Claude, Uuid::new_v4());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    store
        .register_discovered(owner, &rig.project, Utc::now())
        .unwrap();
    let refused = |offered: &Output, why: &[&str]| {
        assert!(!offered.status.success());
        let said = String::from_utf8_lossy(&offered.stderr);
        assert!(why.iter().all(|part| said.contains(part)), "{said}");
    };

    // Another offer of the item waits.
    let again = hand_off(&rig, "#7, https://github.com/paper/widget/issues/620");
    refused(&again, &["#620 has an offer waiting", &waiting]);

    super::link(&mut store, owner, issue(620), Role::owner());
    let session = owner.native_id().to_string();
    let again = hand_off(&rig, "#7, https://github.com/paper/widget/issues/620");
    refused(&again, &["#620", &session]);
    let retried = rig.handoff(&sender, &["--retry", &waiting]);
    refused(&retried, &["#620", &session]);
}

#[test]
fn items_are_told_from_other_words_or_the_handoff_is_refused() {
    let selected = rig();
    let _reaper = Reaper(selected.root.path());
    let said = |offered: &Output| String::from_utf8_lossy(&offered.stderr).into_owned();

    transfer(&hand_off(&selected, "7 and 8"));
    let again = hand_off(&selected, "#8");
    assert!(
        said(&again).contains("#8 has an offer waiting"),
        "{}",
        said(&again)
    );
    let mixed = hand_off(&selected, "#9 beside #10");
    assert!(said(&mixed).contains("\"beside\""), "{}", said(&mixed));
    // TJ writes another repository's item like this, which doesn't say whose repository it is.
    let short = hand_off(&selected, "press#14");
    assert!(
        said(&short).contains("cannot tell which item press#14 is"),
        "{}",
        said(&short)
    );

    // With no tracker, `#620` is a name like any other.
    let bare = Rig::new();
    let _bare = Reaper(bare.root.path());
    transfer(&hand_off(&bare, "#620"));
}
