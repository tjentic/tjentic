//! Who owns a filed item: TJ asks before it files one, tells the session that owns it, and
//! lists the open items no session owns.

use std::{
    io::{BufRead as _, BufReader, Read},
    path::Path,
    process::{Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use chrono::Utc;
use diesel::connection::SimpleConnection as _;
use newtype_uuid::TypedUuid;
use serde_json::{Value, json};
use tj::{
    domain::{
        client::Client,
        session::{Handle, Launch, Placement, Title, Wrapper},
    },
    processes::Table,
    sqlite::Store,
};

use super::{
    Reaper,
    github::{Project, SELECTION, failure, json},
};

const FILER: &str = "019a0000-0000-7000-8000-0000000000f1";
const OWNER: &str = "019a0000-0000-7000-8000-0000000000a1";
const POST: &str = "POST repos/paper/widget/issues ";

/// `tj item create`'s arguments with every field but the owner.
const FIELDS: [&str; 15] = [
    "create",
    "--title",
    "Review never settles",
    "--type",
    "Bug",
    "--priority",
    "P1",
    "--affects",
    "review",
    "--needs",
    "none",
    "--problem",
    "Each round finds more.",
    "--done-when",
    "It settles",
];

/// Record that `client`'s session `id` runs in `folder` in a tab named `title`. This process
/// stands in for its `tj`.
fn running(state: &Path, client: Client, id: &str, folder: &Path, title: &str) -> Handle {
    let handle = Handle::new(client, id.parse().unwrap());
    let placement = Placement {
        client,
        cwd: folder.to_path_buf(),
        worktree: Some(folder.to_path_buf()),
        terminal: None,
        title: Some(Title::parse(title).unwrap()),
        item: None,
        parent: None,
    };
    let wrapper = Wrapper::running(std::process::id(), &Table)
        .unwrap()
        .unwrap();
    let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, Utc::now());
    Store::open(state)
        .unwrap()
        .open_launch(launch, Some(handle), &Table, Utc::now())
        .unwrap();
    handle
}

/// File the item for `owner` from the Claude session [`FILER`].
fn file(project: &Project, owner: &[&str]) -> Output {
    let mut arguments = FIELDS.to_vec();
    arguments.extend_from_slice(owner);
    project
        .command(&arguments)
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", FILER)
        .output()
        .unwrap()
}

/// The project, with [`FILER`] and [`OWNER`] running in it.
fn project() -> (Project, Handle) {
    let project = Project::new(Some(SELECTION));
    let state = super::state(project.root.path());
    let folder = project.root.path().join("checkout");
    running(&state, Client::Claude, FILER, &folder, "Build priority");
    let owner = running(&state, Client::Claude, OWNER, &folder, "Fix review faults");
    (project, owner)
}

/// What is waiting for `session`, by the store.
fn waiting(project: &Project, session: Handle) -> usize {
    Store::open(&super::state(project.root.path()))
        .unwrap()
        .pending_messages(session)
        .unwrap()
        .len()
}

#[test]
fn an_item_without_an_owner_is_refused_with_the_sessions_running_here() {
    let (project, owner) = project();
    let elsewhere = tempfile::tempdir().unwrap();
    let state = super::state(project.root.path());
    let away = "019a0000-0000-7000-8000-0000000000e1";
    running(&state, Client::Claude, away, elsewhere.path(), "Elsewhere");

    let error = failure(&file(&project, &[]));

    assert!(error.contains("nothing was created"), "{error}");
    assert!(error.contains("--owner"), "{error}");
    assert!(error.contains(&owner.to_string()), "{error}");
    assert!(error.contains("Fix review faults"), "{error}");
    assert!(!error.contains(away), "{error}");
    let unknown = "claude:019a0000-0000-7000-8000-0000000000b1";
    let error = failure(&file(&project, &["--owner", unknown]));
    assert!(error.contains("no record of session"), "{error}");
    assert!(error.contains(&owner.to_string()), "{error}");
    assert_eq!(project.calls(POST), 0);
}

#[test]
fn an_item_filed_for_a_running_session_reaches_it_once() {
    let (project, owner) = project();
    let _reaper = Reaper(project.root.path());
    let named = owner.to_string();

    let filed = json(&file(&project, &["--owner", &named]));

    assert_eq!(filed["owner"], named);
    assert_eq!(filed["told"], "TJ shows it in the running session");
    // Repeating the request tells the owner nothing more.
    assert_eq!(
        json(&file(&project, &["--owner", &named]))["outcome"],
        "recorded"
    );
    assert_eq!(waiting(&project, owner), 1);
    let output = super::tj(project.root.path())
        .args(["watch", "--once"])
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", OWNER)
        .output()
        .unwrap();
    let event: Value = json(&output);
    let text = event["text"].as_str().unwrap();
    for part in [
        FILER,
        "Review never settles",
        "https://github.com/paper/widget/issues/1",
    ] {
        assert!(text.contains(part), "{text}");
    }
    assert_eq!(waiting(&project, owner), 0);
    // Told once, it isn't told again by a repeat.
    json(&file(&project, &["--owner", &named]));
    assert_eq!(waiting(&project, owner), 0);
    // An owned item doesn't move to another session.
    let error = failure(&file(&project, &["--owner", "self"]));
    assert!(
        error.contains(&format!("is owned by session {named}")),
        "{error}"
    );
}

#[test]
fn a_watch_waits_out_a_locked_store_at_its_start_and_later() {
    let (project, owner) = project();
    let root = project.root.path();
    let _reaper = Reaper(root);
    let named = owner.to_string();
    json(&file(&project, &["--owner", &named]));
    assert!(super::tj(root).arg("ensure").status().unwrap().success());
    let mut lock = super::sql(&super::state(root));
    lock.batch_execute("PRAGMA busy_timeout=20000; BEGIN EXCLUSIVE")
        .unwrap();
    let mut watch = super::tj(root)
        .arg("watch")
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", OWNER)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (sender, lines) = mpsc::channel();
    let errors = watch.stderr.take().unwrap();
    let events = watch.stdout.take().unwrap();
    let outputs: [Box<dyn Read + Send>; 2] = [Box::new(errors), Box::new(events)];
    for output in outputs {
        let sender = sender.clone();
        thread::spawn(move || {
            let lines = BufReader::new(output).lines();
            lines
                .map_while(Result::ok)
                .try_for_each(|line| sender.send(line))
        });
    }
    let next = || lines.recv_timeout(Duration::from_secs(40)).unwrap();

    let at_start = next();
    lock.batch_execute("COMMIT").unwrap();
    let first = next();
    lock.batch_execute("BEGIN EXCLUSIVE").unwrap();
    let later = next();
    lock.batch_execute("COMMIT").unwrap();
    let request = "019a0000-0000-7000-8000-0000000000d1";
    json(&file(
        &project,
        &["--owner", &named, "--request-id", request],
    ));
    let second = next();

    for waited in [at_start, later] {
        assert!(waited.contains("tj watch tries again"), "{waited}");
        assert!(waited.contains("database is locked"), "{waited}");
    }
    assert!(first.contains("issues/1"), "{first}");
    assert!(second.contains("issues/2"), "{second}");
    watch.kill().unwrap();
    watch.wait().unwrap();
}

#[test]
fn a_session_that_keeps_the_item_it_files_is_told_nothing() {
    let (project, _) = project();

    let filed = json(&file(&project, &["--owner", "self"]));

    assert_eq!(filed["owner"], format!("claude:{FILER}"));
    assert_eq!(filed["told"], json!(null));
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());
    assert_eq!(waiting(&project, filer), 0);
}

#[test]
fn a_filer_is_told_that_a_running_codex_session_hears_of_it_later() {
    let (project, _) = project();
    let state = super::state(project.root.path());
    let folder = project.root.path().join("checkout");
    let thread = "019a0000-0000-7000-8000-0000000000c1";
    let codex = running(&state, Client::Codex, thread, &folder, "Merge five");

    let filed = json(&file(&project, &["--owner", &codex.to_string()]));

    let told = filed["told"].as_str().unwrap();
    assert!(
        told.contains("can't reach a running Codex session"),
        "{told}"
    );
    assert_eq!(waiting(&project, codex), 1);
}

#[test]
fn open_items_are_listed_with_their_owner_and_the_unowned_alone_on_request() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    // Filed outside TJ, as with `gh issue create`.
    project.seed(7);
    let list = |arguments: &[&str]| {
        let output = project.run(arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let all = list(&["list"]);
    let row = all.lines().find(|line| line.starts_with("#1 ")).unwrap();
    for part in [
        "Review never settles",
        "Fix review faults",
        "running",
        OWNER,
    ] {
        assert!(row.contains(part), "{all}");
    }
    let row = all.lines().find(|line| line.starts_with("#7 ")).unwrap();
    assert!(row.contains("Parent") && row.contains("none"), "{all}");
    assert!(
        all.contains("2 open, 1 with no owner on this machine"),
        "{all}"
    );

    let unowned = list(&["list", "--unowned"]);
    assert!(unowned.contains("#7 "), "{unowned}");
    assert!(!unowned.contains("Review never settles"), "{unowned}");
}
