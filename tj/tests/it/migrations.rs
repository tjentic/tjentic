use super::{ISSUE, MERGE, NEXT, PR, SHA, THREAD, open, read_only, sql};
use diesel::{
    Connection, RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Bool, Text},
    sqlite::SqliteConnection,
};
use std::{fs, path::Path, process::Command, thread};

/// The schema version this build migrates to.
const CURRENT: i64 = 5;

// Existing previews used the original migration; the upgrade must preserve those rows.
fn version_one(root: &Path) -> SqliteConnection {
    let mut db = sql(root);
    db.batch_execute(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    db.batch_execute(include_str!("../../src/schema.sql"))
        .unwrap();
    db.batch_execute("PRAGMA user_version=1").unwrap();
    let directory = root.to_str().unwrap();
    sql_query("INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host) VALUES('one','existing',?1,?2,?2,?3,'[]','assigned','codex')")
        .bind::<Text, _>(THREAD)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(root.join(".git").to_str().unwrap())
        .execute(&mut db)
        .unwrap();
    sql_query("INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread) VALUES('one',?,?,?,'codex',?,?)")
        .bind::<Text, _>(ISSUE)
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    sql_query("INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery) VALUES('one',?,?,'codex',?,?,1,'review','native result unknown','dispatching')")
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    db
}

fn init(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(root)
        .arg("init")
        .output()
        .unwrap()
}

fn version(db: &mut SqliteConnection) -> i64 {
    dsl::sql::<BigInt>("PRAGMA user_version")
        .get_result(db)
        .unwrap()
}

#[test]
fn an_unversioned_workflow_database_can_be_restored_after_concurrent_first_use() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = sql(root);
    db.batch_execute(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    sql_query(
        "INSERT INTO deliveries(id, thread, directory, prompt) VALUES('receipt', ?1, '/w', 'review')",
    )
    .bind::<Text, _>(THREAD)
    .execute(&mut db)
    .unwrap();
    assert_eq!(version(&mut db), 0);
    thread::scope(|scope| {
        let a = scope.spawn(|| init(root));
        let b = scope.spawn(|| init(root));
        assert!(a.join().unwrap().status.success());
        assert!(b.join().unwrap().status.success());
    });
    assert_eq!(version(&mut db), CURRENT);
    let mut saved = read_only(&root.join("workflows.sqlite3.v0.bak"));
    assert_eq!(version(&mut saved), 0);
    assert_eq!(
        dsl::sql::<Text>("SELECT prompt FROM deliveries WHERE id='receipt'")
            .get_result::<String>(&mut saved)
            .unwrap(),
        "review"
    );
}

#[test]
fn an_outstanding_legacy_writer_must_finish_before_the_upgrade_can_take_its_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = sql(root);
    db.batch_execute(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    db.immediate_transaction(|pending| {
        sql_query(
            "INSERT INTO deliveries(id, thread, directory, prompt) VALUES('latest', ?1, '/w', 'finish')",
        )
        .bind::<Text, _>(THREAD)
        .execute(pending)?;
        // The old Python writer only holds SQLite's lock. Let the upgrader time out on it.
        assert!(!init(root).status.success());
        assert!(!root.join("workflows.sqlite3.v0.bak").exists());
        diesel::QueryResult::Ok(())
    })
    .unwrap();
    assert_eq!(version(&mut db), 0);
    assert!(init(root).status.success());
    let mut saved = open(&root.join("workflows.sqlite3.v0.bak"));
    assert_eq!(
        dsl::sql::<Text>("SELECT thread FROM deliveries WHERE id='latest'")
            .get_result::<String>(&mut saved)
            .unwrap(),
        THREAD
    );
}

#[test]
fn a_new_database_needs_no_version_zero_backup() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(init(tmp.path()).status.success());
    assert!(!tmp.path().join("workflows.sqlite3.v0.bak").exists());
}

#[test]
fn simultaneous_upgrade_preserves_v1_bindings_and_quarantines_an_unknown_delivery() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_one(root);
    thread::scope(|scope| {
        let a = scope.spawn(|| init(root));
        let b = scope.spawn(|| init(root));
        assert!(a.join().unwrap().status.success());
        assert!(b.join().unwrap().status.success());
    });
    assert_eq!(version(&mut db), CURRENT);
    let saved: (String, String, String, String) = dsl::sql::<(Text, Text, Text, Text)>("SELECT i.name,w.thread,d.delivery,d.reason FROM items i JOIN pr_waits w ON w.item=i.id JOIN pr_decisions d ON d.item=w.item")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(
        saved,
        (
            "existing".into(),
            THREAD.into(),
            "uncertain".into(),
            "native result unknown".into()
        )
    );
    assert_eq!(
        dsl::sql::<BigInt>("SELECT count(*) FROM pragma_foreign_key_check")
            .get_result::<i64>(&mut db)
            .unwrap(),
        0
    );
}

#[test]
fn failed_upgrade_does_not_modify_v1_data_or_advance_its_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_one(root);
    db.batch_execute("CREATE TRIGGER simulate_disk_failure BEFORE UPDATE ON pr_decisions BEGIN SELECT RAISE(ABORT,'fixture denied migration update'); END;").unwrap();
    let result = init(root);
    assert!(!result.status.success());
    assert_eq!(version(&mut db), 1);
    assert_eq!(
        dsl::sql::<Text>("SELECT delivery FROM pr_decisions")
            .get_result::<String>(&mut db)
            .unwrap(),
        "dispatching"
    );
    assert_eq!(
        dsl::sql::<BigInt>(
            "SELECT count(*) FROM pragma_table_info('pr_decisions') WHERE name='dispatch_token'"
        )
        .get_result::<i64>(&mut db)
        .unwrap(),
        0
    );
    db.batch_execute("DROP TRIGGER simulate_disk_failure;")
        .unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
}

#[test]
fn upgrade_cannot_dispatch_or_close_an_unknown_legacy_condition() {
    use tj_listener::{domain::owner::Host, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_one(root);
    db.batch_execute("UPDATE pr_waits SET condition='unrecognised'")
        .unwrap();
    db.batch_execute("UPDATE pr_decisions SET delivery='pending'")
        .unwrap();
    let mut store = Store::open(root).unwrap();
    assert!(store.notices(Host::Codex, None).unwrap().is_empty());
    assert!(store.waits().unwrap().is_empty());
    db.batch_execute("UPDATE pr_waits SET condition='unknown later',last_error=NULL")
        .unwrap();
    assert!(store.waits().unwrap().is_empty());
    let reason: String = dsl::sql::<Text>("SELECT last_error FROM pr_waits")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(reason, "unsupported wait condition: unknown later");
}

fn add_preview_wait(db: &mut SqliteConnection, item: &str, issue: &str) {
    sql_query(
        "INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host)
         SELECT ?1,?1,thread,directory,worktree,git_dir,command,phase,host FROM items WHERE id='one'",
    )
    .bind::<Text, _>(item)
    .execute(db)
    .unwrap();
    sql_query(
        "INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
         SELECT ?1,?2,pr,revision,host,profile,thread FROM pr_waits WHERE item='one'",
    )
    .bind::<Text, _>(item)
    .bind::<Text, _>(issue)
    .execute(db)
    .unwrap();
}

#[test]
fn signed_preview_issues_reconcile_and_invalid_records_only_block_their_own_items() {
    use tj_listener::{
        domain::{
            forge::{Links, Oid, Pull, State},
            owner::Host,
        },
        sqlite::Store,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_one(root);
    let preview = "https://github.com/paper/widget/issues/+10";
    add_preview_wait(&mut db, "signed", preview);
    add_preview_wait(
        &mut db,
        "bad-link",
        "https://github.com/paper/widget/issues/wrong",
    );
    add_preview_wait(&mut db, "bad-notice", ISSUE);
    db.batch_execute(
        "INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
         SELECT item,pr,revision,host,profile,thread,generation,'review',
                CASE WHEN item='bad-notice' THEN x'ff' ELSE 'review needed' END,'pending'
         FROM pr_waits WHERE item!='one';",
    ).unwrap();

    let mut store = Store::open(root).unwrap();
    let notices = store.notices(Host::Codex, None).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].item_key().as_str(), "signed");
    let waits = store.waits().unwrap();
    assert_eq!(waits.len(), 2);
    assert_eq!(waits[0].item().as_str(), "one");
    assert_eq!(waits[1].issue().as_str(), preview);
    for mut wait in waits {
        let merge = Links::Single(Pull::new(
            wait.pr().clone(),
            wait.revision().clone(),
            State::Merged(Oid::parse(MERGE).unwrap()),
        ));
        wait.observe(&merge).unwrap();
        store.save(&mut wait).unwrap();
    }
    let closed: i64 = dsl::sql::<BigInt>(
        "SELECT count(*) FROM pr_decisions WHERE kind='closeout' AND item IN ('one','signed')",
    )
    .get_result(&mut db)
    .unwrap();
    assert_eq!(closed, 2);
    for (item, field) in [("bad-link", "issue"), ("bad-notice", "reason")] {
        let message: String = dsl::sql::<Text>("SELECT last_error FROM pr_waits WHERE item=")
            .bind::<Text, _>(item)
            .sql(" AND state='pending'")
            .get_result(&mut db)
            .unwrap();
        assert!(message.contains(field), "{message}");
    }

    // Only invalid records remain. A new launcher may proceed, and a repeated scan is read-only.
    db.batch_execute("CREATE TRIGGER unchanged_diagnostic BEFORE UPDATE OF last_error ON pr_waits BEGIN SELECT RAISE(ABORT,'wrote an unchanged diagnostic'); END;").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(root)
        .arg("ensure")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(store.notices(Host::Codex, None).unwrap().is_empty());
    assert!(store.waits().unwrap().is_empty());

    // Repairing the source field makes that one item eligible again.
    db.batch_execute("DROP TRIGGER unchanged_diagnostic; UPDATE pr_waits SET issue='https://github.com/paper/widget/issues/12' WHERE item='bad-link';").unwrap();
    let mut repaired = store.waits().unwrap().pop().unwrap();
    assert_eq!(repaired.item().as_str(), "bad-link");
    store.save(&mut repaired).unwrap();
    let cleared: bool =
        dsl::sql::<Bool>("SELECT last_error IS NULL FROM pr_waits WHERE item='bad-link'")
            .get_result(&mut db)
            .unwrap();
    assert!(cleared);
}

fn version_three(root: &Path) -> SqliteConnection {
    let mut db = version_one(root);
    db.batch_execute(include_str!("../../src/sqlite/002-delivery.sql"))
        .unwrap();
    db.batch_execute(include_str!("../../src/sqlite/003-sessions.sql"))
        .unwrap();
    db.batch_execute("PRAGMA user_version=3").unwrap();
    db.batch_execute(
        "INSERT INTO tracker_references(provider,scope,native_id) VALUES('github','github.com/paper/widget','7')",
    )
    .unwrap();
    sql_query(
        "INSERT INTO sessions(host,native_id,cwd,started_at) VALUES('codex',?1,'/w','2026-11-28T12:00:00Z')",
    )
    .bind::<Text, _>(THREAD)
    .execute(&mut db)
    .unwrap();
    db.batch_execute(
        "INSERT INTO session_links(session,reference,role,linked_at) VALUES(1,1,'working','2026-11-28T12:00:00Z')",
    )
    .unwrap();
    db
}

fn sessions_and_links(db: &mut SqliteConnection) -> (String, String) {
    dsl::sql::<(Text, Text)>(
        "SELECT s.native_id, r.provider||':'||r.scope||':'||r.native_id FROM sessions s JOIN session_links l ON l.session=s.id JOIN tracker_references r ON r.id=l.reference",
    )
    .get_result(db)
    .unwrap()
}

fn has_item_requests(db: &mut SqliteConnection) -> bool {
    dsl::sql::<Bool>("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='item_requests')")
        .get_result(db)
        .unwrap()
}

#[test]
fn the_item_request_upgrade_keeps_sessions_links_and_a_schema_three_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_three(root);
    let before = sessions_and_links(&mut db);
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
    assert!(has_item_requests(&mut db));
    assert_eq!(sessions_and_links(&mut db), before);
    let mut copy = open(&root.join("workflows.sqlite3.v3.bak"));
    assert_eq!(version(&mut copy), 3);
    assert!(!has_item_requests(&mut copy));
    assert_eq!(sessions_and_links(&mut copy), before);
}

#[test]
fn a_failed_item_request_upgrade_leaves_schema_three() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_three(root);
    let before = sessions_and_links(&mut db);
    // A table in the way makes the version 4 migration fail.
    db.batch_execute("CREATE TABLE item_requests(id TEXT);")
        .unwrap();
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), 3);
    assert_eq!(sessions_and_links(&mut db), before);
    db.batch_execute("DROP TABLE item_requests;").unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
    assert!(has_item_requests(&mut db));
}

/// A workflow database at schema 2 holding a workflow item and its listener receipts.
fn version_two(root: &Path) -> SqliteConnection {
    fs::create_dir_all(root).unwrap();
    let mut db = sql(root);
    db.batch_execute(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    db.batch_execute(include_str!("../../src/schema.sql"))
        .unwrap();
    db.batch_execute(include_str!("../../src/sqlite/002-delivery.sql"))
        .unwrap();
    db.batch_execute("PRAGMA user_version=2").unwrap();
    sql_query("INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host) VALUES('one','existing',?1,'/w','/w','/w/.git','[]','assigned','codex')")
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    sql_query("INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread) VALUES('one',?,?,?,'codex','/p',?)")
        .bind::<Text, _>(ISSUE)
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    sql_query("INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery) VALUES('one',?,?,'codex','/p',?,1,'review','checks failed','delivered')")
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    db
}

fn receipts(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>("SELECT item||':'||kind||':'||delivery||':'||reason FROM pr_decisions UNION ALL SELECT name||':'||phase FROM items")
        .load(db)
        .unwrap()
}

#[test]
fn a_failed_session_schema_upgrade_leaves_version_two_and_its_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_two(root);
    let before = receipts(&mut db);
    // A table in the way makes the version 3 migration fail part-way.
    db.batch_execute("CREATE TABLE worktree_claims(path TEXT);")
        .unwrap();
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), 2);
    let added: i64 = dsl::sql::<BigInt>("SELECT count(*) FROM sqlite_master WHERE name IN ('sessions','launches','tracker_references')")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(added, 0);
    assert_eq!(receipts(&mut db), before);
    db.batch_execute("DROP TABLE worktree_claims;").unwrap();
    assert!(init(root).status.success());
    assert_eq!(receipts(&mut db), before);
    let mut saved = open(&root.join("workflows.sqlite3.v2.bak"));
    assert_eq!(version(&mut saved), 2);
    assert_eq!(receipts(&mut saved), before);
    assert_eq!(version(&mut db), CURRENT);
}

#[test]
fn concurrent_upgrades_of_a_large_database_keep_a_schema_two_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_two(root);
    // Several megabytes make a copy slow enough for another opener to overtake it.
    let filler = "x".repeat(4096);
    db.transaction(|tx| {
        for n in 0..2000 {
            sql_query(
                "INSERT INTO deliveries(id,thread,directory,prompt,state) VALUES(?,?,'/w',?,'done')",
            )
            .bind::<Text, _>(format!("filler-{n}"))
            .bind::<Text, _>(THREAD)
            .bind::<Text, _>(&filler)
            .execute(tx)?;
        }
        diesel::QueryResult::Ok(())
    })
    .unwrap();
    let before = receipts(&mut db);
    drop(db);
    thread::scope(|scope| {
        let runs: Vec<_> = (0..8).map(|_| scope.spawn(|| init(root))).collect();
        for run in runs {
            let output = run.join().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    });
    let mut copy = open(&root.join("workflows.sqlite3.v2.bak"));
    assert_eq!(version(&mut copy), 2);
    assert_eq!(receipts(&mut copy), before);
    assert_eq!(version(&mut sql(root)), CURRENT);
}

#[test]
fn an_empty_copy_left_by_an_interrupted_upgrade_is_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let before = receipts(&mut version_two(root));
    fs::write(root.join("workflows.sqlite3.v2.bak"), "").unwrap();
    fs::write(root.join("workflows.sqlite3.v2.bak.partial"), "torn").unwrap();
    assert!(init(root).status.success());
    let mut copy = open(&root.join("workflows.sqlite3.v2.bak"));
    assert_eq!(version(&mut copy), 2);
    assert_eq!(receipts(&mut copy), before);
    assert!(!root.join("workflows.sqlite3.v2.bak.partial").exists());
}

const ENDED: &str = "019a0000-0000-7000-8000-00000000b001";
const BOUND: &str = "019a0000-0000-7000-8000-00000000b002";

/// A workflow database at schema 4, whose launches still name their launcher in `origin`: an
/// ended launch the importer recorded, and the open launch it handed its session and worktree
/// claim to.
fn version_four(root: &Path) -> SqliteConnection {
    let mut db = version_three(root);
    db.batch_execute(include_str!("../../src/sqlite/004-items.sql"))
        .unwrap();
    db.batch_execute("PRAGMA user_version=4").unwrap();
    sql_query(
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,
            session,ended_at,end_reason,open,origin)
         VALUES(?1,'codex','/w',1,'2026-11-28T12:00:00Z','2026-11-28T12:00:00Z',1,
            '2026-11-28T13:00:00Z','closed',0,'agent-store'),
               (?2,'codex','/w',2,'2026-11-28T14:00:00Z','2026-11-28T14:00:00Z',1,
            NULL,NULL,1,'tjentic')",
    )
    .bind::<Text, _>(ENDED)
    .bind::<Text, _>(BOUND)
    .execute(&mut db)
    .unwrap();
    sql_query(
        "INSERT INTO worktree_claims(path,session,launch_id,claimed_at) VALUES('/w',1,?1,'2026-11-28T14:00:00Z')",
    )
    .bind::<Text, _>(BOUND)
    .execute(&mut db)
    .unwrap();
    sql_query("INSERT INTO session_resumes(session,source,destination) VALUES(1,?1,?2)")
        .bind::<Text, _>(ENDED)
        .bind::<Text, _>(BOUND)
        .execute(&mut db)
        .unwrap();
    db
}

fn has_origin(db: &mut SqliteConnection) -> bool {
    dsl::sql::<Bool>(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('launches') WHERE name='origin')",
    )
    .get_result(db)
    .unwrap()
}

fn launch_history(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>(
        "SELECT launch_id||':'||session||':'||open||':'||coalesce(end_reason,'running') FROM launches
         UNION ALL SELECT path||':'||session||':'||launch_id FROM worktree_claims
         UNION ALL SELECT source||'>'||destination FROM session_resumes",
    )
    .load(db)
    .unwrap()
}

#[test]
fn the_launch_origin_upgrade_keeps_launches_claims_and_resumes_and_a_schema_four_copy() {
    use newtype_uuid::TypedUuid;
    use tj_listener::{
        domain::session::{ClaimOwner, Handle, LaunchState},
        sqlite::Store,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_four(root);
    let before = (sessions_and_links(&mut db), launch_history(&mut db));
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
    assert!(!has_origin(&mut db));
    assert_eq!(
        (sessions_and_links(&mut db), launch_history(&mut db)),
        before
    );
    let mut copy = open(&root.join("workflows.sqlite3.v4.bak"));
    assert_eq!(version(&mut copy), 4);
    assert!(has_origin(&mut copy));
    let origin: String = dsl::sql::<Text>("SELECT origin FROM launches WHERE launch_id=")
        .bind::<Text, _>(ENDED)
        .get_result(&mut copy)
        .unwrap();
    assert_eq!(origin, "agent-store");
    assert_eq!(
        (sessions_and_links(&mut copy), launch_history(&mut copy)),
        before
    );

    // The listener reads the upgraded launches and claims as it wrote them.
    let mut store = Store::open(root).unwrap();
    let session = Handle::parse(&format!("codex:{THREAD}")).unwrap();
    let bound: TypedUuid<_> = BOUND.parse().unwrap();
    let launch = store.launch(bound).unwrap().unwrap();
    assert_eq!(launch.session(), Some(session));
    assert_eq!(launch.state(), &LaunchState::Open);
    let ended = store.launch(ENDED.parse().unwrap()).unwrap().unwrap();
    assert!(matches!(ended.state(), LaunchState::Ended { .. }));
    let claims = store
        .claims(&ClaimOwner {
            session,
            launch: Some(bound),
        })
        .unwrap();
    assert_eq!(claims.len(), 1);
    // A new launch records without the dropped column.
    sql_query(
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at)
         VALUES(?1,'claude','/w',3,'2026-11-29T12:00:00Z','2026-11-29T12:00:00Z')",
    )
    .bind::<Text, _>(NEXT)
    .execute(&mut db)
    .unwrap();
    assert!(store.launch(NEXT.parse().unwrap()).unwrap().is_some());
}

#[test]
fn a_failed_launch_origin_upgrade_leaves_schema_four() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_four(root);
    let before = launch_history(&mut db);
    // A view that reads the column keeps the version 5 migration from dropping it.
    db.batch_execute("CREATE VIEW launch_origins AS SELECT origin FROM launches;")
        .unwrap();
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), 4);
    assert!(has_origin(&mut db));
    assert_eq!(launch_history(&mut db), before);
    db.batch_execute("DROP VIEW launch_origins;").unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
    assert!(!has_origin(&mut db));
    assert_eq!(launch_history(&mut db), before);
}
