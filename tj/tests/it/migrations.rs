use super::{ISSUE, MERGE, PR, SHA, THREAD, open, read_only, sql};
use diesel::{
    Connection, RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Bool, Text},
    sqlite::SqliteConnection,
};
use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tj_listener::sqlite::Store;

/// The schema version this build records.
const CURRENT: i64 = 7;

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

/// A database at this schema holding one workflow item, its merge wait and a review decision
/// whose delivery is unknown.
fn with_wait(root: &Path) -> SqliteConnection {
    assert!(init(root).status.success());
    let mut db = sql(root);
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
    sql_query("INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery) VALUES('one',?,?,'codex',?,?,1,'review','native result unknown','uncertain')")
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    db
}

/// A database an earlier build made at schema `found`, built from that build's real schema and
/// holding a delivery, a workflow item with its merge wait and an imported launch.
fn older(root: &Path, found: i64) -> SqliteConnection {
    fs::create_dir_all(root).unwrap();
    let mut db = sql(root);
    db.batch_execute(include_str!("fixtures/schema-v4.sql"))
        .unwrap();
    sql_query("INSERT INTO deliveries(id,thread,directory,prompt,state) VALUES('kept',?1,'/w','review','done')")
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    db.batch_execute(
        "INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host)
             VALUES('one','existing','t','/w','/w','/w/.git','[]','assigned','codex');
         INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
             VALUES('one','i','p','r','codex','/w','t');
         INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,origin)
             VALUES('old','codex','/w',1,'then','then','agent-store');",
    )
    .unwrap();
    db.batch_execute(&format!("PRAGMA user_version={found}"))
        .unwrap();
    db
}

fn count(db: &mut SqliteConnection, query: &str) -> i64 {
    dsl::sql::<BigInt>(query).get_result(db).unwrap()
}

fn has_origin(db: &mut SqliteConnection) -> bool {
    dsl::sql::<Bool>(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('launches') WHERE name='origin')",
    )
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
    // Python's tables are this schema's own, so their rows stay.
    assert_eq!(
        dsl::sql::<Text>("SELECT prompt FROM deliveries WHERE id='receipt'")
            .get_result::<String>(&mut db)
            .unwrap(),
        "review"
    );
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
fn an_outstanding_legacy_writer_must_finish_before_the_replacement_can_take_its_copy() {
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
        // The old Python writer only holds SQLite's lock. Let the replacement time out on it.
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
fn a_new_database_is_built_at_this_schema_without_a_backup() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(init(tmp.path()).status.success());
    assert_eq!(version(&mut sql(tmp.path())), CURRENT);
    assert_eq!(
        count(
            &mut sql(tmp.path()),
            "SELECT (SELECT count(*) FROM reports) + (SELECT count(*) FROM messages)
                    + (SELECT count(*) FROM receipts)"
        ),
        0
    );
    assert!(!tmp.path().join("workflows.sqlite3.v0.bak").exists());
    // Opening it again changes nothing.
    assert!(init(tmp.path()).status.success());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
}

#[test]
fn an_older_schema_is_replaced_by_a_new_database_with_a_copy_beside_it() {
    use tj_listener::sqlite::Store;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    drop(older(root, 4));
    assert!(init(root).status.success());
    let mut db = sql(root);
    assert_eq!(version(&mut db), CURRENT);
    assert!(!has_origin(&mut db));
    for table in ["launches", "deliveries", "items", "pr_waits"] {
        assert_eq!(count(&mut db, &format!("SELECT count(*) FROM {table}")), 0);
    }
    // The old schema's objects are gone, and the new baseline's own trigger and indexes exist.
    assert_eq!(
        count(
            &mut db,
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('pr_owner_changed','pr_closeout_once','launches_reference')"
        ),
        3
    );
    assert_eq!(
        count(&mut db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
    assert!(Store::open(root).unwrap().sessions().unwrap().is_empty());
    let mut copy = read_only(&root.join("workflows.sqlite3.v4.bak"));
    assert_eq!(version(&mut copy), 4);
    assert!(has_origin(&mut copy));
    assert_eq!(
        count(
            &mut copy,
            "SELECT count(*) FROM launches WHERE origin='agent-store'"
        ),
        1
    );
    assert_eq!(
        count(&mut copy, "SELECT count(*) FROM deliveries WHERE id='kept'"),
        1
    );
    assert_eq!(count(&mut copy, "SELECT count(*) FROM pr_waits"), 1);
    assert_eq!(
        count(
            &mut copy,
            "SELECT count(*) FROM items WHERE name='existing'"
        ),
        1
    );
}

#[test]
fn a_version_6_database_opened_by_two_processes_at_once_is_copied_and_rebuilt_with_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = sql(root);
    db.batch_execute(include_str!("fixtures/schema-v6.sql"))
        .unwrap();
    db.batch_execute(
        "INSERT INTO sessions(host,native_id,cwd,started_at) VALUES('codex','kept','/w','then');
         INSERT INTO reports(recorded_at,tj_version,command,output) VALUES('then','0.1.0','c','o');
         PRAGMA user_version=6;",
    )
    .unwrap();
    drop(db);
    thread::scope(|scope| {
        let a = scope.spawn(|| init(root));
        let b = scope.spawn(|| init(root));
        for run in [a, b] {
            let output = run.join().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    });
    let mut db = sql(root);
    assert_eq!(version(&mut db), CURRENT);
    assert_eq!(
        count(
            &mut db,
            "SELECT (SELECT count(*) FROM sessions) + (SELECT count(*) FROM reports)
                    + (SELECT count(*) FROM messages) + (SELECT count(*) FROM receipts)"
        ),
        0
    );
    let mut copy = read_only(&root.join("workflows.sqlite3.v6.bak"));
    assert_eq!(version(&mut copy), 6);
    assert_eq!(count(&mut copy, "SELECT count(*) FROM reports"), 1);
    assert_eq!(
        count(
            &mut copy,
            "SELECT count(*) FROM sessions WHERE native_id='kept'"
        ),
        1
    );
    assert_eq!(
        count(
            &mut copy,
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('messages','receipts')"
        ),
        0
    );
}

#[test]
fn a_database_that_cannot_be_copied_is_left_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = older(root, 4);
    // A folder in the copy's place keeps the copy from being moved there.
    fs::create_dir_all(root.join("workflows.sqlite3.v4.bak").join("taken")).unwrap();
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), 4);
    assert!(has_origin(&mut db));
    assert_eq!(count(&mut db, "SELECT count(*) FROM deliveries"), 1);
    fs::remove_dir_all(root.join("workflows.sqlite3.v4.bak")).unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
}

#[test]
fn concurrent_openers_of_a_large_older_database_keep_one_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = older(root, 2);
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
    assert_eq!(count(&mut copy, "SELECT count(*) FROM deliveries"), 2001);
    let mut db = sql(root);
    assert_eq!(version(&mut db), CURRENT);
    assert_eq!(count(&mut db, "SELECT count(*) FROM deliveries"), 0);
}

#[test]
fn an_empty_copy_left_by_an_interrupted_replacement_is_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    drop(older(root, 3));
    fs::write(root.join("workflows.sqlite3.v3.bak"), "").unwrap();
    fs::write(root.join("workflows.sqlite3.v3.bak.partial"), "torn").unwrap();
    assert!(init(root).status.success());
    let mut copy = open(&root.join("workflows.sqlite3.v3.bak"));
    assert_eq!(version(&mut copy), 3);
    assert_eq!(count(&mut copy, "SELECT count(*) FROM deliveries"), 1);
    assert!(!root.join("workflows.sqlite3.v3.bak.partial").exists());
}

#[test]
fn an_unversioned_database_in_an_older_layout_is_replaced_with_a_copy() {
    for older in [
        // Python's original items, keyed by name.
        "CREATE TABLE items(name TEXT PRIMARY KEY, thread TEXT NOT NULL);
         INSERT INTO items VALUES('kept','thread');",
        // Listener tables left at version 0.
        "CREATE TABLE items(id TEXT PRIMARY KEY, name TEXT);
         CREATE TABLE pr_waits(item TEXT PRIMARY KEY);
         INSERT INTO items VALUES('kept','kept');",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        sql(root).batch_execute(older).unwrap();
        assert!(init(root).status.success());
        let mut db = sql(root);
        assert_eq!(version(&mut db), CURRENT);
        assert_eq!(count(&mut db, "SELECT count(*) FROM items"), 0);
        let mut copy = read_only(&root.join("workflows.sqlite3.v0.bak"));
        assert_eq!(
            count(&mut copy, "SELECT count(*) FROM items WHERE name='kept'"),
            1
        );
    }
}

#[test]
fn a_newer_schema_is_refused_and_left_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = older(root, CURRENT + 1);
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), CURRENT + 1);
    assert!(has_origin(&mut db));
    assert_eq!(count(&mut db, "SELECT count(*) FROM deliveries"), 1);
}

#[test]
fn an_unknown_wait_condition_is_never_dispatched_or_closed() {
    use tj_listener::domain::owner::Host;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = with_wait(root);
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
fn signed_issue_numbers_reconcile_and_invalid_records_only_block_their_own_items() {
    use tj_listener::{
        domain::{
            forge::{Links, Oid, Pull, State},
            owner::Host,
        },
        sqlite::Store,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = with_wait(root);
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

    // Only invalid records remain, and a repeated scan is read-only.
    db.batch_execute("CREATE TRIGGER unchanged_diagnostic BEFORE UPDATE OF last_error ON pr_waits BEGIN SELECT RAISE(ABORT,'wrote an unchanged diagnostic'); END;").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(root)
        .arg("reconcile")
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

/// Wait until `done`, for at most ten seconds.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_watch_replacing_a_database_a_reader_holds_copies_it_once_and_frees_the_replacement_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut reader = older(root, 6);
    reader
        .batch_execute("BEGIN; SELECT * FROM deliveries")
        .unwrap();
    let copy = root.join("workflows.sqlite3.v6.bak");
    thread::scope(|scope| {
        let open = scope.spawn(|| Store::open_waiting(root, Duration::from_secs(60)).map(drop));
        wait_until("the copy", || copy.exists());
        let copied = fs::metadata(&copy).unwrap().modified().unwrap();
        // Another opener takes the replacement lock between the waiting store's tries.
        let lock = fs::File::open(root.join("workflows.sqlite3.replace.lock")).unwrap();
        wait_until("the replacement lock", || lock.try_lock().is_ok());
        lock.unlock().unwrap();
        // Several tries later the reader still refuses the commit, and the copy is the first.
        thread::sleep(Duration::from_secs(6));
        let latest = fs::metadata(&copy).unwrap().modified().unwrap();
        let gave_up = open.is_finished();
        reader.batch_execute("COMMIT").unwrap();
        open.join().unwrap().unwrap();
        assert!(!gave_up, "the open returned with the database locked");
        assert_eq!(latest, copied);
    });
    assert_eq!(version(&mut reader), CURRENT);
}
