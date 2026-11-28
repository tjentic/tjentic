use super::{ISSUE, MERGE, PR, SHA, THREAD, sql};
use rusqlite::{Connection, params};
use std::{path::Path, process::Command, thread};

// Existing previews used the original migration; the upgrade must preserve those rows.
fn version_one(root: &Path) -> Connection {
    let db = sql(root);
    db.execute_batch(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../src/schema.sql"))
        .unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    let directory = root.to_str().unwrap();
    db.execute("INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host) VALUES('one','existing',?1,?2,?2,?3,'[]','assigned','codex')",params![THREAD,directory,root.join(".git").to_str().unwrap()]).unwrap();
    db.execute("INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread) VALUES('one',?,?,?,'codex',?,?)",params![ISSUE,PR,SHA,directory,THREAD]).unwrap();
    db.execute("INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery) VALUES('one',?,?,'codex',?,?,1,'review','native result unknown','dispatching')",params![PR,SHA,directory,THREAD]).unwrap();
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

fn version(db: &Connection) -> i64 {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn an_unversioned_workflow_database_can_be_restored_after_concurrent_first_use() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = sql(root);
    db.execute_batch(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    db.execute(
        "INSERT INTO deliveries(id, thread, directory, prompt) VALUES('receipt', ?1, '/w', 'review')",
        [THREAD],
    )
    .unwrap();
    assert_eq!(version(&db), 0);
    thread::scope(|scope| {
        let a = scope.spawn(|| init(root));
        let b = scope.spawn(|| init(root));
        assert!(a.join().unwrap().status.success());
        assert!(b.join().unwrap().status.success());
    });
    assert_eq!(version(&db), 3);
    let saved = Connection::open_with_flags(
        root.join("workflows.sqlite3.v0.bak"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(version(&saved), 0);
    assert_eq!(
        saved
            .query_row(
                "SELECT prompt FROM deliveries WHERE id='receipt'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "review"
    );
}

#[test]
fn an_outstanding_legacy_writer_must_finish_before_the_upgrade_can_take_its_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = sql(root);
    db.execute_batch(include_str!("../../../src/tjentic/workflows/schema.sql"))
        .unwrap();
    let pending = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    pending.execute(
        "INSERT INTO deliveries(id, thread, directory, prompt) VALUES('latest', ?1, '/w', 'finish')",
        [THREAD],
    ).unwrap();
    // The old Python writer only holds SQLite's lock. Let the upgrader time out on it.
    assert!(!init(root).status.success());
    assert!(!root.join("workflows.sqlite3.v0.bak").exists());
    pending.commit().unwrap();
    assert_eq!(version(&db), 0);
    assert!(init(root).status.success());
    let saved = Connection::open(root.join("workflows.sqlite3.v0.bak")).unwrap();
    assert_eq!(
        saved
            .query_row(
                "SELECT thread FROM deliveries WHERE id='latest'",
                [],
                |row| row.get::<_, String>(0)
            )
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
    let db = version_one(root);
    thread::scope(|scope| {
        let a = scope.spawn(|| init(root));
        let b = scope.spawn(|| init(root));
        assert!(a.join().unwrap().status.success());
        assert!(b.join().unwrap().status.success());
    });
    assert_eq!(version(&db), 4);
    let saved:(String,String,String,String)=db.query_row("SELECT i.name,w.thread,d.delivery,d.reason FROM items i JOIN pr_waits w ON w.item=i.id JOIN pr_decisions d ON d.item=w.item",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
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
        db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
}

#[test]
fn failed_upgrade_does_not_modify_v1_data_or_advance_its_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = version_one(root);
    db.execute_batch("CREATE TRIGGER simulate_disk_failure BEFORE UPDATE ON pr_decisions BEGIN SELECT RAISE(ABORT,'fixture denied migration update'); END;").unwrap();
    let result = init(root);
    assert!(!result.status.success());
    assert_eq!(version(&db), 1);
    assert_eq!(
        db.query_row("SELECT delivery FROM pr_decisions", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "dispatching"
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM pragma_table_info('pr_decisions') WHERE name='dispatch_token'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    db.execute_batch("DROP TRIGGER simulate_disk_failure;")
        .unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&db), 4);
}

#[test]
fn upgrade_cannot_dispatch_or_close_an_unknown_legacy_condition() {
    use tj_listener::{domain::owner::Host, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = version_one(root);
    db.execute("UPDATE pr_waits SET condition='unrecognised'", [])
        .unwrap();
    db.execute("UPDATE pr_decisions SET delivery='pending'", [])
        .unwrap();
    let store = Store::open(root).unwrap();
    assert!(store.notices(Host::Codex, None).unwrap().is_empty());
    assert!(store.waits().unwrap().is_empty());
    db.execute(
        "UPDATE pr_waits SET condition='unknown later',last_error=NULL",
        [],
    )
    .unwrap();
    assert!(store.waits().unwrap().is_empty());
    let reason: String = db
        .query_row("SELECT last_error FROM pr_waits", [], |row| row.get(0))
        .unwrap();
    assert_eq!(reason, "unsupported wait condition: unknown later");
}

fn add_preview_wait(db: &Connection, item: &str, issue: &str) {
    db.execute(
        "INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host)
         SELECT ?1,?1,thread,directory,worktree,git_dir,command,phase,host FROM items WHERE id='one'",
        [item],
    ).unwrap();
    db.execute(
        "INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
         SELECT ?1,?2,pr,revision,host,profile,thread FROM pr_waits WHERE item='one'",
        [item, issue],
    )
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
    let db = version_one(root);
    let preview = "https://github.com/paper/widget/issues/+10";
    add_preview_wait(&db, "signed", preview);
    add_preview_wait(
        &db,
        "bad-link",
        "https://github.com/paper/widget/issues/wrong",
    );
    add_preview_wait(&db, "bad-notice", ISSUE);
    db.execute_batch(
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
    let closed: i64 = db
        .query_row(
            "SELECT count(*) FROM pr_decisions WHERE kind='closeout' AND item IN ('one','signed')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(closed, 2);
    for (item, field) in [("bad-link", "issue"), ("bad-notice", "reason")] {
        let message: String = db
            .query_row(
                "SELECT last_error FROM pr_waits WHERE item=? AND state='pending'",
                [item],
                |r| r.get(0),
            )
            .unwrap();
        assert!(message.contains(field), "{message}");
    }

    // Only invalid records remain. A new launcher may proceed, and a repeated scan is read-only.
    db.execute_batch("CREATE TRIGGER unchanged_diagnostic BEFORE UPDATE OF last_error ON pr_waits BEGIN SELECT RAISE(ABORT,'wrote an unchanged diagnostic'); END;").unwrap();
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
    db.execute_batch("DROP TRIGGER unchanged_diagnostic; UPDATE pr_waits SET issue='https://github.com/paper/widget/issues/12' WHERE item='bad-link';").unwrap();
    let mut repaired = store.waits().unwrap().pop().unwrap();
    assert_eq!(repaired.item().as_str(), "bad-link");
    store.save(&mut repaired).unwrap();
    let cleared: bool = db
        .query_row(
            "SELECT last_error IS NULL FROM pr_waits WHERE item='bad-link'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(cleared);
}

fn version_three(root: &Path) -> Connection {
    let db = version_one(root);
    db.execute_batch(include_str!("../../src/sqlite/002-delivery.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../src/sqlite/003-sessions.sql"))
        .unwrap();
    db.pragma_update(None, "user_version", 3).unwrap();
    db.execute(
        "INSERT INTO tracker_references(provider,scope,native_id) VALUES('github','github.com/paper/widget','7')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO sessions(host,native_id,cwd,started_at) VALUES('codex',?1,'/w','2026-11-28T12:00:00Z')",
        params![THREAD],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_links(session,reference,role,linked_at) VALUES(1,1,'working','2026-11-28T12:00:00Z')",
        [],
    )
    .unwrap();
    db
}

fn sessions_and_links(db: &Connection) -> (String, String) {
    db.query_row(
        "SELECT s.native_id, r.provider||':'||r.scope||':'||r.native_id FROM sessions s JOIN session_links l ON l.session=s.id JOIN tracker_references r ON r.id=l.reference",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn has_item_requests(db: &Connection) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='item_requests')",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn the_item_request_upgrade_keeps_sessions_links_and_a_schema_three_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = version_three(root);
    let before = sessions_and_links(&db);
    assert!(init(root).status.success());
    assert_eq!(version(&db), 4);
    assert!(has_item_requests(&db));
    assert_eq!(sessions_and_links(&db), before);
    let copy = Connection::open(root.join("workflows.sqlite3.v3.bak")).unwrap();
    assert_eq!(version(&copy), 3);
    assert!(!has_item_requests(&copy));
    assert_eq!(sessions_and_links(&copy), before);
}

#[test]
fn a_failed_item_request_upgrade_leaves_schema_three() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let db = version_three(root);
    let before = sessions_and_links(&db);
    // A table in the way makes the version 4 migration fail.
    db.execute_batch("CREATE TABLE item_requests(id TEXT);")
        .unwrap();
    assert!(!init(root).status.success());
    assert_eq!(version(&db), 3);
    assert_eq!(sessions_and_links(&db), before);
    db.execute_batch("DROP TABLE item_requests;").unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&db), 4);
    assert!(has_item_requests(&db));
}
