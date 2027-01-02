//! Work items a session would own: creating or linking one asks first who does its work, and an
//! item another session gives is judged before it starts.

use std::{fs, process::Command, thread, time::Duration};

use chrono::Utc;
use diesel::{RunQueryDsl as _, connection::SimpleConnection as _, dsl, sql_types::Text};
use serde_json::{Value, json};
use tj::{
    domain::{
        client::Client,
        session::{Handle, Host, Wrapper},
    },
    processes::Table,
    sqlite::Store,
};
use uuid::Uuid;

use super::{
    super::{
        PR, Reaper,
        claude::{EXIT, Rig, after, eventually, git, in_kitty},
        forks::{open, saved},
        github::SELECTION,
        read_only,
        restarts::Open,
        sql, stand_in, state, store_file,
        subagents::{ASKS, worker, working},
    },
    agent, agent_command, configure, said, session, stderr, tabs,
};

const CREATE: [&str; 17] = [
    "item",
    "create",
    "--title",
    "Fix the login",
    "--type",
    "Bug",
    "--priority",
    "P2",
    "--affects",
    "review",
    "--needs",
    "none",
    "--problem",
    "It fails",
    "--done-when",
    "It signs in",
    "--owner",
];
const ITEM: &str = "github:github.com/paper/widget:1";

/// Waits for the pull request of [`ISSUE`].
const WAITS: &str =
    r#""$TJ" register --item widget --issue https://github.com/paper/widget/issues/1"#;

/// The item [`CREATE`] describes, filed for `owner`.
fn create(owner: &str) -> Vec<&str> {
    [&CREATE[..], &[owner]].concat()
}

/// A project with a tracker, which the stand-in GitHub CLI answers for.
fn rig() -> Rig {
    let rig = Rig::new();
    stand_in("gh", &rig.path("bin/gh"));
    configure(&rig.project, "parts = [\"review\"]\n");
    fs::write(rig.project.join(".tjentic/tracker.toml"), SELECTION).unwrap();
    git(&rig.project, &["branch", "--quiet", "-f", "main"]);
    rig
}

/// How many items the stand-in GitHub was asked to create.
fn created(rig: &Rig) -> usize {
    let calls = fs::read_to_string(rig.path("bin/calls")).unwrap_or_default();
    let post = "POST repos/paper/widget/issues ";
    calls.lines().filter(|call| call.starts_with(post)).count()
}

/// The session that owns the item.
fn owner(rig: &Rig) -> Option<String> {
    owner_of(rig, ITEM)
}

/// The session that owns `item`.
fn owner_of(rig: &Rig, item: &str) -> Option<String> {
    let item = tj::domain::tracker::Reference::parse(item, None).unwrap();
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let owner = store.item_owner(&item).unwrap();
    owner.map(|owner| owner.to_string())
}

/// `arguments` with an answer to `judgement`.
fn answering<'a>(arguments: &[&'a str], judgement: &'a str, answer: &[&'a str]) -> Vec<&'a str> {
    let judged = ["--judgement", judgement, "--reason", "r"];
    [arguments, &judged, answer].concat()
}

#[test]
fn an_item_a_session_files_for_itself_is_judged_then_created_once() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let own = saved(&rig, &rig.project);
    let markers = session(&own);
    let create = create("self");

    let asked = said(&rig.tj_in_kitty(&markers, &create));

    let judgement = asked["judgement"].as_str().unwrap();
    assert!(asked["skill"].as_str().unwrap().contains("L6 for clerical"));
    assert_eq!((created(&rig), owner(&rig)), (0, None));

    let here = ["--place", "here", "--lane", "L3"];
    let mut renamed = create.clone();
    renamed[3] = "Fix the logout";
    let link = [
        "sessions",
        "link",
        "--item",
        "#1",
        "--session",
        &format!("claude:{own}"),
    ];
    for (arguments, answer, why) in [
        (
            &create[..],
            &["--place", "agents:l6"][..],
            "only part of an item",
        ),
        (&renamed, &here, "repeat that call"),
        (&link, &here, "`create_item` asked"),
    ] {
        let refused = rig.tj_in_kitty(&markers, &answering(arguments, judgement, answer));
        assert!(!refused.status.success(), "{why}");
        assert!(stderr(&refused).contains(why), "{}", stderr(&refused));
    }
    assert_eq!((created(&rig), owner(&rig)), (0, None));

    for outcome in ["created", "recorded"] {
        let filed = said(&rig.tj_in_kitty(&markers, &answering(&create, judgement, &here)));
        assert_eq!(filed["outcome"], outcome);
        assert_eq!(filed["owner"], format!("claude:{own}"));
        assert_eq!(
            filed["next"],
            "Go on: this conversation is already on L3 · Opus, high · r"
        );
    }
    // It has the item, so there is nothing left to judge.
    let again = said(&rig.tj_in_kitty(&markers, &create));
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(created(&rig), 1);
}

#[test]
fn an_item_judged_for_a_tab_is_created_or_linked_for_that_tab_s_session() {
    for linked in [false, true] {
        let rig = rig();
        let _reaper = Reaper(rig.root.path());
        let sender = saved(&rig, &rig.project);
        let markers = session(&sender);
        let named = format!("claude:{sender}");
        let call = if linked {
            said(&rig.tj_in_kitty(&[], &create("none")));
            vec!["sessions", "link", "--item", "#1", "--session", &named]
        } else {
            create("self")
        };
        let asked = said(&rig.tj_in_kitty(&markers, &call));
        let judgement = asked["judgement"].as_str().unwrap();
        assert_eq!(tabs(&rig), 0);
        let tab = [
            "--place",
            "tab",
            "--lane",
            "L6",
            "--tab-title",
            "Login fix",
            "--fork",
        ];

        let output = rig.tj_in_kitty(&markers, &answering(&call, judgement, &tab));

        assert!(output.status.success(), "{}", stderr(&output));
        let told = String::from_utf8(output.stdout).unwrap();
        assert!(
            told.contains("on L6 · Sonnet, low, as a copy of this conversation."),
            "{told}"
        );
        assert_eq!((created(&rig), owner(&rig)), (1, None), "{told}");

        let recipient = open(&rig, "");

        assert_eq!(after(&rig.arguments(), "--resume"), sender);
        assert_eq!(owner(&rig), Some(format!("claude:{recipient}")));
        // The answer given again finds it done.
        let again = rig.tj_in_kitty(&markers, &answering(&call, judgement, &tab));
        assert!(again.status.success(), "{}", stderr(&again));
        assert_eq!(created(&rig), 1);
        assert_eq!(owner(&rig), Some(format!("claude:{recipient}")));
    }
}

#[test]
fn a_session_that_links_an_item_to_itself_judges_it_first() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let own = saved(&rig, &rig.project);
    let markers = session(&own);
    let named = format!("claude:{own}");
    said(&rig.tj_in_kitty(&[], &create("none")));
    let link = ["sessions", "link", "--item", "#1", "--session", &named];

    let asked = said(&rig.tj_in_kitty(&markers, &link));

    assert_eq!(owner(&rig), None);
    let judgement = asked["judgement"].as_str().unwrap();
    let here = ["--place", "here", "--lane", "L3"];
    let output = rig.tj_in_kitty(&markers, &answering(&link, judgement, &here));
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "linked {named} to {ITEM} as owner\n\
             Go on: this conversation is already on L3 · Opus, high · r\n"
        )
    );
    assert_eq!(owner(&rig), Some(named));
}

#[test]
fn an_app_s_chat_judges_the_lane_of_an_item_it_is_given() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let named = format!("claude:{}", saved(&rig, &rig.project));
    let chat = Handle::parse(&named).unwrap();
    let host = Host::new("t3", Some("chat")).unwrap();
    let store = || Store::open(&state(rig.root.path())).unwrap();
    store()
        .register_in_host(chat, &rig.project, Some(&host), Utc::now())
        .unwrap();

    let given = said(&rig.tj_in_kitty(&[], &create(&named)));

    assert_eq!(given["owner"], named);
    let told = store().pending_messages(chat).unwrap();
    let [told] = &told[..] else {
        panic!("{told:?}");
    };
    let told = told.body().as_str();
    assert!(told.contains("call `lane` with the judgement"), "{told}");
}

/// A script that records, as Claude does, that the client `process` has the conversation `id` open.
fn opens(process: &str, id: &str) -> String {
    format!(
        r#"
        mkdir -p "$CLAUDE_CONFIG_DIR/sessions"
        printf '{{"pid":%s,"sessionId":"%s","startedAt":32503680000000}}' "{process}" "{id}" > "$out/record"
        mv "$out/record" "$CLAUDE_CONFIG_DIR/sessions/{process}.json"
        "#
    )
}

/// A script after which the tab's client has the conversation `id` open, as after `/clear`.
fn clear(id: &str) -> String {
    opens("$CLIENT", id)
}

/// An item given to the conversation a tab opened with, or to one it had open since when `later`,
/// is judged by the one it has open after another `/clear`.
fn given_and_judged_after_clear(later: bool) {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let (between, now) = (saved(&rig, &rig.project), saved(&rig, &rig.project));
    let filed = CREATE.map(|word| format!("'{word}'")).join(" ");
    let given = if later {
        // The user links it by hand, so TJ knows the conversation.
        format!(
            r#"{clear}
            to="claude:{between}"
            env -u CLAUDECODE -u CLAUDE_CODE_SESSION_ID "$TJ" sessions link --item '#9' --session "$to" > "$out/linked"
            "#,
            clear = clear(&between)
        )
    } else {
        r#"to="claude:$CLAUDE_CODE_SESSION_ID""#.to_owned()
    };
    let script = format!(
        r#"
        {given}
        env -u CLAUDECODE -u CLAUDE_CODE_SESSION_ID "$TJ" {filed} "$to" > "$out/filed"
        "$TJ" watch --once > "$out/watched"
        # Taking an item over asks no gate, so one this build doesn't know doesn't stop it.
        printf '[gates.reviews.stale]\nmode = "refuse"\n' >> .tjentic/config.toml
        git -c user.name=test -c user.email=test@example.invalid \
            commit --quiet --all -m 'Add a gate' || exit
        git branch --quiet -f main
        {clear}
        judgement="$(sed 's/.*with the judgement \([^,]*\),.*/\1/' "$out/watched")"
        "$TJ" lane --judgement "$judgement" --place here --lane L3 --reason early
        "$TJ" lane --judgement "$judgement" > "$out/shown"
        "$TJ" lane --judgement "$judgement" --place tab --lane L3 --reason r --tab-title 'Login fix'
        "$TJ" lane --judgement "$judgement" --place here --lane L3 --reason r
        "#,
        clear = clear(&now),
    );

    let told = agent(&rig, &rig.project, &script);

    assert!(told.contains("read what to judge it by first"), "{told}");
    let shown: Value =
        serde_json::from_str(&fs::read_to_string(rig.path("shown")).unwrap()).unwrap();
    assert!(shown["skill"].as_str().unwrap().contains("L6 for clerical"));
    assert!(shown["next"].as_str().unwrap().contains(ITEM), "{shown}");
    assert!(told.contains("this session owns the item"), "{told}");
    assert!(
        told.contains("Go on: this conversation is already on L3 · Opus, high · r"),
        "{told}"
    );
    assert_eq!(owner(&rig), Some(format!("claude:{now}")));
}

#[test]
fn an_item_another_session_gives_is_judged_by_the_conversation_its_tab_has_open() {
    for later in [false, true] {
        given_and_judged_after_clear(later);
    }
}

#[test]
fn a_tab_that_could_not_be_offered_is_refused_before_the_answer_counts() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let (own, other) = (saved(&rig, &rig.project), saved(&rig, &rig.project));
    let markers = session(&own);
    let another = format!("claude:{other}");
    let link = ["sessions", "link", "--item", "#1", "--session", &another];
    assert!(rig.tj_in_kitty(&[], &link).status.success());
    let asked = said(&rig.tj_in_kitty(&markers, &["lane", "#1"]));
    let judgement = asked["judgement"].as_str().unwrap();
    let answers = |answer: &[&str]| {
        let answer = answering(&["lane"], judgement, answer);
        rig.tj_in_kitty(&markers, &answer)
    };

    let tab = ["--place", "tab", "--lane", "L6", "--tab-title", "Login fix"];
    let refused = answers(&tab);

    assert!(stderr(&refused).contains(&other), "{}", stderr(&refused));
    let here = answers(&["--place", "here", "--lane", "L3"]);
    assert!(here.status.success(), "{}", stderr(&here));
}

#[test]
fn a_subagent_is_offered_and_given_no_item() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let asker = Open::with_subagent(&rig, ASKS, &working());
    worker(&rig);
    let arguments = fs::read_to_string(rig.path("subagent-args")).unwrap();
    let arguments: Vec<String> = arguments.lines().map(str::to_owned).collect();
    let subagent = after(&arguments, "--session-id");

    let unowned = rig.tj_in_kitty(&[], &CREATE[..CREATE.len() - 1]);
    let given = rig.tj_in_kitty(&[], &create(&format!("claude:{subagent}")));

    let listed = stderr(&unowned);
    assert!(listed.contains(&asker.id), "{listed}");
    assert!(!listed.contains(subagent), "{listed}");
    assert!(
        stderr(&given).contains("is a subagent"),
        "{}",
        stderr(&given)
    );
    assert_eq!(created(&rig), 0);
    fs::write(rig.path("go"), "").unwrap();
    asker.end();
}

#[test]
fn a_judgement_of_a_given_item_is_only_its_owner_s() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let opened = rig.claude(&rig.project, None);
    assert_eq!(opened.status.code(), Some(EXIT), "{}", stderr(&opened));
    let owner = after(&rig.arguments(), "--session-id").to_owned();
    let other = saved(&rig, &rig.project);
    let handle = Handle::new(Client::Claude, owner.parse().unwrap());
    let recorded = format!("claude:{owner}");
    said(&rig.tj_in_kitty(&session(&other), &create(&recorded)));
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let message = store.pending_messages(handle).unwrap().remove(0);
    let (_, rest) = message
        .body()
        .as_str()
        .split_once("with the judgement ")
        .unwrap();
    let judgement: Uuid = rest.split(',').next().unwrap().parse().unwrap();
    let read = ["lane", "--judgement", &judgement.to_string()];

    let refused = rig.tj_in_kitty(&session(&other), &read);

    assert!(
        stderr(&refused).contains("another session asked"),
        "{}",
        stderr(&refused)
    );
    let shown = said(&rig.tj_in_kitty(&session(&owner), &read));
    assert_eq!(shown["judgement"], judgement.to_string());
    // The user gave the item to another session meanwhile.
    let given = format!("claude:{other}");
    let link = ["sessions", "link", "--item", "#1", "--session", &given];
    assert!(rig.tj_in_kitty(&[], &link).status.success());
    let lost = rig.tj_in_kitty(&session(&owner), &read);
    assert!(stderr(&lost).contains("doesn't own"), "{}", stderr(&lost));
}

#[test]
fn a_tab_hears_what_waits_for_each_conversation_it_has_had_open() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let now = saved(&rig, &rig.project);
    let script = format!(
        r#"
        "$TJ" watch > "$out/watched" & watch=$!
        until [ -e "$out/told" ]; do sleep 0.1; [ -e "$out/cleared" ] || {{ {clear} : > "$out/cleared"; }}; done
        kill $watch
        "#,
        clear = clear(&now),
    );
    let mut command = agent_command(&rig, &rig.project, &script);
    in_kitty(&mut command);
    let mut running = command.spawn().unwrap();
    eventually("the tab never cleared", || rig.path("cleared").exists());
    let first = after(&rig.arguments(), "--session-id").to_owned();

    for (title, conversation) in [("For the first", &first), ("For the next", &now)] {
        let handle = format!("claude:{conversation}");
        // The user links it by hand, so TJ knows the conversation.
        let link = ["sessions", "link", "--item", "#9", "--session", &handle];
        assert!(rig.tj_in_kitty(&[], &link).status.success());
        let mut filed = create(&handle);
        filed[3] = title;
        said(&rig.tj_in_kitty(&[], &filed));
        eventually(title, || {
            fs::read_to_string(rig.path("watched")).is_ok_and(|told| told.contains(title))
        });
    }
    fs::write(rig.path("told"), "").unwrap();
    running.wait().unwrap();
}

#[test]
fn a_tab_leaves_what_waits_for_a_conversation_to_the_client_that_has_it_or_had_it_since() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let now = saved(&rig, &rig.project);
    let script = format!(
        r#"
        "$TJ" watch > "$out/watched" & watch=$!
        {clear}
        until [ -e "$out/told" ]; do sleep 0.1; done
        kill $watch
        "#,
        clear = clear(&now),
    );
    // Claudes that TJ didn't start show it too at first, so the tab can't tell that it is its own.
    let mut elsewhere = Command::new("sleep").arg("120").spawn().unwrap();
    let shows = |conversation: &str| {
        let started = 32_503_680_000_000_u64;
        json!({"pid": elsewhere.id(), "sessionId": conversation, "startedAt": started}).to_string()
    };
    let others: Vec<_> = (0..40)
        .map(|n| rig.path(&format!("claude/sessions/other-{n}.json")))
        .collect();
    fs::create_dir_all(rig.path("claude/sessions")).unwrap();
    for other in &others {
        fs::write(other, shows(&now)).unwrap();
    }
    let mut command = agent_command(&rig, &rig.project, &script);
    in_kitty(&mut command);
    let mut running = command.spawn().unwrap();
    let watched = || fs::read_to_string(rig.path("watched")).unwrap_or_default();
    let own_record = || {
        let mut records = fs::read_dir(rig.path("claude/sessions")).unwrap();
        records
            .find_map(|record| Some(record.unwrap().path()).filter(|path| !others.contains(path)))
    };
    eventually("the tab never cleared", || own_record().is_some());
    let own_record = own_record().unwrap();
    let first = after(&rig.arguments(), "--session-id").to_owned();
    known(&rig, "#9", &format!("claude:{now}"));
    let files = |conversation: &str, title: &str| {
        let handle = format!("claude:{conversation}");
        let mut filed = create(&handle);
        filed[3] = title;
        said(&rig.tj_in_kitty(&[], &filed)).to_string()
    };
    let hears = |conversation: &str, title: &str| {
        let told = files(conversation, title);
        eventually(title, || watched().contains(title));
        told
    };
    let leaves = |title: &str| {
        thread::sleep(Duration::from_secs(3));
        let told = files(&first, title);
        assert!(!told.contains("TJ shows it"), "{title}: {told}");
        thread::sleep(Duration::from_secs(3));
        assert!(!watched().contains(title), "{title}: {}", watched());
    };
    hears(&first, "Left by the clear");
    // Its watch runs by now, and the reply says so.
    let served = "TJ shows it in the running session";
    let told = hears(&first, "Left by it too");
    assert!(told.contains(served), "{told}");
    hears(&now, "For the one it can't tell is its own");
    for other in &others {
        fs::remove_file(other).unwrap();
    }

    // A Claude that TJ didn't start opens the one before, then closes.
    fs::write(&others[0], shows(&first)).unwrap();
    leaves("While it is open elsewhere");
    // As while its own Claude writes its record.
    let own = fs::read(&own_record).unwrap();
    fs::write(&own_record, "{").unwrap();
    thread::sleep(Duration::from_secs(3));
    assert!(!watched().contains("While it is open elsewhere"));
    fs::write(&own_record, own).unwrap();
    elsewhere.kill().unwrap();
    elsewhere.wait().unwrap();
    eventually("nobody else has it now", || {
        watched().contains("While it is open elsewhere")
    });

    // Another tab had it, and went on to a conversation of its own.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    let tab = Wrapper::running(other.id(), &Table).unwrap().unwrap();
    let conversation = Handle::new(Client::Claude, first.parse().unwrap());
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    store
        .note_caller(tab, conversation, chrono::Utc::now())
        .unwrap();
    leaves("After another tab had it");
    let told = hears(&now, "For the one open now");
    assert!(told.contains(served), "{told}");

    // The other tab has the one open now for a while too, and then this tab is cleared again.
    let conversation = Handle::new(Client::Claude, now.parse().unwrap());
    store
        .note_caller(tab, conversation, chrono::Utc::now())
        .unwrap();
    let own = fs::read_to_string(&own_record).unwrap();
    let next = "019a0000-0000-7000-8000-0000000000aa";
    fs::write(&own_record, own.replace(&now, next)).unwrap();
    hears(&now, "Shown until it was cleared again");
    // Back in the one before, which is the last it had then, as `/resume` does.
    let own = fs::read_to_string(&own_record).unwrap();
    fs::write(&own_record, own.replace(next, &now)).unwrap();
    let this = Wrapper::running(running.id(), &Table).unwrap().unwrap();
    eventually("the one it came back to isn't its last", || {
        store.had(this).unwrap().last() == Some(&conversation)
    });

    other.kill().unwrap();
    other.wait().unwrap();
    fs::write(rig.path("told"), "").unwrap();
    running.wait().unwrap();
}

#[test]
fn a_tab_never_has_the_conversation_of_a_claude_started_inside_its_own() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let (now, inside) = (saved(&rig, &rig.project), saved(&rig, &rig.project));
    // It closes before the watch that it started does.
    let nested = format!(
        r#"
        {opens}
        CLAUDE_CODE_SESSION_ID={inside} "$TJ" watch > "$out/watched" & watch=$!
        until [ -e "$out/closed" ]; do sleep 0.1; done
        rm "$CLAUDE_CONFIG_DIR/sessions/$$.json"
        until [ -e "$out/told" ]; do sleep 0.1; done
        kill $watch
        "#,
        opens = opens("$$", &inside),
    );
    fs::write(rig.path("nested.sh"), nested).unwrap();
    let script = format!(
        r#"
        {clear}
        export TJ out
        sh "$out/nested.sh"
        "#,
        clear = clear(&now),
    );
    let mut command = agent_command(&rig, &rig.project, &script);
    in_kitty(&mut command);
    let mut running = command.spawn().unwrap();
    for (number, conversation) in [("#9", &now), ("#8", &inside)] {
        known(&rig, number, &format!("claude:{conversation}"));
    }
    let hears = |conversation: &str, title: &str| {
        let handle = format!("claude:{conversation}");
        let mut filed = create(&handle);
        filed[3] = title;
        said(&rig.tj_in_kitty(&[], &filed));
        eventually(title, || {
            let watched = fs::read_to_string(rig.path("watched")).unwrap_or_default();
            watched.contains(title)
        });
    };

    hears(&inside, "For the one inside");
    fs::write(rig.path("closed"), "").unwrap();
    hears(&now, "For the tab's own");

    let tab = Wrapper::running(running.id(), &Table).unwrap().unwrap();
    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let had = store.had(tab).unwrap();
    let handle = |id: &str| Handle::new(Client::Claude, id.parse().unwrap());
    assert!(had.contains(&handle(&now)), "{had:?}");
    assert!(!had.contains(&handle(&inside)), "{had:?}");
    fs::write(rig.path("told"), "").unwrap();
    running.wait().unwrap();
}

/// Have the stand-in GitHub show the project's head in an open pull request that closes the issue.
fn proposed(rig: &Rig) {
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&rig.project)
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap();
    let links = json!({"totalCount": 1, "nodes": [
        {"url": PR, "headRefOid": head.trim(), "state": "OPEN", "mergeCommit": null}
    ]});
    let forge =
        json!({"data": {"repository": {"issue": {"closedByPullRequestsReferences": links}}}});
    fs::write(rig.path("bin/forge.json"), forge.to_string()).unwrap();
}

/// The conversations that wait for a pull request.
fn waiting(rig: &Rig) -> Vec<String> {
    let store = store_file(&state(rig.root.path()));
    dsl::sql::<Text>("SELECT thread FROM pr_waits")
        .load(&mut read_only(&store))
        .unwrap()
}

#[test]
fn what_a_tab_had_before_clear_is_the_conversation_s_it_has_open_now() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let [second, now] = [(); 2].map(|()| saved(&rig, &rig.project));
    proposed(&rig);
    let script = format!(
        r#"
        offer() {{ work="$1"; shift; "$TJ" handoff "$work" --title "$work" "$@"; }}
        offered() {{
            judgement="$(offer "$1" | sed 's/.*"judgement":"\([^"]*\)".*/\1/')"
            offer "$1" --judgement "$judgement" --lane L6 --reason 'an inventory' |
                sed 's/.*"transfer":"\([^"]*\)".*/\1/'
        }}
        goes_on() {{ {WAITS}; "$TJ" handoff --cancel "$first"; }}
        first="$(offered 'Read the parser')"
        {WAITS}
        {cleared}
        sleep 60 > /dev/null 2>&1 & elsewhere="$!"
        {resumed}
        goes_on > "$out/while-open" 2>&1
        kill "$elsewhere"; wait "$elsewhere"
        goes_on
        offered 'Read the lexer' > "$out/offered"
        env -u CLAUDECODE -u CLAUDE_CODE_SESSION_ID CODEX_THREAD_ID={other} \
            "$TJ" handoff --cancel "$(cat "$out/offered")" > "$out/codex" 2>&1
        {cleared_again}
        {WAITS}
        "#,
        cleared = clear(&second),
        cleared_again = clear(&now),
        other = Uuid::new_v4(),
        resumed = opens("$elsewhere", "$CLAUDE_CODE_SESSION_ID"),
    );
    rig.kitten();
    let mut tab = agent_command(&rig, &rig.project, &script);
    in_kitty(&mut tab);

    assert_eq!(tab.output().unwrap().status.code(), Some(EXIT));

    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert_eq!(told.matches("Registered widget").count(), 3, "{told}");
    assert!(told.contains("Cancelled transfer"), "{told}");
    let only_its_sender = "only the session that offered transfer";
    let codex = fs::read_to_string(rig.path("codex")).unwrap();
    assert!(codex.contains(only_its_sender), "Codex took it: {codex}");
    let refused = |told: &str| {
        told.contains("belongs to a different owner") && told.contains(only_its_sender)
    };
    let open = fs::read_to_string(rig.path("while-open")).unwrap();
    assert!(refused(&open), "it is open elsewhere: {open}");

    let other = format!(r#"{WAITS}; "$TJ" handoff --cancel "$(cat "$out/offered")""#);
    let other = agent(&rig, &rig.project, &other);
    assert!(refused(&other), "another tab took it: {other}");
    assert_eq!(waiting(&rig), [now]);
}

#[test]
fn an_item_handed_to_a_tab_is_the_conversation_s_after_clear_though_none_called_tj_before() {
    const TASK: &str = "Review the parser change";
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let sender = saved(&rig, &rig.project);
    let now = saved(&rig, &rig.project);
    proposed(&rig);
    let lane = ["--title", "Parser", "--lane", "L4", "--reason", "Ordinary"];
    let offered = rig.handoff(&sender, &[&[TASK], &lane[..]].concat());
    assert!(offered.status.success(), "{}", stderr(&offered));
    let script = format!(
        r#"
        cd {project:?}
        for try in $(seq 100); do
            "$TJ" item status '{TASK}' --json | grep -q "$CLAUDE_CODE_SESSION_ID" && break
            sleep 0.1
        done
        {clear}
        # Spelled as a tracker's own reference isn't.
        "$TJ" register --item '{TASK}' --issue https://github.com/paper/widget/issues/+1
        "#,
        project = rig.project,
        clear = clear(&now),
    );

    open(&rig, &script);

    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert_eq!(waiting(&rig), [now], "{told}");
}

#[test]
fn a_tab_that_restarted_goes_on_with_the_conversation_it_opened_with() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let now = saved(&rig, &rig.project);
    proposed(&rig);
    let script = format!(
        r#"
        if [ -e "$out/opened" ]; then
            {shows}
            {WAITS}
        fi
        : > "$out/opened"
        "#,
        shows = opens("$CLIENT", &now),
    );
    let session = Open::with_agent(&rig, &script);
    let register = [
        "register",
        "--host",
        "claude",
        "--thread",
        &session.id,
        "--item",
        "widget",
        "--issue",
        "https://github.com/paper/widget/issues/1",
    ];
    let registered = rig.tj_in_kitty(&[], &register);
    assert!(registered.status.success(), "{}", stderr(&registered));
    assert_eq!(waiting(&rig), [session.id.as_str()]);
    session.shows(&now, "idle");

    let restarted = session.tj(&["restart", &now]).output().unwrap();

    assert!(restarted.status.success(), "{}", stderr(&restarted));
    eventually("it never restarted", || session.restarted());
    let told = fs::read_to_string(rig.path("agent")).unwrap();
    assert_eq!(waiting(&rig), [now], "{told}");
    session.end();
}

/// Links the item `number` to `conversation` by hand, as the user does, so TJ knows it.
fn known(rig: &Rig, number: &str, conversation: &str) {
    let link = ["sessions", "link", "--item", number, "--session"];
    let linked = rig.tj_in_kitty(&[], &[&link[..], &[conversation]].concat());
    assert!(linked.status.success(), "{}", stderr(&linked));
}

/// The judgement that `told`, the notice of a given item, names.
fn judgement_in(told: &str) -> String {
    let (_, rest) = told.split_once("with the judgement ").expect(told);
    rest.split(',').next().unwrap().to_owned()
}

#[test]
fn a_tab_that_restarted_hears_and_judges_what_each_conversation_it_had_was_given() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let (between, now) = (saved(&rig, &rig.project), saved(&rig, &rig.project));
    let script = format!(
        r#"
        if [ -e "$out/opened" ]; then
            {shows}
        fi
        : > "$out/opened"
        "$TJ" watch > "$out/watched" &
        # It stays the client's own, so the client is up now.
        printf '%s\n' "$CLIENT" > "$out/up" && mv "$out/up" "$out/pid"
        for ask in first again; do
            until [ -e "$out/$ask" ]; do sleep 0.1; done
            "$TJ" lane --judgement "$(cat "$out/$ask")" > "$out/$ask-told" 2>&1
            : > "$out/$ask-done"
        done
        wait
        "#,
        shows = opens("$CLIENT", &now),
    );
    let session = Open::with_agent(&rig, &script);
    let watched = || fs::read_to_string(rig.path("watched")).unwrap_or_default();
    let hears = |conversation: &str, title: &str| {
        let handle = format!("claude:{conversation}");
        let mut filed = create(&handle);
        filed[3] = title;
        said(&rig.tj_in_kitty(&[], &filed));
        eventually(title, || watched().contains(title));
    };
    known(&rig, "#9", &format!("claude:{between}"));
    session.shows(&between, "idle");
    hears(&between, "While it was open");
    session.shows(&now, "idle");
    let restarted = session.tj(&["restart", &now]).output().unwrap();
    assert!(restarted.status.success(), "{}", stderr(&restarted));
    eventually("it never restarted", || session.restarted());

    hears(&between, "After the restart");
    hears(&session.id, "For the first");

    let judgement = judgement_in(watched().split("For the first").nth(1).unwrap());
    let ask = |name: &str| {
        fs::write(rig.path(name), &judgement).unwrap();
        eventually(name, || rig.path(&format!("{name}-done")).exists());
        fs::read_to_string(rig.path(&format!("{name}-told"))).unwrap()
    };
    // The item can't move to the conversation, which a later call makes good.
    let mut store = sql(&state(rig.root.path()));
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON session_links \
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    store.batch_execute(refuse).unwrap();
    let failed = ask("first");
    assert!(!failed.contains("L6 for clerical"), "{failed}");
    store.batch_execute("DROP TRIGGER refuse").unwrap();
    let asked = ask("again");
    assert!(asked.contains("L6 for clerical"), "{asked}");
    let third = "github:github.com/paper/widget:3";
    assert_eq!(owner_of(&rig, third), Some(format!("claude:{now}")));
    session.end();
}

#[test]
fn an_item_given_to_a_closed_session_of_an_app_s_terminal_asks_for_a_judgement() {
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let mut tab = agent_command(&rig, &rig.project, "");
    let closed = tab.env("T3CODE_THREAD_ID", "terminal").output().unwrap();
    assert_eq!(closed.status.code(), Some(EXIT), "{}", stderr(&closed));
    let id = after(&rig.arguments(), "--session-id").to_owned();

    said(&rig.tj_in_kitty(&[], &create(&format!("claude:{id}"))));

    let mut store = Store::open(&state(rig.root.path())).unwrap();
    let told = store
        .pending_messages(Handle::new(Client::Claude, id.parse().unwrap()))
        .unwrap();
    judgement_in(told[0].body().as_str());
}

/// A copy says what it may do, which its original's history tells.
#[test]
#[cfg(unix)]
fn a_copy_whose_original_can_t_be_read_is_not_opened() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig();
    let _reaper = Reaper(rig.root.path());
    let own = saved(&rig, &rig.project);
    let markers = session(&own);
    let history = rig.path(&format!("claude/projects/saved/{own}.jsonl"));
    let readable = |mode| fs::set_permissions(&history, fs::Permissions::from_mode(mode)).unwrap();
    let asked = said(&rig.tj_in_kitty(&markers, &["lane", "Read the parser"]));
    let judgement = asked["judgement"].as_str().unwrap();
    let copy = [
        "--place",
        "tab",
        "--lane",
        "L6",
        "--tab-title",
        "Parser",
        "--fork",
    ];
    let answer = answering(&["lane"], judgement, &copy);

    readable(0o000);
    let failed = rig.tj_in_kitty(&markers, &answer);
    readable(0o600);

    assert!(!failed.status.success());
    assert_eq!(tabs(&rig), 0, "{}", stderr(&failed));
    let opened = rig.tj_in_kitty(&markers, &answer);
    assert!(opened.status.success(), "{}", stderr(&opened));
    assert_eq!(tabs(&rig), 1);
}
