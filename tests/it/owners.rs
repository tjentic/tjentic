//! Checks how TJ assigns work to sessions, tracks the owner across restarts and lists unclaimed
//! items.

use std::{
    fs,
    io::{BufRead as _, BufReader, Read},
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use diesel::connection::SimpleConnection as _;
use newtype_uuid::TypedUuid;
use serde_json::{Value, json};
use tj::{
    domain::{
        client::Client,
        delivery::{Failure, Receipt},
        item::{Created, assignment::Assignment},
        session::{Handle, Launch, Placement, Role, Title, Wrapper},
        tracker::Reference,
    },
    processes::{Ancestor, Table},
    sqlite::Store,
};

use super::{
    Reaper,
    github::{Project, SELECTION, failure, json},
    sessions::{self, Bench},
    waits,
};

const FILER: &str = "019a0000-0000-7000-8000-0000000000f1";
const OWNER: &str = "019a0000-0000-7000-8000-0000000000a1";
/// The first item [`file`] files.
const ITEM: &str = "https://github.com/paper/widget/issues/1";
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
pub(super) fn running(
    state: &Path,
    client: Client,
    id: &str,
    folder: &Path,
    title: &str,
) -> Handle {
    let handle = Handle::new(client, id.parse().unwrap());
    launched(
        state,
        client,
        Some(handle),
        folder,
        title,
        std::process::id(),
    );
    handle
}

/// As [`running`], for a launch whose `session` may not be known yet.
fn launched(
    state: &Path,
    client: Client,
    session: Option<Handle>,
    folder: &Path,
    title: &str,
    pid: u32,
) {
    let placement = Placement {
        client,
        cwd: folder.to_path_buf(),
        worktree: Some(folder.to_path_buf()),
        host: None,
        title: Some(Title::parse(title).unwrap()),
        item: None,
        parent: None,
        copy_of: None,
    };
    let wrapper = Wrapper::running(pid, &Table).unwrap().unwrap();
    let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, Utc::now());
    Store::open(state)
        .unwrap()
        .open_launch(launch, session, &Table, Utc::now())
        .unwrap();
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

/// The answer to `judgement` of a session [`runs_on_l3`] gave a history, which keeps the work.
fn here(judgement: &str) -> [&str; 8] {
    [
        "--judgement",
        judgement,
        "--place",
        "here",
        "--lane",
        "L3",
        "--reason",
        "its own work",
    ]
}

/// Save in the profile of `root` that the Claude session `id` runs on L3's model and effort, so
/// work it keeps on L3 needs no restart.
pub(super) fn runs_on_l3(root: &Path, id: &str) {
    let history = root.join("claude/projects/kept");
    fs::create_dir_all(&history).unwrap();
    let last = json!({"type": "assistant", "sessionId": id, "effort": "high",
        "message": {"model": "claude-opus-5-6", "content": []}});
    fs::write(history.join(format!("{id}.jsonl")), format!("{last}\n")).unwrap();
}

/// What the command `make` builds gives, once the agent it runs for has answered the judgement TJ
/// asks for first, if it asks.
pub(super) fn answered(make: impl Fn() -> Command) -> Output {
    let asked = make().output().unwrap();
    let said = serde_json::from_slice::<Value>(&asked.stdout).unwrap_or_default();
    match said["judgement"].as_str() {
        Some(judgement) => make().args(here(judgement)).output().unwrap(),
        None => asked,
    }
}

/// File the item for [`FILER`] itself.
fn keep(project: &Project) -> Value {
    runs_on_l3(project.root.path(), FILER);
    let asked = json(&file(project, &["--owner", "self"]));
    let judgement = asked["judgement"].as_str().unwrap();
    json(&file(
        project,
        &[&["--owner", "self"][..], &here(judgement)].concat(),
    ))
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
    // Its own row says how to name it.
    let own = error.lines().find(|line| line.contains("Build priority"));
    assert!(own.unwrap().starts_with("self "), "{error}");
    let unknown = "claude:019a0000-0000-7000-8000-0000000000b1";
    let error = failure(&file(&project, &["--owner", unknown]));
    assert!(error.contains("no record of session"), "{error}");
    assert!(error.contains(&owner.to_string()), "{error}");
    assert_eq!(project.calls(POST), 0);
    // Named as its row says, the filer keeps the item and is told nothing.
    let filed = keep(&project);
    assert_eq!(filed["owner"], format!("claude:{FILER}"));
    assert_eq!(filed["told"], json!(null));
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());
    assert_eq!(waiting(&project, filer), 0);
}

#[test]
fn an_item_filed_for_a_running_session_reaches_it_once() {
    let (project, owner) = project();
    let _reaper = Reaper(project.root.path());
    let named = owner.to_string();

    let filed = json(&file(&project, &["--owner", &named]));

    assert_eq!(filed["owner"], named);
    // It runs without a watch, so the filer passes it on.
    let told = filed["told"].as_str().unwrap();
    assert!(told.contains("without `tj watch`"), "{told}");
    // Repeating the request, from a shell too, sends the owner nothing more, and says how it will
    // hear of the item until it has.
    let by_hand = [&FIELDS[..], &["--owner", &named]].concat();
    let by_hand = json(&project.run(&by_hand));
    assert_eq!(by_hand["outcome"], "recorded");
    assert_eq!(by_hand["told"], told);
    // Nor does one that names no owner say it has none.
    assert_eq!(json(&file(&project, &["--owner", "none"]))["owner"], named);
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
    let repeated = json(&file(&project, &["--owner", &named]));
    assert_eq!(repeated["told"], json!(null));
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
    let filed = json(&file(
        &project,
        &["--owner", &named, "--request-id", request],
    ));
    let second = next();

    for waited in [at_start, later] {
        assert!(waited.contains("tj waits for the store"), "{waited}");
        assert!(waited.contains("database is locked"), "{waited}");
    }
    assert!(first.contains("issues/1"), "{first}");
    assert!(second.contains("issues/2"), "{second}");
    assert_eq!(filed["told"], "TJ shows it in the running session");
    watch.kill().unwrap();
    watch.wait().unwrap();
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
    // The answer may have been lost, so a repeat says it too while the message waits.
    let repeated = json(&file(&project, &["--owner", &codex.to_string()]));
    assert_eq!(repeated["told"], told);
    assert_eq!(waiting(&project, codex), 1);
}

#[test]
fn open_items_are_listed_with_their_owner_and_the_unowned_alone_on_request() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    // Filed outside TJ, as with `gh issue create`.
    for number in 7..10 {
        project.seed(number);
    }
    let list = |arguments: &[&str]| {
        let output = project.run(arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let filing = project.calls("GET graphql ");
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
        all.contains("4 open, 3 with no owner on this machine"),
        "{all}"
    );

    // Two issues to a page, each page starting after the last issue read.
    assert_eq!(project.calls("GET graphql ") - filing, 2);

    let unowned = list(&["list", "--unowned"]);
    assert!(
        unowned.contains("#7 ") && unowned.contains("#9 "),
        "{unowned}"
    );
    assert!(!unowned.contains("Review never settles"), "{unowned}");
}

#[test]
fn giving_an_item_to_a_session_takes_it_from_the_one_that_had_it() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    let item = "https://github.com/paper/widget/issues/1";
    let filer = format!("claude:{FILER}");
    let sessions = |arguments: &[&str]| {
        let output = super::tj(project.root.path())
            .arg("sessions")
            .args(arguments)
            .current_dir(project.root.path().join("checkout"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    sessions(&["link", "--session", &filer, "--item", item]);

    let listed = String::from_utf8(project.run(&["list"]).stdout).unwrap();
    assert!(listed.contains(&filer), "{listed}");
    assert!(!listed.contains(OWNER), "{listed}");
    // The project's tracker reads a bare number too.
    let linked = sessions(&["linked", "--item", "#1"]);
    let role = |session: &str| {
        let line = linked.lines().find(|line| line.contains(session)).unwrap();
        line.contains("former-owner")
    };
    assert!(role(OWNER) && !role(FILER), "{linked}");
}

/// `tj sessions link` of the first item, run by the Claude session `caller`, or by a person's own
/// shell.
fn link(project: &Project, caller: Option<&str>, arguments: &[&str]) -> Output {
    if let Some(caller) = caller {
        runs_on_l3(project.root.path(), caller);
    }
    answered(|| {
        let mut command = super::tj(project.root.path());
        command
            .args(["sessions", "link", "--item", ITEM])
            .args(arguments)
            .current_dir(project.root.path());
        if let Some(caller) = caller {
            command
                .env("CLAUDECODE", "1")
                .env("CLAUDE_CODE_SESSION_ID", caller);
        }
        command
    })
}

#[test]
fn a_session_takes_an_open_session_s_item_only_as_the_owner_s_repository_lets_it() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    let item = Reference::parse(ITEM, None).unwrap();
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());
    let state = super::state(project.root.path());
    let owned_by = || Store::open(&state).unwrap().item_owner(&item).unwrap();
    let settings = project.root.path().join("checkout/.tjentic/config.toml");
    let (to_filer, to_owner) = (filer.to_string(), owner.to_string());

    fs::write(&settings, "[gates.items.ownership]\nmode = \"refuse\"\n").unwrap();
    for change in [
        &["--session", &to_filer][..],
        // Another role leaves the item with no owner, free for the next session to take.
        &["--session", &to_owner, "--role", "reviewer"],
    ] {
        let error = failure(&link(&project, Some(FILER), change));
        assert!(error.contains(OWNER), "{error}");
        assert!(error.contains("Fix review faults"), "{error}");
        assert!(error.contains("take another item"), "{error}");
        assert_eq!(owned_by(), Some(owner));
    }
    // A role beside the owner's takes nothing.
    let beside = ["--session", &to_filer, "--role", "reviewer"];
    assert!(link(&project, Some(FILER), &beside).status.success());
    // Its owner may give it away, and a person may move it.
    assert!(
        link(&project, Some(OWNER), &["--session", &to_filer])
            .status
            .success()
    );
    assert_eq!(owned_by(), Some(filer));
    assert!(
        link(&project, None, &["--session", &to_owner])
            .status
            .success()
    );
    assert_eq!(owned_by(), Some(owner));

    for (gates, warned) in [
        ("", true),
        ("[gates.items.ownership]\nmode = \"off\"\n", false),
    ] {
        fs::write(&settings, gates).unwrap();
        let taken = link(&project, Some(FILER), &["--session", &to_filer]);
        let said = String::from_utf8(taken.stderr).unwrap();
        assert!(taken.status.success(), "{said}");
        assert_eq!(said.contains(OWNER), warned, "{said}");
        assert_eq!(owned_by(), Some(filer));
        link(&project, None, &["--session", &to_owner]);
    }
}

#[test]
fn an_owner_whose_gate_can_not_be_read_keeps_its_item() {
    let (project, _) = project();
    let state = super::state(project.root.path());
    let item = Reference::parse(ITEM, None).unwrap();
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());
    let mut store = Store::open(&state).unwrap();
    let checkout = project.root.path().join("checkout");
    fs::write(
        checkout.join(".tjentic/config.toml"),
        "[gates.items.ownership]\nmode = \"block\"\n",
    )
    .unwrap();
    // Its worktree was removed while it stayed open, so its repository can't be told.
    let removed = project.root.path().join("removed");

    for (folder, said) in [(&checkout, "[gates]"), (&removed, "which repository")] {
        let id = uuid::Uuid::new_v4().to_string();
        let owner = running(&state, Client::Claude, &id, folder, "Keys");
        super::link(&mut store, owner, item.clone(), Role::owner());

        let error = failure(&link(
            &project,
            Some(FILER),
            &["--session", &filer.to_string()],
        ));

        assert!(error.contains(&id) && error.contains(said), "{error}");
        assert_eq!(store.item_owner(&item).unwrap(), Some(owner));
    }
}

/// Run the link from a nested Claude with its own process record.
#[test]
#[ignore = "child process of the Claude ownership test"]
fn nested_claude() {
    let Some(root) = std::env::var_os("IT_NESTED_ROOT") else {
        return;
    };
    let root = Path::new(&root);
    let id = std::env::var("IT_NESTED_ID").unwrap();
    let profile = std::env::var_os("CLAUDE_CONFIG_DIR").unwrap();
    let records = Path::new(&profile).join("sessions");
    fs::create_dir_all(&records).unwrap();
    let pid = std::process::id();
    fs::write(
        records.join(format!("{pid}.json")),
        json!({
            "pid": pid, "sessionId": id, "startedAt": Utc::now().timestamp_millis(),
        })
        .to_string(),
    )
    .unwrap();
    let result = super::tj(root)
        .env("CLAUDE_CONFIG_DIR", profile)
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", &id)
        .current_dir(root)
        .args([
            "sessions",
            "link",
            "--item",
            ITEM,
            "--session",
            &format!("claude:{id}"),
        ])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && error.contains(OWNER),
        "{result:?}"
    );
}

#[test]
fn the_conversations_of_one_claude_screen_keep_its_items() {
    // The test process stands in for Claude, and its parent for the tj that started it.
    let project = Project::new(Some(SELECTION));
    let state = super::state(project.root.path());
    let folder = project.root.path().join("checkout");
    let cleared = Handle::new(Client::Claude, OWNER.parse().unwrap());
    launched(
        &state,
        Client::Claude,
        Some(cleared),
        &folder,
        "Fix review faults",
        Ancestor::all()[1].pid,
    );
    json(&file(&project, &["--owner", &cleared.to_string()]));
    fs::write(
        project.root.path().join("checkout/.tjentic/config.toml"),
        "[gates.items.ownership]\nmode = \"refuse\"\n",
    )
    .unwrap();
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    let item = Reference::parse(ITEM, None).unwrap();
    let [after, nested] = [(); 2].map(|()| Handle::new(Client::Claude, uuid::Uuid::new_v4()));
    for session in [after, nested] {
        store
            .register_discovered(session, &project.root.path().join("checkout"), Utc::now())
            .unwrap();
    }
    let records = project.root.path().join("claude/sessions");
    fs::create_dir_all(&records).unwrap();
    let record = |screen: u32| records.join(format!("{screen}.json"));
    let shows = |screen: u32, conversation: Handle| {
        let shown = json!({
            "pid": screen,
            "sessionId": conversation.native_id(),
            "startedAt": Utc::now().timestamp_millis(),
        });
        fs::write(record(screen), shown.to_string()).unwrap();
    };
    let take = |session: Handle| {
        let id = session.native_id().to_string();
        link(&project, Some(&id), &["--session", &session.to_string()])
    };
    let other = Screen(
        super::tj(project.root.path())
            .args(["mcp", "--host", "codex"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );

    // This process stands in for the screen the commands run in. An agent the owner's own shell
    // started, such as a headless Claude, which has no record, isn't another conversation of it.
    let nested_take = |profile: &str| {
        let mut child = Command::new(std::env::current_exe().unwrap());
        super::scratch(&mut child, project.root.path())
            .args(["--exact", "owners::nested_claude", "--ignored"])
            .env("IT_NESTED_ROOT", project.root.path())
            .env("IT_NESTED_ID", nested.native_id().to_string())
            .env("CLAUDE_CONFIG_DIR", project.root.path().join(profile))
            .status()
            .unwrap()
            .success()
    };
    shows(std::process::id(), cleared);
    assert!(nested_take("other-profile"));
    assert_eq!(store.item_owner(&item).unwrap(), Some(cleared));
    assert!(!take(nested).status.success());
    // The owner is open in another screen.
    shows(std::process::id(), after);
    shows(other.0.id(), cleared);
    assert!(!take(after).status.success());
    // The owner was in this one until `/clear`.
    fs::remove_file(record(other.0.id())).unwrap();
    assert!(nested_take("claude"));
    assert_eq!(store.item_owner(&item).unwrap(), Some(cleared));
    assert!(take(after).status.success());
    assert_eq!(store.item_owner(&item).unwrap(), Some(after));
    // Claude's servers go on naming the first conversation, for the one it has open.
    assert!(take(cleared).status.success());
    assert_eq!(store.item_owner(&item).unwrap(), Some(after));
}

#[test]
fn a_session_that_lost_its_id_links_nothing() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    let filer = format!("claude:{FILER}");

    let output = super::tj(project.root.path())
        .args(["sessions", "link", "--item", ITEM, "--session", &filer])
        .current_dir(project.root.path())
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();

    assert!(failure(&output).contains("ID is missing"));
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    let item = Reference::parse(ITEM, None).unwrap();
    assert_eq!(store.item_owner(&item).unwrap(), Some(owner));
}

#[test]
fn a_t3_thread_without_a_client_id_is_not_a_person_moving_an_item() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    let output = super::tj(project.root.path())
        .args([
            "sessions",
            "link",
            "--item",
            ITEM,
            "--session",
            &format!("claude:{FILER}"),
        ])
        .current_dir(project.root.path())
        .env("T3CODE_THREAD_ID", "fork")
        .output()
        .unwrap();
    assert!(failure(&output).contains("ID is missing"));
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    assert_eq!(
        store
            .item_owner(&Reference::parse(ITEM, None).unwrap())
            .unwrap(),
        Some(owner)
    );
}

#[test]
fn a_conversation_continued_in_an_app_outlives_its_old_launch() {
    use tj::domain::session::{ClaimOwner, ClaimPath, EndReason, State};
    let (project, owner) = project();
    let root = project.root.path();
    let mut store = Store::open(&super::state(root)).unwrap();
    let original = store.session(owner).unwrap().unwrap();
    let launch = original.launch().unwrap();
    let path = ClaimPath::new(original.cwd()).unwrap();
    // The launch that `running` records is this process's, so a `tj` it starts is in a terminal
    // inside the app, where the session is asked for the item's lane.
    runs_on_l3(root, OWNER);
    let mut claimant = ClaimOwner {
        session: owner,
        launch: Some(launch),
    };
    store.claim(&claimant, &path, Utc::now()).unwrap();
    claimant.launch = None;
    store
        .end_launch(launch, &EndReason::parse("closed").unwrap(), Utc::now())
        .unwrap();
    for (thread, directory) in [
        ("continued", root),
        ("continued", original.cwd()),
        ("resumed", root),
    ] {
        let linked = answered(|| {
            let mut command = super::tj(root);
            command
                .args(["sessions", "link", "--item", ITEM])
                .args(["--session", &owner.to_string()])
                .current_dir(directory)
                .env("T3CODE_THREAD_ID", thread)
                .env("CLAUDE_CODE_SESSION_ID", OWNER);
            command
        });
        assert!(linked.status.success(), "{linked:?}");
        let session = store.session(owner).unwrap().unwrap();
        assert_eq!(*session.state(), State::Active);
        assert!(session.wrapper().is_none() && session.launch().is_none());
        assert_eq!(session.host().unwrap().id(), Some(thread));
        assert_eq!(session.started_at(), original.started_at());
        assert_eq!(
            session.cwd().canonicalize().unwrap(),
            root.canonicalize().unwrap()
        );
        assert!(session.worktree().is_none());
        assert_eq!(store.claims(&claimant).unwrap().len(), 1);
        assert_eq!(session.title().unwrap().as_str(), "Fix review faults");
        assert_eq!(session.links().len(), 1);
    }
    running(
        &super::state(root),
        Client::Claude,
        OWNER,
        root,
        "Recovered",
    );
    claimant.launch = store.session(owner).unwrap().unwrap().launch();
    assert!(claimant.launch.is_some());
    store.release(&claimant, &path).unwrap();
}

#[cfg(unix)]
#[test]
fn a_codex_screen_that_might_show_any_session_does_not_override_a_settled_thread() {
    use std::os::unix::fs::PermissionsExt as _;
    use tj::domain::session::Host;
    let (project, _) = project();
    let root = project.root.path();
    let bench = Bench::new();
    let _screen = Screen(
        Command::new(&bench.fixture)
            .args(["wait", "019a0000-0000-7000-8000-0000000000ce"])
            .stdin(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let id = uuid::Uuid::new_v4();
    let mut store = Store::open(&super::state(root)).unwrap();
    store
        .register_in_host(
            Handle::new(Client::Codex, id),
            &root.join("checkout"),
            Some(&Host::new("t3", Some("done")).unwrap()),
            Utc::now() + TimeDelta::seconds(5),
        )
        .unwrap();
    let cli = root.join("t3-settled");
    fs::write(
        &cli,
        r#"#!/bin/sh
echo '{"thread":{"threadId":"done","settled":true,"archived":false,"activeRunId":null}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    let offered = project
        .command(&FIELDS)
        .env("T3CODE_CLI_PATH", cli)
        .env("CLAUDE_CODE_SESSION_ID", FILER)
        .output()
        .unwrap();
    let error = failure(&offered);
    assert!(
        error.contains("--owner") && !error.contains(&id.to_string()),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_t3_owner_can_give_its_item_to_a_fork_but_the_fork_cannot_take_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let project = Project::new(Some(SELECTION));
    let root = project.root.path();
    let folder = root.join("checkout");
    let fork = running(&super::state(root), Client::Claude, OWNER, &folder, "Fork");
    let known = Handle::new(Client::Claude, FILER.parse().unwrap());
    Store::open(&super::state(root))
        .unwrap()
        .register_discovered(known, &folder, Utc::now())
        .unwrap();
    runs_on_l3(root, FILER);
    let mut args = FIELDS.to_vec();
    args.extend(["--owner", "self"]);
    json(&answered(|| {
        let mut command = project.command(&args);
        command
            .env("CLAUDE_CODE_SESSION_ID", FILER)
            .env("T3CODE_THREAD_ID", "original");
        command
    }));
    fs::write(
        folder.join(".tjentic/config.toml"),
        "[gates.items.ownership]\nmode = \"refuse\"\n",
    )
    .unwrap();
    let original = Handle::new(Client::Claude, FILER.parse().unwrap());
    let item = Reference::parse(ITEM, None).unwrap();
    let mut store = Store::open(&super::state(root)).unwrap();
    let cli = root.join("t3");
    fs::write(
        &cli,
        r#"#!/bin/sh
[ "$1 $2 $3" = "thread show original" ] || exit 1
printf '%s' "$THREAD_RESPONSE"
"#,
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    let take = |response: &str| {
        super::tj(root)
            .args(["sessions", "link", "--item", ITEM])
            .args(["--session", &fork.to_string()])
            .current_dir(root)
            .env("T3CODE_CLI_PATH", &cli)
            .env("THREAD_RESPONSE", response)
            .env("T3CODE_THREAD_ID", "fork")
            .env("CLAUDE_CODE_SESSION_ID", OWNER)
            .output()
            .unwrap()
    };
    let review = link(
        &project,
        Some(OWNER),
        &["--session", &fork.to_string(), "--role", "reviewer"],
    );
    assert!(review.status.success(), "{review:?}");
    let linked = store.linked(&item).unwrap();
    assert_eq!(linked.len(), 2);
    assert!(linked.iter().any(|session| {
        session.id() == fork
            && session
                .links()
                .iter()
                .any(|link| link.item() == &item && link.role().as_str() == "reviewer")
    }));
    assert_eq!(store.item_owner(&item).unwrap(), Some(original));
    for response in [
        r#"{"thread":{"threadId":"original","settled":true,"archived":false,"activeRunId":"run"}}"#,
        r#"{"thread":{"threadId":"original","settled":false,"archived":false,"activeRunId":null}}"#,
        r#"{"thread":{"threadId":"different","settled":true,"archived":false,"activeRunId":null}}"#,
        r#"{"thread":{"threadId":"original","settled":true,"archived":false}}"#,
        "unavailable",
    ] {
        assert!(failure(&take(response)).contains(FILER));
        assert_eq!(store.item_owner(&item).unwrap(), Some(original));
    }
    assert!(
        link(&project, Some(FILER), &["--session", &fork.to_string()])
            .status
            .success()
    );
    assert_eq!(store.item_owner(&item).unwrap(), Some(fork));
    assert!(
        link(&project, Some(OWNER), &["--session", &original.to_string()])
            .status
            .success()
    );
    // The fork linked itself after it was already known. Its thread is now recorded,
    // while the owner it gave the item back to still has its original thread.
    for (handle, thread) in [(fork, "fork"), (original, "original")] {
        let session = store.session(handle).unwrap().unwrap();
        assert_eq!(session.host().unwrap().id(), Some(thread));
    }
    let settled =
        r#"{"thread":{"threadId":"original","settled":true,"archived":false,"activeRunId":null}}"#;
    // A terminal can use the installed launcher even without the app's environment.
    let home = root.join("home");
    let launcher = home.join(".t3/bin/t3");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::copy(&cli, launcher).unwrap();
    let outside = answered(|| {
        let mut command = super::tj(root);
        command
            .args(["sessions", "link", "--item", ITEM])
            .args(["--session", &fork.to_string()])
            .current_dir(root)
            .env("HOME", &home)
            .env("THREAD_RESPONSE", settled)
            .env("CLAUDE_CODE_SESSION_ID", OWNER);
        command
    });
    assert!(outside.status.success(), "{outside:?}");
    assert_eq!(store.item_owner(&item).unwrap(), Some(fork));
}

#[test]
fn a_closed_session_s_item_is_free_to_take() {
    let (project, _) = project();
    let folder = project.root.path().join("checkout");
    fs::write(
        folder.join(".tjentic/config.toml"),
        "[gates.items.ownership]\nmode = \"refuse\"\n",
    )
    .unwrap();
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    let closed = Handle::new(Client::Claude, uuid::Uuid::new_v4());
    let item = Reference::parse(ITEM, None).unwrap();
    store
        .register_discovered(closed, &folder, Utc::now())
        .unwrap();
    super::link(&mut store, closed, item.clone(), Role::owner());
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());

    let taken = link(&project, Some(FILER), &["--session", &filer.to_string()]);

    assert!(taken.status.success());
    assert_eq!(store.item_owner(&item).unwrap(), Some(filer));
}

#[test]
fn an_item_that_could_not_be_finished_still_reaches_its_owner() {
    let (project, owner) = project();
    project.seed(7);
    project.once("link", "fail");
    let filing = ["--owner", &owner.to_string(), "--parent", "#7"];

    let error = failure(&file(&project, &filing));

    assert!(error.contains("widget:8"), "{error}");
    assert!(error.contains(&format!("{owner} has the item")), "{error}");
    assert_eq!(waiting(&project, owner), 1);
    assert_eq!(json(&file(&project, &filing))["owner"], owner.to_string());
    assert_eq!(waiting(&project, owner), 1);
}

#[test]
fn a_new_codex_session_is_listed_as_running_though_it_has_no_name_yet() {
    let (project, _) = project();
    let state = super::state(project.root.path());
    let folder = project.root.path().join("checkout");
    launched(
        &state,
        Client::Codex,
        None,
        &folder,
        "Merge five",
        std::process::id(),
    );

    let error = failure(&file(&project, &[]));

    let row = |text: &str| {
        let line = text.lines().find(|line| line.contains("Merge five"));
        line.unwrap().to_owned()
    };
    assert!(row(&error).contains("a new Codex session"), "{error}");
    // The test stands in for its `tj`, so what it runs as a Codex thread is that session.
    let own = project
        .command(&FIELDS)
        .env("CODEX_THREAD_ID", sessions::CODEX)
        .output()
        .unwrap();
    let error = failure(&own);
    // It may be that session, or a subagent of it, which would own the item only for a moment.
    assert!(row(&error).contains("session this runs in"), "{error}");
    let own = error.lines().find(|line| line.starts_with("self "));
    assert!(own.unwrap().contains("running"), "{error}");
}

/// A process ended with the test.
struct Screen(Child);

impl Drop for Screen {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_codex_session_is_offered_only_while_a_codex_outside_tj_may_have_it_open() {
    // No other test's stand-in for Codex names either.
    const ENDED: &str = "019a0000-0000-7000-8000-0000000000c7";
    const THREAD: &str = "019a0000-0000-7000-8000-0000000000c8";
    let (project, _) = project();
    let folder = project.root.path().join("checkout");
    let bench = Bench::new();
    let screen = |arguments: &[&str]| {
        let child = Command::new(&bench.fixture)
            .arg("wait")
            .args(arguments)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        Screen(child)
    };
    let row = |thread: &str| {
        let error = failure(&file(&project, &[]));
        let line = error.lines().find(|line| line.contains(thread));
        line.map(str::to_owned)
    };
    // A screen that opened another session first, in another folder.
    let _screen = screen(&["019a0000-0000-7000-8000-0000000000c9"]);
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    // No Codex that runs now ran when the first was recorded, and that screen did for the second.
    for (thread, recorded) in [
        (ENDED, DateTime::from_timestamp(1_000_000_000, 0).unwrap()),
        (THREAD, Utc::now() + TimeDelta::seconds(5)),
    ] {
        store
            .register_discovered(
                Handle::new(Client::Codex, thread.parse().unwrap()),
                &folder,
                recorded,
            )
            .unwrap();
    }

    assert_eq!(row(ENDED), None);
    assert!(row(THREAD).unwrap().contains("unknown"));
    let _named = screen(&[ENDED]);
    assert!(row(ENDED).unwrap().contains("outside TJ"));
    let owner = format!("codex:{ENDED}");
    let filed = json(&file(&project, &["--owner", &owner]));
    let told = filed["told"].as_str().unwrap();
    assert!(told.contains("tell the user now"), "{told}");
    let listed = String::from_utf8(project.run(&["list"]).stdout).unwrap();
    assert!(listed.contains("outside TJ"), "{listed}");
    // The session that asks runs, whatever else TJ can see of it.
    let listed = project
        .command(&["list"])
        .env("CODEX_THREAD_ID", ENDED)
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains("running"), "{listed}");
}

#[test]
fn a_session_that_lost_an_item_while_it_was_being_told_is_not_told_later() {
    let (project, owner) = project();
    let _reaper = Reaper(project.root.path());
    file(&project, &["--owner", &owner.to_string()]);
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    let message = store.pending_messages(owner).unwrap().remove(0);
    let not_started = || Err::<Receipt, _>(Failure::Unsubmitted(std::io::Error::other("no")));

    assert!(store.claim_message(&message).unwrap());
    store.finish_message(&message, &not_started()).unwrap();
    // It still owns the item.
    assert_eq!(waiting(&project, owner), 1);

    assert!(store.claim_message(&message).unwrap());
    let item = Reference::parse("https://github.com/paper/widget/issues/1", None).unwrap();
    let other = Handle::new(Client::Claude, FILER.parse().unwrap());
    super::link(&mut store, other, item, Role::owner());
    store.finish_message(&message, &not_started()).unwrap();

    assert_eq!(waiting(&project, owner), 0);
}

#[test]
fn an_item_that_lost_its_owner_goes_to_another_session_by_filing_it_again() {
    let (project, owner) = project();
    let _reaper = Reaper(project.root.path());
    let filer = Handle::new(Client::Claude, FILER.parse().unwrap());
    let give = |session: Handle| {
        let named = session.to_string();
        json(&project.run(&[&FIELDS[..], &["--owner", &named]].concat()))
    };
    let review = |session: Handle| {
        let unlinked = super::tj(project.root.path())
            .args(["sessions", "link", "--role", "reviewer", "--session"])
            .args([&session.to_string(), "--item"])
            .arg("https://github.com/paper/widget/issues/1")
            .output()
            .unwrap();
        assert!(unlinked.status.success());
    };
    let first = give(owner);

    review(owner);
    // It isn't told of an item it no longer owns.
    assert_eq!(waiting(&project, owner), 0);
    let again = give(filer);

    assert_eq!(again["request"], first["request"]);
    assert_eq!(again["owner"], filer.to_string());
    assert_eq!(waiting(&project, filer), 1);
    assert_eq!(project.calls(POST), 1);
    // One that had it, heard of it and lost it is told when it has it again.
    let watched = super::tj(project.root.path())
        .args(["watch", "--once"])
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", FILER)
        .output()
        .unwrap();
    assert!(watched.status.success());
    assert_eq!(waiting(&project, filer), 0);
    review(filer);
    assert!(give(filer)["told"].is_string());
    assert_eq!(waiting(&project, filer), 1);
}

#[test]
fn sessions_of_another_bare_repository_are_not_offered() {
    let (project, _) = project();
    let root = project.root.path();
    let git = |arguments: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(arguments)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    };
    let state = super::state(root);
    let mut sessions = Vec::new();
    for (name, session) in [
        ("here", "019a0000-0000-7000-8000-0000000000e1"),
        ("there", "019a0000-0000-7000-8000-0000000000e2"),
    ] {
        let (seed, bare, tree) = (
            format!("{name}-seed"),
            format!("{name}.git"),
            format!("{name}-tree"),
        );
        git(&["init", "-q", "-b", "main", &seed]);
        for file in ["tracker.toml", "config.toml"] {
            let folder = root.join(&seed).join(".tjentic");
            fs::create_dir_all(&folder).unwrap();
            fs::copy(root.join("checkout/.tjentic").join(file), folder.join(file)).unwrap();
        }
        git(&["-C", &seed, "add", "."]);
        git(&["-C", &seed, "commit", "-q", "-m", "start"]);
        git(&["clone", "-q", "--bare", &seed, &bare]);
        git(&[
            "-C",
            &bare,
            "worktree",
            "add",
            "-q",
            "-b",
            "work",
            &format!("../{tree}"),
        ]);
        running(&state, Client::Claude, session, &root.join(&tree), name);
        sessions.push(session);
    }

    let refused = project
        .command(&FIELDS)
        .current_dir(root.join("here-tree"))
        .output()
        .unwrap();

    let error = failure(&refused);
    assert!(error.contains(sessions[0]), "{error}");
    assert!(!error.contains(sessions[1]), "{error}");
}

#[test]
fn a_session_is_not_told_of_an_item_that_its_pull_request_already_finished() {
    let (project, owner) = project();
    json(&file(&project, &["--owner", &owner.to_string()]));
    assert_eq!(waiting(&project, owner), 1);
    let root = project.root.path().join("finished");
    fs::create_dir(&root).unwrap();
    let mut store = Store::open(&super::state(project.root.path())).unwrap();
    let item = store.items().unwrap().remove(0).item;
    let issue = format!(
        "https://github.com/paper/widget/issues/{}",
        item.native_id().as_str()
    );
    let waiter = waits::owner(Client::Claude, &root, OWNER);
    let mut wait =
        waits::register(&mut store, &root, &waiter, &issue, super::PR, super::SHA).unwrap();

    wait.observe(&waits::links(waits::merged(), super::SHA))
        .unwrap();
    store.save(&mut wait).unwrap();

    assert_eq!(store.item_owner(&item).unwrap(), None);
    assert_eq!(waiting(&project, owner), 0);
}

#[test]
fn a_codex_session_is_told_of_an_item_in_its_first_prompt_when_next_opened() {
    let bench = Bench::new();
    let work = bench.path("work");
    fs::create_dir(&work).unwrap();
    bench.thread(sessions::CODEX, &work, "Fix the parser", 1_800_000_000);
    let codex = Handle::new(Client::Codex, sessions::CODEX.parse().unwrap());
    let created = Created::new(
        Reference::parse("https://github.com/paper/widget/issues/8", None).unwrap(),
        None,
    );
    let title = tj::domain::item::Title::parse("Review never settles").unwrap();
    let assignment = Assignment::filed(
        TypedUuid::new_v4(),
        &created,
        &title,
        codex,
        None,
        Some(Utc::now()),
    );
    let mut store = bench.store();
    store.register_discovered(codex, &work, Utc::now()).unwrap();
    store.assign(&assignment, Utc::now()).unwrap();

    let opened = bench.resume(sessions::CODEX);

    assert!(
        opened.status.success(),
        "{}",
        String::from_utf8_lossy(&opened.stderr)
    );
    let arguments = fs::read_to_string(bench.path("codex-args")).unwrap();
    assert!(arguments.contains("Review never settles"), "{arguments}");
    assert!(store.pending_messages(codex).unwrap().is_empty());
    assert_eq!(
        bench.count("SELECT count(*) FROM receipts WHERE state='delivered'"),
        1
    );
}

#[test]
fn an_address_is_read_by_every_tracker_the_project_lists_and_any_other_is_kept() {
    // No default, and the server is one of two.
    let trackers = format!(
        "{SELECTION}\n[trackers.boards]\nprovider = \"azure-devops\"\n\
         organization = \"contoso\"\nproject = \"Web App\"\n\
         url = \"http://tfs.example/contoso\"\ncreate = \"allow\"\n\n\
         [trackers.boards.types]\nBug = \"Bug\"\n"
    );
    let project = Project::new(Some(&trackers));
    let root = project.root.path();
    let folder = root.join("checkout");
    let owner = running(&super::state(root), Client::Claude, OWNER, &folder, "Keys");
    let link = |item: &str| {
        super::tj(root)
            .args(["sessions", "link", "--session", &owner.to_string()])
            .args(["--item", item])
            .current_dir(&folder)
            .output()
            .unwrap()
    };
    let linked = |item: &str| {
        let output = link(item);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{error}");
        String::from_utf8(output.stdout).unwrap()
    };

    let said = linked("http://tfs.example/contoso/Web%20App/_workitems/edit/42");
    assert!(said.contains("azure-devops:"), "{said}");
    let said = linked("https://tracker.example/browse/APP-12");
    assert!(said.contains("url:https:"), "{said}");
    let error = failure(&link("42"));
    assert!(error.contains("give the item's address"), "{error}");
}
