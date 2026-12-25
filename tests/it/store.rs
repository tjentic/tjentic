//! The store's lifecycle against real `SQLite` files: built from the migrations, updated from an
//! earlier build's, which is sealed, refused when newer, and opened by several processes at once.

use super::{
    ISSUE, MERGE, PR, SHA, THREAD, open, read_only, sql,
    stores::{self, Older},
};
use diesel::{
    RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Bool, Text},
    sqlite::SqliteConnection,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Barrier, mpsc},
    thread,
    time::Duration,
};
use tj::sqlite::{OpenError, StorageError, Store};

/// The baseline's tables, by name, with Diesel's record of the migrations it applied.
const TABLES: [&str; 25] = [
    "__diesel_schema_migrations",
    "copies",
    "copy_files",
    "item_requests",
    "items",
    "lane_decisions",
    "launches",
    "loaded",
    "marketplace",
    "messages",
    "offers",
    "pr_decisions",
    "pr_waits",
    "process_groups",
    "receipts",
    "recipient_launches",
    "reports",
    "session_links",
    "session_resumes",
    "sessions",
    "tracker_references",
    "transfers",
    "trusted_folders",
    "worktree_claims",
    "worktree_ids",
];

/// The tables the migrations since the baseline added.
const ADDED: [&str; 2] = ["judgements", "restarts"];

/// What a session of an earlier build is told once its store is sealed.
const MESSAGE: &str =
    "tj was updated: restart this session with tj recover, or update this tj if it is older";

fn init(root: &Path) -> std::process::Output {
    super::tj_at(root).arg("init").output().unwrap()
}

fn tables(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
    )
    .load(db)
    .unwrap()
}

fn versions(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>("SELECT version FROM __diesel_schema_migrations ORDER BY version")
        .load(db)
        .unwrap()
}

fn count(db: &mut SqliteConnection, query: &str) -> i64 {
    dsl::sql::<BigInt>(query).get_result(db).unwrap()
}

/// The copies of a store beside it.
fn copies(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("store"))
                && path.extension().is_some_and(|extension| extension == "bak")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_fresh_state_folder_gets_exactly_tj_s_tables_and_never_touches_workflows_sqlite3() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    // The database an earlier TJ left in the same folder.
    let earlier = root.join("workflows.sqlite3");
    let mut legacy = open(&earlier);
    legacy
        .batch_execute("CREATE TABLE items(id TEXT PRIMARY KEY); INSERT INTO items VALUES('mine');")
        .unwrap();
    drop(legacy);
    let before = fs::read(&earlier).unwrap();
    let modified = fs::metadata(&earlier).unwrap().modified().unwrap();

    let output = init(root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut db = read_only(&own(root));
    let mut expected = [&TABLES[..], &ADDED].concat();
    expected.sort_unstable();
    assert_eq!(tables(&mut db), expected);
    assert_eq!(count(&mut db, "SELECT count(*) FROM reports"), 0);
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    assert_eq!(fs::read(&earlier).unwrap(), before);
    assert_eq!(
        fs::metadata(&earlier).unwrap().modified().unwrap(),
        modified
    );
    for suffix in ["-journal", "-wal", "-shm"] {
        assert!(!root.join(format!("workflows.sqlite3{suffix}")).exists());
    }
}

#[test]
fn a_store_from_a_newer_build_is_refused_by_its_version_and_left_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    assert!(init(root).status.success());
    let mut db = sql(root);
    db.batch_execute(
        "INSERT INTO __diesel_schema_migrations(version) VALUES('99990101000000');
         INSERT INTO trusted_folders VALUES('/profile','/folder',1,'2026-12-04T00:00:00Z');",
    )
    .unwrap();

    let refused = Store::open(root).err().unwrap();
    assert!(
        matches!(&refused, OpenError::Newer(version) if version.to_string() == "99990101000000")
    );
    assert!(refused.to_string().contains("99990101000000"), "{refused}");
    assert_eq!(count(&mut db, "SELECT count(*) FROM trusted_folders"), 1);
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    let output = init(root);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("99990101000000"));
}

/// This build's store in `root`.
fn own(root: &Path) -> PathBuf {
    super::store_file(root)
}

/// The backup of the first store an update left in `root`.
fn backup(root: &Path) -> PathBuf {
    let [backup] = copies(root).try_into().unwrap();
    backup
}

/// Every object of a store but Diesel's record, as SQL.
fn schema(db: &mut SqliteConnection) -> Vec<String> {
    dsl::sql::<Text>(
        "SELECT type || ' ' || name || ' ' || coalesce(sql, '') FROM sqlite_schema \
         WHERE name <> '__diesel_schema_migrations' ORDER BY type, name",
    )
    .load(db)
    .unwrap()
}

/// The records of `root`'s own store are those of the copy taken of the store before it, apart
/// from requests to create tracker items, and so are the numbers it won't use again.
fn assert_holds_every_row(root: &Path) {
    let mut db = open(&own(root));
    sql_query("ATTACH ? AS old")
        .bind::<Text, _>(backup(root).to_str().unwrap())
        .execute(&mut db)
        .unwrap();
    for table in TABLES
        .into_iter()
        .filter(|table| !matches!(*table, "item_requests" | "__diesel_schema_migrations"))
        .chain(["sqlite_sequence"])
    {
        assert!(
            count(&mut db, &format!("SELECT count(*) FROM old.{table}")) > 0,
            "{table} had no row to keep"
        );
        for (from, to) in [("old", "main"), ("main", "old")] {
            assert_eq!(
                count(
                    &mut db,
                    &format!(
                        "SELECT count(*) FROM (SELECT * FROM {from}.{table} EXCEPT SELECT * FROM {to}.{table})"
                    )
                ),
                0,
                "{table}: rows of {from} that {to} lacks"
            );
        }
    }
    assert_eq!(count(&mut db, "SELECT count(*) FROM old.item_requests"), 1);
    assert_eq!(count(&mut db, "SELECT count(*) FROM item_requests"), 0);
}

#[test]
fn a_store_of_5_dec_keeps_every_row_but_item_requests_while_a_session_has_it_open() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    older.db.batch_execute(stores::ROWS).unwrap();
    // A wait is read back only when its owner's profile is a full path on this system.
    sql_query("UPDATE pr_waits SET profile = ?")
        .bind::<Text, _>(tmp.path().to_str().unwrap())
        .execute(&mut older.db)
        .unwrap();
    // A row the old store holds only in its log, since this connection never checkpoints.
    older
        .db
        .batch_execute(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
             INSERT INTO trusted_folders VALUES('/profile','/log',1,'2026-12-08T09:00:00Z');",
        )
        .unwrap();

    let mut store = Store::open(root).unwrap();

    assert!(store.was_updated());
    assert_holds_every_row(root);
    assert_eq!(store.waits().unwrap().len(), 1);
    assert_eq!(versions(&mut read_only(&backup(root))), ["20261205000000"]);
    assert!(!Store::open(root).unwrap().was_updated());
}

#[test]
fn each_earlier_schema_reaches_the_one_a_new_store_has() {
    let tmp = tempfile::tempdir().unwrap();
    let fresh = &tmp.path().join("fresh");
    Store::open(fresh).unwrap();
    let mut fresh = read_only(&own(fresh));
    let baseline = include_str!("../../migrations/2026-12-20-000000_baseline/up.sql");
    for (version, schema_then) in [
        ("20261205000000", stores::DECEMBER_5),
        ("20261220000000", baseline),
    ] {
        let root = &tmp.path().join(version);
        let _older = Older::built(root, &[version], schema_then);

        Store::open(root).unwrap();

        let mut db = read_only(&own(root));
        assert_eq!(schema(&mut db), schema(&mut fresh), "{version}");
        assert_eq!(versions(&mut db), versions(&mut fresh), "{version}");
    }
}

#[test]
fn a_connection_opened_before_the_update_is_refused_every_write_saying_why() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    older.db.batch_execute(stores::ROWS).unwrap();
    Store::open(root).unwrap();

    // What a listening `tj watch` of that build reads every second.
    let refused = older.db.batch_execute("SELECT * FROM pr_waits");
    assert!(refused.unwrap_err().to_string().contains(MESSAGE));
    for table in TABLES
        .into_iter()
        .filter(|table| *table != "__diesel_schema_migrations")
    {
        for write in [
            format!("INSERT INTO {table} SELECT * FROM {table}"),
            format!("UPDATE {table} SET rowid = rowid"),
            format!("DELETE FROM {table}"),
        ] {
            let refused = older.db.batch_execute(&write).unwrap_err().to_string();
            assert!(refused.contains(MESSAGE), "{write}: {refused}");
        }
    }
}

/// What a build from 20 to 25 Dec does with a store of an earlier baseline once it has decided to
/// reset it: takes the store's lock alone, looks again, and resets what still isn't newer.
fn a_reset_is_refused(root: &Path) -> bool {
    let lock = fs::File::options()
        .write(true)
        .open(root.join("store.sqlite3.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let newest = versions(&mut open(&root.join(stores::FIRST)))
        .pop()
        .unwrap();
    newest.as_str() > "20261220000000"
}

#[test]
fn an_older_build_refuses_the_sealed_store_even_when_it_was_about_to_reset_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    older.db.batch_execute(stores::ROWS).unwrap();
    // That build has the lock to itself: it is about to look at the store again.
    older.lock.unlock().unwrap();
    older.lock.lock().unwrap();

    thread::scope(|scope| {
        let updating = scope.spawn(|| Store::open(root).map(drop));
        thread::sleep(Duration::from_millis(500));
        assert!(!updating.is_finished(), "it updated a store being reset");
        assert!(!stores::is_sealed(root));
        older.lock.unlock().unwrap();
        updating.join().unwrap().unwrap();
    });

    assert!(a_reset_is_refused(root));
    let kept = count(&mut older.db, "SELECT count(*) FROM reports");
    assert_eq!(kept, 1);
}

#[test]
fn a_write_that_succeeds_during_an_update_is_never_lost() {
    for _ in 0..3 {
        let root = tempfile::tempdir().unwrap();
        let older = stores::Older::december_5(root.path());
        let (writing, written) = mpsc::channel();
        let kept = thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let mut db = older.db;
                db.set_busy_timeout(Duration::from_secs(10));
                let mut kept = 0;
                loop {
                    match db.batch_execute(
                        "INSERT INTO reports(recorded_at, tj_version, command, output)
                         VALUES('2026-12-25T00:00:00Z', '0', 'x', 'x')",
                    ) {
                        Ok(()) => kept += 1,
                        Err(error) => {
                            assert!(error.to_string().contains(MESSAGE), "{error}");
                            return kept;
                        }
                    }
                    // The update has given up.
                    if writing.send(()).is_err() {
                        return kept;
                    }
                    // SQLite gives a waiting writer no turn, so leave the update a gap to lock in.
                    thread::sleep(Duration::from_millis(2));
                }
            });
            written.recv().unwrap();
            let updated = Store::open(root.path());
            drop(written);
            updated.unwrap();
            writer.join().unwrap()
        });

        let moved: i64 = dsl::sql::<BigInt>("SELECT count(*) FROM reports")
            .get_result(&mut sql(root.path()))
            .unwrap();
        assert_eq!(moved, kept);
    }
}

#[test]
fn an_update_stopped_before_the_seal_is_done_again() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    older.db.batch_execute(stores::ROWS).unwrap();
    // The copies it had begun, one with the journal of a migration cut short.
    let draft = format!("{}.draft", own(root).display());
    fs::write(&draft, "not a database").unwrap();
    fs::write(format!("{draft}-journal"), "not a journal").unwrap();
    let partial = root.join("store.sqlite3.20261205000000.20261225T000000.000000Z.bak.partial");
    fs::write(&partial, "not a database").unwrap();

    Store::open(root).unwrap();

    assert_holds_every_row(root);
    assert_eq!(leftovers(root), Vec::<PathBuf>::new());
}

#[test]
fn an_update_stopped_after_the_seal_is_finished_by_the_next_tj() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    older.db.batch_execute(stores::ROWS).unwrap();
    Store::open(root).unwrap();
    let unnamed = |path: PathBuf, suffix: &str| {
        fs::rename(&path, format!("{}{suffix}", path.display())).unwrap();
    };
    unnamed(own(root), ".draft");
    unnamed(backup(root), ".partial");

    let store = Store::open(root).unwrap();

    // Whoever finishes it starts the runtime and names the sessions, as who updates it does.
    assert!(store.was_updated());
    assert_holds_every_row(root);
    assert_eq!(leftovers(root), Vec::<PathBuf>::new());
}

/// The files of an unfinished update in `root`.
fn leftovers(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.to_str().unwrap();
            name.contains(".draft") || name.contains(".partial")
        })
        .collect()
}

#[test]
fn a_store_whose_copy_cannot_be_written_stays_in_use() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let mut older = Older::december_5(root);
    // A folder where the copy goes, which a file can't replace.
    let draft = PathBuf::from(format!("{}.draft", own(root).display()));
    fs::create_dir(&draft).unwrap();

    let refused = Store::open(root).err().unwrap();

    assert!(
        matches!(&refused, OpenError::Upgrade { from, .. } if from.to_string() == "20261205000000"),
        "{refused}"
    );
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    older.db.batch_execute(stores::ROWS).unwrap();
    fs::remove_dir(&draft).unwrap();
    Store::open(root).unwrap();
    assert_holds_every_row(root);
}

#[test]
fn a_store_with_a_migration_this_build_lacks_is_refused_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let baseline = include_str!("../../migrations/2026-12-20-000000_baseline/up.sql");
    let mut older = Older::built(root, &["20261220000000", "20261221000000"], baseline);

    let refused = Store::open(root).err().unwrap();

    assert!(refused.to_string().contains("20261221000000"), "{refused}");
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    older
        .db
        .batch_execute(
            "INSERT INTO trusted_folders VALUES('/profile','/folder',1,'2026-12-08T09:00:00Z')",
        )
        .unwrap();
}

#[test]
fn a_store_a_later_build_sealed_is_refused_and_its_backup_named_once_that_build_s_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    let _older = Older::december_5(root);
    Store::open(root).unwrap();
    // A later build has moved this build's store on.
    let later = root.join("store-20270101000000-0badcafe.sqlite3");
    fs::write(&later, "").unwrap();
    sql(root)
        .batch_execute("INSERT INTO __diesel_schema_migrations(version) VALUES('moved to store-20270101000000-0badcafe.sqlite3 (restart this session)')")
        .unwrap();

    let refused = Store::open(root).err().unwrap();
    assert!(
        matches!(refused, OpenError::Storage(StorageError::Replaced(_))),
        "{refused}"
    );

    // Its own store gone, the older one can't be updated a second time: its records moved.
    fs::remove_file(own(root)).unwrap();
    fs::remove_file(&later).unwrap();
    let refused = Store::open(root).err().unwrap().to_string();
    assert!(
        refused.contains(backup(root).to_str().unwrap()),
        "{refused}"
    );
}

#[test]
fn processes_that_start_together_make_one_store() {
    for from_older in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = &super::state(tmp.path());
        let _older = from_older.then(|| {
            let mut older = Older::december_5(root);
            older.db.batch_execute(stores::ROWS).unwrap();
            older
        });
        let barrier = Barrier::new(6);
        let updated = thread::scope(|scope| {
            let openers: Vec<_> = (0..6)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        Store::open(root).unwrap().was_updated()
                    })
                })
                .collect();
            openers
                .into_iter()
                .map(|opener| usize::from(opener.join().unwrap()))
                .sum::<usize>()
        });

        assert_eq!(updated, usize::from(from_older));
        assert_eq!(copies(root).len(), usize::from(from_older));
        if from_older {
            assert_holds_every_row(root);
        }
    }
}

/// A store at this baseline holding one workflow item, its merge wait and a review decision whose
/// delivery is unknown.
fn with_wait(root: &Path) -> SqliteConnection {
    assert!(init(root).status.success());
    let mut db = sql(root);
    let directory = root.to_str().unwrap();
    sql_query("INSERT INTO items(id,name,thread,worktree,git_dir,host) VALUES('one','existing',?1,?2,?3,'codex')")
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

#[test]
fn an_unknown_wait_condition_is_never_dispatched_or_closed() {
    use tj::{domain::client::Client, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = with_wait(root);
    db.batch_execute("UPDATE pr_waits SET condition='unrecognised'")
        .unwrap();
    db.batch_execute("UPDATE pr_decisions SET delivery='pending'")
        .unwrap();
    let mut store = Store::open(root).unwrap();
    assert!(store.notices(Client::Codex, None).unwrap().is_empty());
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
        "INSERT INTO items(id,name,thread,worktree,git_dir,host)
         SELECT ?1,?1,thread,worktree,git_dir,host FROM items WHERE id='one'",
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
fn signed_issue_numbers_reconcile_and_an_invalid_record_only_blocks_its_own_item() {
    use tj::{
        domain::{
            client::Client,
            forge::{Links, Oid, Pull, State},
        },
        sqlite::Store,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = with_wait(root);
    let preview = "https://github.com/paper/widget/issues/+10";
    add_preview_wait(&mut db, "signed", preview);
    add_preview_wait(
        &mut db,
        "bad-link",
        "https://github.com/paper/widget/issues/wrong",
    );
    db.batch_execute(
        "INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
         SELECT item,pr,revision,host,profile,thread,generation,'review','review needed','pending'
         FROM pr_waits WHERE item!='one';",
    ).unwrap();

    let mut store = Store::open(root).unwrap();
    let notices = store.notices(Client::Codex, None).unwrap();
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
    let message: String = dsl::sql::<Text>(
        "SELECT last_error FROM pr_waits WHERE item='bad-link' AND state='pending'",
    )
    .get_result(&mut db)
    .unwrap();
    assert!(message.contains("issue"), "{message}");

    // Only invalid records remain, and a repeated scan is read-only.
    db.batch_execute("CREATE TRIGGER unchanged_diagnostic BEFORE UPDATE OF last_error ON pr_waits BEGIN SELECT RAISE(ABORT,'wrote an unchanged diagnostic'); END;").unwrap();
    let result = super::tj_at(root).arg("reconcile").output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(store.notices(Client::Codex, None).unwrap().is_empty());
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

#[test]
fn an_update_keeps_the_newest_copy_of_three_builds_and_never_a_sealed_store_s() {
    let root = tempfile::tempdir().unwrap();
    let build = |digit: char| tj::domain::forge::Oid::parse(&digit.to_string().repeat(40)).unwrap();
    let at = |minute| {
        chrono::DateTime::parse_from_rfc3339(&format!("2026-12-05T01:{minute:02}:00Z"))
            .unwrap()
            .to_utc()
    };
    assert_eq!(
        Store::keep_before_update(root.path(), &build('a'), at(0)).unwrap(),
        None
    );
    drop(Store::open(root.path()).unwrap());
    sql(root.path())
        .batch_execute("INSERT INTO reports(recorded_at, command, output, tj_version) VALUES('2026-12-05T01:00:00Z', 'tj', 'kept', '0')")
        .unwrap();
    let sealed = root
        .path()
        .join("store.sqlite3.20261205000000.20261205T000000.000000Z.bak");
    fs::write(&sealed, "a sealed store's backup").unwrap();
    // A build before this one named its copies for its own store.
    let earlier = root
        .path()
        .join("store.sqlite3.20261204T000000.000000Z.eeeeeeeeeeee.bak");
    fs::write(&earlier, "an earlier build's copy").unwrap();

    // Four builds, then the last one's update tried again, which replaces its own copy.
    let mut kept = Vec::new();
    for (minute, digit) in [(1, 'a'), (2, 'b'), (3, 'c'), (4, 'd'), (5, 'd')] {
        kept.push(
            Store::keep_before_update(root.path(), &build(digit), at(minute))
                .unwrap()
                .unwrap(),
        );
    }

    let newest = kept[4].clone();
    let mut expected = vec![sealed, kept[1].clone(), kept[2].clone(), newest.clone()];
    expected.sort();
    assert_eq!(copies(root.path()), expected);
    assert!(
        newest
            .to_str()
            .unwrap()
            .ends_with(".sqlite3.20261205T010500.000000Z.dddddddddddd.bak"),
        "{}",
        newest.display()
    );
    let mut copy = read_only(&newest);
    assert_eq!(
        count(
            &mut copy,
            "SELECT COUNT(*) FROM reports WHERE output = 'kept'"
        ),
        1
    );
    assert_eq!(versions(&mut copy), versions(&mut sql(root.path())));
}

#[cfg(unix)]
#[test]
fn an_update_fails_when_it_cannot_tell_whether_there_is_a_store_to_copy() {
    let root = tempfile::tempdir().unwrap();
    // A file where the state folder should be, so looking for the store in it fails.
    let state = root.path().join("state");
    fs::write(&state, "").unwrap();
    let build = tj::domain::forge::Oid::parse(SHA).unwrap();

    let copied = Store::keep_before_update(&state, &build, chrono::Utc::now());

    assert!(
        matches!(copied, Err(tj::sqlite::CopyError::Find(_))),
        "{copied:?}"
    );
}

#[test]
fn a_held_codex_notice_is_prompted_once_or_pending_again_when_codex_never_started() {
    use tj::domain::{
        client::Client,
        delivery::{Failure, Receipt},
        owner::Owner,
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = with_wait(root);
    db.batch_execute("UPDATE pr_decisions SET delivery='pending'")
        .unwrap();
    let delivery = |db: &mut SqliteConnection| -> String {
        dsl::sql::<Text>("SELECT delivery FROM pr_decisions")
            .get_result(db)
            .unwrap()
    };
    let mut store = Store::open(root).unwrap();
    let owner = Owner::new(Client::Codex, root.clone(), THREAD.parse().unwrap()).unwrap();
    let notice = store
        .notices(Client::Codex, Some(&owner))
        .unwrap()
        .pop()
        .unwrap();
    let claim = store.begin_submission(&notice).unwrap().unwrap();
    assert!(store.begin_submission(&notice).unwrap().is_none());
    store
        .finish(
            &claim,
            &Err::<Receipt, _>(Failure::Unsubmitted(std::io::Error::other(
                "the client never started",
            ))),
        )
        .unwrap();
    assert_eq!(delivery(&mut db), "pending");
    let claim = store.begin_submission(&notice).unwrap().unwrap();
    store
        .finish(&claim, &Ok::<_, Failure<std::io::Error>>(Receipt::Prompted))
        .unwrap();
    assert_eq!(delivery(&mut db), "prompted");
    assert!(
        store
            .notices(Client::Codex, Some(&owner))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_session_s_notices_are_claimed_together_or_left_pending() {
    use tj::domain::{client::Client, owner::Owner};
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = with_wait(root);
    add_preview_wait(&mut db, "two", ISSUE);
    db.batch_execute(
        "INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
         SELECT 'two',pr,revision,host,profile,thread,generation,kind,reason,delivery
         FROM pr_decisions;
         UPDATE pr_decisions SET delivery='pending'",
    )
    .unwrap();
    let deliveries = |db: &mut SqliteConnection| -> Vec<String> {
        dsl::sql::<Text>("SELECT delivery FROM pr_decisions")
            .load(db)
            .unwrap()
    };
    let mut store = Store::open(root).unwrap();
    let owner = Owner::new(Client::Codex, root.clone(), THREAD.parse().unwrap()).unwrap();
    // Only the second claim is refused, and it takes the first back with it.
    db.batch_execute(
        "CREATE TRIGGER refuse_claim BEFORE UPDATE OF delivery ON pr_decisions \
         WHEN EXISTS(SELECT 1 FROM pr_decisions WHERE delivery='dispatching') \
         BEGIN SELECT RAISE(ABORT, 'the store is busy'); END",
    )
    .unwrap();
    store.claim_all(&owner).unwrap_err();
    assert_eq!(deliveries(&mut db), ["pending", "pending"]);
    db.batch_execute("DROP TRIGGER refuse_claim").unwrap();

    let claimed = store.claim_all(&owner).unwrap();

    assert_eq!(claimed.notices.len(), 2);
    assert_eq!(deliveries(&mut db), ["dispatching", "dispatching"]);
    assert!(store.claim_all(&owner).unwrap().notices.is_empty());
}
