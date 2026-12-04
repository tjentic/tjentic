use super::{ISSUE, MERGE, PR, SHA, THREAD, open, read_only, sql};
use diesel::{
    Connection, RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Bool, Text},
    sqlite::SqliteConnection,
};
use std::{fs, path::Path, process::Command, thread};
use tj_listener::processes::Table;

/// The schema version this build records.
const CURRENT: i64 = 8;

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
    assert!(
        Store::open(root, &Table)
            .unwrap()
            .sessions()
            .unwrap()
            .is_empty()
    );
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
fn a_version_6_database_opened_by_two_processes_at_once_is_copied_and_replaced() {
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
    use tj_listener::{domain::owner::Host, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = with_wait(root);
    db.batch_execute("UPDATE pr_waits SET condition='unrecognised'")
        .unwrap();
    db.batch_execute("UPDATE pr_decisions SET delivery='pending'")
        .unwrap();
    let mut store = Store::open(root, &Table).unwrap();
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

    let mut store = Store::open(root, &Table).unwrap();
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
            State::Merged {
                commit: Oid::parse(MERGE).unwrap(),
                at: chrono::DateTime::UNIX_EPOCH,
            },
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

// Sessions and launches in a version 7 database, the last before launches recorded endings.
const ENDED: &str = "019a0000-0000-7000-8000-00000000e001";
const RUNNING: &str = "019a0000-0000-7000-8000-00000000e002";
const KILLED: &str = "019a0000-0000-7000-8000-00000000e003";
const TAKEN: &str = "019a0000-0000-7000-8000-00000000e004";
const ENDED_LAUNCH: &str = "019a0000-0000-7000-8000-00000000f001";
const RUNNING_LAUNCH: &str = "019a0000-0000-7000-8000-00000000f002";
const KILLED_LAUNCH: &str = "019a0000-0000-7000-8000-00000000f003";
const DETACHED_LAUNCH: &str = "019a0000-0000-7000-8000-00000000f004";
const TAKING_LAUNCH: &str = "019a0000-0000-7000-8000-00000000f005";

/// Python's tables, as its own first use creates them.
const PYTHON: &str = include_str!("../../../src/tjentic/workflows/schema.sql");

/// A version 7 database built from that build's real schema. It holds Python's records, a session
/// whose launch ended `closed`, one whose launch runs in this test's process, one whose
/// launcher was killed before the upgrade, and one that ended `closed` after taking over from a
/// launch whose launcher was killed, which a takeover leaves detached and unended. It also holds
/// a tracker link, a worktree claim, takeovers, a report and a message.
fn version_7(root: &Path) -> SqliteConnection {
    use tj_listener::domain::session::Wrapper;
    fs::create_dir_all(root).unwrap();
    let mut db = sql(root);
    db.batch_execute(include_str!("fixtures/schema-v7.sql"))
        .unwrap();
    let running = Wrapper::running(std::process::id(), &Table)
        .unwrap()
        .unwrap();
    let started = running
        .started_at()
        .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
    let mut gone = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--help")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let killed = gone.id();
    gone.wait().unwrap();
    db.batch_execute(&format!(
        "INSERT INTO deliveries(id,thread,directory,prompt,state) VALUES('kept','{THREAD}','/w','review','done');
         INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host)
             VALUES('one','existing','t','/w','/w','/w/.git','[]','assigned','codex');
         INSERT INTO tracker_references(id,provider,scope,native_id)
             VALUES(1,'github','github.com/paper/widget','7');
         INSERT INTO sessions(id,host,native_id,cwd,wrapper_pid,wrapper_started_at,launch_id,
                              started_at,ended_at,end_reason) VALUES
             (1,'claude','{ENDED}','/w',1,'2026-11-01T00:00:00Z','{ENDED_LAUNCH}',
              '2026-11-01T00:00:00Z','2026-11-01T01:00:00Z','closed'),
             (2,'claude','{RUNNING}','/w',{pid},'{started}','{RUNNING_LAUNCH}',
              '2026-11-01T00:00:00Z',NULL,NULL),
             (3,'codex','{KILLED}','/w',{killed},'2026-11-01T00:00:00Z','{KILLED_LAUNCH}',
              '2026-11-01T00:00:00Z',NULL,NULL),
             (4,'claude','{TAKEN}','/w',1,'2026-11-01T00:00:00Z','{TAKING_LAUNCH}',
              '2026-11-01T00:00:00Z','2026-11-01T02:00:00Z','closed');
         INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,
                              session,ended_at,end_reason,open) VALUES
             ('{ENDED_LAUNCH}','claude','/w',1,'2026-11-01T00:00:00Z','2026-11-01T00:00:00Z',
              1,'2026-11-01T01:00:00Z','closed',0),
             ('{RUNNING_LAUNCH}','claude','/w',{pid},'{started}','2026-11-01T00:00:00Z',
              2,NULL,NULL,1),
             ('{KILLED_LAUNCH}','codex','/w',{killed},'2026-11-01T00:00:00Z',
              '2026-11-01T00:00:00Z',3,NULL,NULL,1),
             ('{DETACHED_LAUNCH}','claude','/w',1,'2026-11-01T00:00:00Z','2026-11-01T00:00:00Z',
              4,NULL,NULL,0),
             ('{TAKING_LAUNCH}','claude','/w',1,'2026-11-01T00:00:00Z','2026-11-01T01:00:00Z',
              4,'2026-11-01T02:00:00Z','closed',0);
         INSERT INTO session_links VALUES(2,1,'owner','2026-11-01T00:00:00Z');
         INSERT INTO session_resumes VALUES(2,'{ENDED_LAUNCH}','{RUNNING_LAUNCH}'),
             (4,'{DETACHED_LAUNCH}','{TAKING_LAUNCH}');
         INSERT INTO worktree_claims VALUES('/w',2,'{RUNNING_LAUNCH}','2026-11-01T00:00:00Z');
         INSERT INTO reports(recorded_at,tj_version,command,output)
             VALUES('2026-11-01T00:00:00Z','0.1.0','c','o');
         INSERT INTO messages(id,host,native_id,body)
             VALUES('019a0000-0000-7000-8000-00000000d001','claude','{RUNNING}','hello');
         PRAGMA user_version=7;",
        pid = running.pid(),
    ))
    .unwrap();
    db
}

/// Each table's columns, indexes, triggers and views, and each foreign key, as `SQLite` reports
/// them.
fn shape(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>(
        "SELECT m.name || '.' || p.cid || ' ' || p.name || ' ' || p.type || ' ' || p.\"notnull\"
                || ' ' || ifnull(p.dflt_value, '-') || ' ' || p.pk
         FROM sqlite_schema m, pragma_table_xinfo(m.name) p WHERE m.type='table'
         UNION ALL
         SELECT m.name || ' -> ' || f.\"table\" || '(' || ifnull(f.\"to\", '') || ') ' || f.\"from\"
         FROM sqlite_schema m, pragma_foreign_key_list(m.name) f WHERE m.type='table'
         UNION ALL
         SELECT type || ' ' || name || ' on ' || tbl_name FROM sqlite_schema
         WHERE type IN ('index','trigger','view') AND name NOT GLOB 'sqlite_*'
         ORDER BY 1",
    )
    .load(db)
    .unwrap()
}

/// The text of each of Python's tables and indexes.
fn python_schema(db: &mut SqliteConnection) -> Vec<String> {
    let mut python = SqliteConnection::establish(":memory:").unwrap();
    python.batch_execute(PYTHON).unwrap();
    let names: Vec<String> = dsl::sql::<Text>(
        "SELECT name FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name",
    )
    .load(&mut python)
    .unwrap();
    names
        .iter()
        .map(|name| {
            dsl::sql::<Text>("SELECT sql FROM sqlite_schema WHERE name=")
                .bind::<Text, _>(name)
                .get_result(db)
                .unwrap()
        })
        .collect()
}

fn end(root: &Path, launch: &str, ending: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(root)
        .args(["sessions", "end", "--launch-id", launch, "--reason", ending])
        .output()
        .unwrap()
}

#[test]
fn a_version_7_database_is_upgraded_in_place_keeping_its_sessions_and_launches() {
    use tj_listener::{
        domain::session::ending::{Stop, Tab},
        sqlite::Store,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_7(root);
    let python = python_schema(&mut db);
    let output = init(root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(version(&mut db), CURRENT);
    // Every record stays, apart from the retired claims.
    assert_eq!(
        count(
            &mut db,
            "SELECT (SELECT count(*) FROM sessions) * 1000 + (SELECT count(*) FROM launches) * 100
                    + (SELECT count(*) FROM session_links) * 10 + (SELECT count(*) FROM session_resumes)"
        ),
        4512
    );
    for kept in [
        "SELECT count(*) FROM deliveries WHERE id='kept'",
        "SELECT count(*) FROM items WHERE name='existing'",
        "SELECT count(*) FROM reports",
        "SELECT count(*) FROM messages WHERE body='hello'",
    ] {
        assert_eq!(count(&mut db, kept), 1, "{kept}");
    }
    assert_eq!(python_schema(&mut db), python);
    assert_eq!(
        count(
            &mut db,
            "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'worktree_claims*'"
        ),
        0
    );
    // An ended session's work is unknown, even with a detached launch left unended by a
    // takeover; one still running belongs to the cutover.
    let work: Vec<String> = dsl::sql::<Text>("SELECT work FROM sessions ORDER BY id")
        .load(&mut db)
        .unwrap();
    assert_eq!(work, ["unknown", "untracked", "untracked", "unknown"]);
    assert_eq!(
        count(
            &mut db,
            "SELECT count(*) FROM launches WHERE cutover = (ended_at IS NULL)"
        ),
        5
    );
    #[cfg(target_os = "linux")]
    {
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
        let filled: Vec<String> = dsl::sql::<Text>(
            "SELECT l.launch_id FROM launches l JOIN sessions s ON s.id=l.session
             WHERE l.wrapper_boot_id IS NOT NULL AND s.wrapper_boot_id=l.wrapper_boot_id
             AND s.wrapper_start_ticks=l.wrapper_start_ticks AND l.wrapper_boot_id=",
        )
        .bind::<Text, _>(boot.trim())
        .load(&mut db)
        .unwrap();
        assert_eq!(filled, [RUNNING_LAUNCH]);
    }
    assert_eq!(
        count(&mut db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
    let copy_version = version(&mut read_only(&root.join("workflows.sqlite3.v7.bak")));
    assert_eq!(copy_version, 7);
    assert_eq!(
        count(
            &mut read_only(&root.join("workflows.sqlite3.v7.bak")),
            "SELECT count(*) FROM worktree_claims"
        ),
        1
    );

    let tab = |launch: &str| {
        Store::open(root, &Table)
            .unwrap()
            .launch(launch.parse().unwrap())
            .unwrap()
            .unwrap()
            .tab(&Table)
            .unwrap()
    };
    assert_eq!(tab(ENDED_LAUNCH), Some(Tab::Unknown));
    assert_eq!(tab(RUNNING_LAUNCH), Some(Tab::Open));
    assert_eq!(tab(KILLED_LAUNCH), Some(Tab::Stopped(Stop::Lost)));
    // Its old launcher ends the running one `closed`, which reads as stopped while open.
    let ended = end(root, RUNNING_LAUNCH, "closed");
    assert!(
        ended.status.success(),
        "{}",
        String::from_utf8_lossy(&ended.stderr)
    );
    assert_eq!(tab(RUNNING_LAUNCH), Some(Tab::Stopped(Stop::Cutover)));
    let sessions = Store::open(root, &Table).unwrap().sessions().unwrap();
    assert_eq!(sessions.len(), 4);
}

#[test]
fn an_upgraded_database_has_the_shape_of_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let upgraded = tmp.path().join("upgraded");
    let built = tmp.path().join("built");
    drop(version_7(&upgraded));
    assert!(init(&upgraded).status.success());
    assert!(init(&built).status.success());
    assert_eq!(shape(&mut sql(&upgraded)), shape(&mut sql(&built)));
}

/// Each table's CHECK constraints as `SQLite` stores them in its `CREATE TABLE` text, without
/// whitespace, so a column the upgrade added compares equal to the same column in a new table.
fn checks(db: &mut SqliteConnection) -> Vec<String> {
    let tables: Vec<(String, String)> = dsl::sql::<(Text, Text)>(
        "SELECT name, sql FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*'",
    )
    .load(db)
    .unwrap();
    let mut found = Vec::new();
    for (table, text) in tables {
        let mut rest = text.as_str();
        while let Some(at) = rest.find("CHECK") {
            rest = &rest[at + "CHECK".len()..];
            let opened = rest
                .find('(')
                .expect("a CHECK is followed by its condition");
            let mut depth = 0;
            let mut condition = String::new();
            for (offset, character) in rest[opened..].char_indices() {
                depth += match character {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                if !character.is_whitespace() {
                    condition.push(character);
                }
                if depth == 0 {
                    rest = &rest[opened + offset + 1..];
                    break;
                }
            }
            found.push(format!("{table}: {condition}"));
        }
    }
    found.sort();
    found
}

#[test]
fn an_upgraded_database_has_the_check_constraints_of_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let upgraded = tmp.path().join("upgraded");
    let built = tmp.path().join("built");
    drop(version_7(&upgraded));
    assert!(init(&upgraded).status.success());
    assert!(init(&built).status.success());
    let built_checks = checks(&mut sql(&built));
    assert!(
        built_checks
            .iter()
            .any(|check| check.starts_with("work_events: "))
    );
    assert_eq!(checks(&mut sql(&upgraded)), built_checks);
}

/// Rows that meet every constraint, and the same rows with one value that breaks a CHECK version
/// 8 added. The test turns foreign keys off, so no row needs another.
const NEW_CHECKS: &[(&str, &str, &str)] = &[
    (
        "INSERT INTO sessions(host,native_id,cwd,wrapper_pid,wrapper_started_at,started_at,
                              wrapper_boot_id,wrapper_start_ticks)",
        "VALUES('claude','c1','/w',1,'t','t','boot',7)",
        "VALUES('claude','c1','/w',1,'t','t','boot',NULL)",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,wrapper_boot_id,wrapper_start_ticks)",
        "VALUES('claude','c2','/w','t',NULL,NULL)",
        "VALUES('claude','c2','/w','t','boot',7)",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work)",
        "VALUES('claude','c3','/w','t','unfinished')",
        "VALUES('claude','c3','/w','t','done')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_head,finished_at)",
        "VALUES('claude','c4','/w','t','finished','merged','abc','t')",
        "VALUES('claude','c4','/w','t','finished',NULL,NULL,NULL)",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_head,finished_at)",
        "VALUES('claude','c5','/w','t','finished','merged','abc','t')",
        "VALUES('claude','c5','/w','t','finished','abandoned',NULL,'t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_item,finished_at)",
        "VALUES('claude','c6','/w','t','finished','item-closed',1,'t')",
        "VALUES('claude','c6','/w','t','finished','item-closed',NULL,'t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_head,finished_at)",
        "VALUES('claude','c7','/w','t','finished','merged','abc','t')",
        "VALUES('claude','c7','/w','t','finished','merged',NULL,'t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,declarer,finished_at)",
        "VALUES('claude','c8','/w','t','finished','declared','you','t')",
        "VALUES('claude','c8','/w','t','finished','declared',NULL,'t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,declarer,finished_at)",
        "VALUES('claude','c9','/w','t','finished','declared','agent','t')",
        "VALUES('claude','c9','/w','t','finished','declared','tj','t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_head,summary,
                              finished_at)",
        "VALUES('claude','c10','/w','t','finished','merged','abc',NULL,'t')",
        "VALUES('claude','c10','/w','t','finished','merged','abc','done','t')",
    ),
    (
        "INSERT INTO sessions(host,native_id,cwd,started_at,work,outcome,outcome_head,finished_at)",
        "VALUES('claude','c11','/w','t','finished','merged','abc','t')",
        "VALUES('claude','c11','/w','t','finished','merged','abc',NULL)",
    ),
    (
        "INSERT INTO session_links(session,reference,role,linked_at,item_was_open)",
        "VALUES(90,1,'owner','t',1)",
        "VALUES(90,1,'owner','t',2)",
    ),
    (
        "INSERT INTO session_links(session,reference,role,linked_at,item_open)",
        "VALUES(90,1,'owner','t',0)",
        "VALUES(90,1,'owner','t',2)",
    ),
    (
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,
                              wrapper_boot_id,wrapper_start_ticks)",
        "VALUES('l1','claude','/w',1,'t','t','boot',7)",
        "VALUES('l1','claude','/w',1,'t','t',NULL,7)",
    ),
    (
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,cutover)",
        "VALUES('l2','claude','/w',1,'t','t',1)",
        "VALUES('l2','claude','/w',1,'t','t',2)",
    ),
    (
        "INSERT INTO worktrees(path,git_dir,git_dir_created_at,common_dir,seen_at,head_log_at,
                               head_log_oid)",
        "VALUES('/w','/w/.git','t','/w/.git','t','t','abc')",
        "VALUES('/w','/w/.git','t','/w/.git','t','t',NULL)",
    ),
    (
        "INSERT INTO session_commits(session,checkout,oid,committed_at,shared,recorded_at)",
        "VALUES(90,1,'abc','t',0,'t')",
        "VALUES(90,1,'abc','t',2,'t')",
    ),
    (
        "INSERT INTO session_pulls(session,repository,number,link,oid,linked_at)",
        "VALUES(90,'paper/widget',1,'pull-request',NULL,'t')",
        "VALUES(90,'paper/widget',0,'pull-request',NULL,'t')",
    ),
    (
        "INSERT INTO session_pulls(session,repository,number,link,oid,linked_at)",
        "VALUES(90,'paper/widget',2,'watch-pull-request',NULL,'t')",
        "VALUES(90,'paper/widget',2,'merged',NULL,'t')",
    ),
    (
        "INSERT INTO session_pulls(session,repository,number,link,oid,linked_at)",
        "VALUES(90,'paper/widget',3,'corroborated','abc','t')",
        "VALUES(90,'paper/widget',3,'corroborated',NULL,'t')",
    ),
    (
        "INSERT INTO work_events(session,kind,recorded_at)",
        "VALUES(90,'reopened','t')",
        "VALUES(90,'closed','t')",
    ),
    (
        "INSERT INTO work_events(session,kind,recorded_at,session_received_at)",
        "VALUES(90,'finished','t','t')",
        "VALUES(90,'reopened','t','t')",
    ),
];

#[test]
fn each_check_version_8_added_refuses_a_row_that_breaks_it_on_a_new_and_an_upgraded_database() {
    let tmp = tempfile::tempdir().unwrap();
    let upgraded = tmp.path().join("upgraded");
    let built = tmp.path().join("built");
    drop(version_7(&upgraded));
    assert!(init(&upgraded).status.success());
    assert!(init(&built).status.success());
    for root in [&upgraded, &built] {
        let mut db = sql(root);
        db.batch_execute("PRAGMA foreign_keys=OFF").unwrap();
        for (insert, valid, broken) in NEW_CHECKS {
            db.batch_execute(&format!(
                "SAVEPOINT row; {insert} {valid}; ROLLBACK TO row; RELEASE row"
            ))
            .unwrap_or_else(|error| panic!("{insert} {valid} in {}: {error}", root.display()));
            let refused = db
                .batch_execute(&format!("{insert} {broken}"))
                .expect_err(&format!("{insert} {broken} in {}", root.display()));
            assert!(
                refused.to_string().contains("CHECK constraint failed"),
                "{insert} {broken}: {refused}"
            );
        }
    }
}

#[test]
fn a_failed_upgrade_leaves_version_7_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut db = version_7(root);
    // A table in the way of one the upgrade creates makes it fail after it changed others.
    db.batch_execute("CREATE TABLE session_pulls(taken TEXT)")
        .unwrap();
    let before = shape(&mut db);
    assert!(!init(root).status.success());
    assert_eq!(version(&mut db), 7);
    assert_eq!(shape(&mut db), before);
    assert_eq!(count(&mut db, "SELECT count(*) FROM worktree_claims"), 1);
    assert_eq!(count(&mut db, "SELECT count(*) FROM sessions"), 4);
    db.batch_execute("DROP TABLE session_pulls").unwrap();
    assert!(init(root).status.success());
    assert_eq!(version(&mut db), CURRENT);
    assert_eq!(count(&mut db, "SELECT count(*) FROM sessions"), 4);
}

#[test]
fn concurrent_openers_upgrade_a_version_7_database_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    drop(version_7(root));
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
    let mut db = sql(root);
    assert_eq!(version(&mut db), CURRENT);
    assert_eq!(count(&mut db, "SELECT count(*) FROM sessions"), 4);
    assert_eq!(
        count(&mut db, "SELECT count(*) FROM launches WHERE cutover"),
        3
    );
    assert_eq!(
        version(&mut read_only(&root.join("workflows.sqlite3.v7.bak"))),
        7
    );
}
