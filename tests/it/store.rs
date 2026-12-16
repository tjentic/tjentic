//! The store's lifecycle against real `SQLite` files: built from the baseline, refused when
//! newer, reset with a copy when older, and opened by several processes in turn.

use super::{ISSUE, MERGE, PR, SHA, THREAD, open, read_only, sql};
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
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};
use tj::sqlite::{OpenError, Store};

/// The tables this build's migrations make, by name, with Diesel's record of the migrations it
/// applied.
const TABLES: [&str; 25] = [
    "__diesel_schema_migrations",
    "copies",
    "copy_files",
    "item_requests",
    "items",
    "lane_decisions",
    "launches",
    "loaded",
    "marketplaces",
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

/// The versions a store this build makes records.
fn current() -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    drop(Store::open(root).unwrap());
    versions(&mut read_only(&root.join("store.sqlite3")))
}

/// A version earlier than the baseline's, as a replaced baseline recorded it.
const OLDER: &str = "20200101000000";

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

/// The copies a reset left beside the store.
fn copies(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("store.sqlite3."))
                && path.extension().is_some_and(|extension| extension == "bak")
        })
        .collect();
    found.sort();
    found
}

/// A store an earlier baseline built: its record names `OLDER`, and it holds a row of a table
/// the baseline no longer has.
fn older(root: &Path) -> SqliteConnection {
    let mut db = sql(root);
    db.batch_execute(&format!(
        "CREATE TABLE __diesel_schema_migrations(version VARCHAR(50) PRIMARY KEY NOT NULL, run_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP);
         INSERT INTO __diesel_schema_migrations(version) VALUES('{OLDER}');
         CREATE TABLE deliveries(id TEXT PRIMARY KEY, prompt TEXT NOT NULL);
         INSERT INTO deliveries VALUES('kept','an old record');"
    ))
    .unwrap();
    db
}

#[test]
fn a_fresh_state_folder_gets_exactly_the_baseline_and_never_touches_workflows_sqlite3() {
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

    let mut db = read_only(&root.join("store.sqlite3"));
    assert_eq!(tables(&mut db), TABLES);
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

#[test]
fn a_store_the_baseline_alone_built_is_copied_then_migrated_with_its_records() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = sql(root);
    db.batch_execute(
        "CREATE TABLE __diesel_schema_migrations(version VARCHAR(50) PRIMARY KEY NOT NULL, run_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP);
         INSERT INTO __diesel_schema_migrations(version) VALUES('20261205000000');",
    )
    .unwrap();
    db.batch_execute(include_str!(
        "../../migrations/2026-12-05-000000_baseline/up.sql"
    ))
    .unwrap();
    db.batch_execute(
        "INSERT INTO reports(recorded_at,tj_version,command,output) VALUES('2026-12-06T00:00:00Z','0.1.0','tj','kept');
         INSERT INTO sessions(host,native_id,cwd,started_at) VALUES('claude','11111111-1111-4111-8111-111111111111','/work','2026-12-06T00:00:00Z');
         INSERT INTO marketplace VALUES(1,'aaaa',NULL,'{}','2026-12-06T00:00:00Z');",
    )
    .unwrap();
    drop(db);

    drop(Store::open(root).unwrap());

    // The build before this one refuses the store from here on, so it can go back to the copy.
    let [copy] = copies(root).try_into().unwrap();
    assert_eq!(versions(&mut read_only(&copy)), ["20261205000000"]);
    let mut db = read_only(&root.join("store.sqlite3"));
    assert_eq!(tables(&mut db), TABLES);
    assert_eq!(versions(&mut db), current());
    for (table, kept) in [("reports", 1), ("sessions", 1), ("marketplaces", 0)] {
        let rows = count(&mut db, &format!("SELECT count(*) FROM {table}"));
        assert_eq!(rows, kept, "{table}");
    }
}

#[test]
fn an_older_store_is_reset_with_a_consistent_copy_and_a_report() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = older(root);
    // A row the old database holds only in its journal: it stays in the write-ahead log while
    // this connection is open, which never checkpoints.
    db.batch_execute(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
         INSERT INTO deliveries VALUES('journal','only in the log');",
    )
    .unwrap();

    let mut store = Store::open(root).unwrap();

    let [copy] = copies(root).try_into().unwrap();
    let name = copy.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(
        name.starts_with(&format!("store.sqlite3.{OLDER}.")),
        "{name}"
    );
    let mut saved = read_only(&copy);
    assert_eq!(versions(&mut saved), [OLDER]);
    assert_eq!(count(&mut saved, "SELECT count(*) FROM deliveries"), 2);
    drop(db);
    let mut db = read_only(&root.join("store.sqlite3"));
    assert_eq!(tables(&mut db), TABLES);
    assert_ne!(versions(&mut db), [OLDER]);
    let output: String = dsl::sql::<Text>("SELECT output FROM reports")
        .get_result(&mut db)
        .unwrap();
    assert!(output.contains(OLDER), "{output}");
    assert!(output.contains(&name), "{output}");
    assert!(store.waits().unwrap().is_empty());
}

#[test]
fn a_store_whose_tables_no_migration_recorded_is_reset_as_unversioned() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let mut db = sql(root);
    db.batch_execute("CREATE TABLE stray(value TEXT); INSERT INTO stray VALUES('kept');")
        .unwrap();
    drop(db);

    Store::open(root).unwrap();

    let [copy] = copies(root).try_into().unwrap();
    assert!(
        copy.to_str()
            .unwrap()
            .contains("store.sqlite3.unversioned."),
        "{}",
        copy.display()
    );
    assert_eq!(
        count(&mut read_only(&copy), "SELECT count(*) FROM stray"),
        1
    );
}

#[test]
fn a_store_whose_copy_cannot_be_written_is_left_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    drop(older(root));
    // A folder where the copy is written first, which a file can't replace.
    let staging = root.join("store.sqlite3.bak.partial");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("in the way"), "").unwrap();

    let refused = Store::open(root).err().unwrap();

    assert!(matches!(refused, OpenError::BackupFile(_)), "{refused}");
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    let mut db = read_only(&root.join("store.sqlite3"));
    assert_eq!(versions(&mut db), [OLDER]);
    assert_eq!(count(&mut db, "SELECT count(*) FROM deliveries"), 1);

    fs::remove_dir_all(&staging).unwrap();
    Store::open(root).unwrap();
    assert_eq!(copies(root).len(), 1);
}

#[test]
fn a_partial_copy_an_interrupted_reset_left_is_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    drop(older(root));
    fs::write(root.join("store.sqlite3.bak.partial"), "not a database").unwrap();

    Store::open(root).unwrap();

    assert!(!root.join("store.sqlite3.bak.partial").exists());
    let [copy] = copies(root).try_into().unwrap();
    let mut saved = read_only(&copy);
    assert_eq!(versions(&mut saved), [OLDER]);
    assert_eq!(count(&mut saved, "SELECT count(*) FROM deliveries"), 1);
}

#[test]
fn a_reset_waits_for_every_other_opener_to_close_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let holder = Store::open(root).unwrap();
    // Another build's baseline, recorded while the holder has the store open.
    let mut db = sql(root);
    sql_query("DELETE FROM __diesel_schema_migrations")
        .execute(&mut db)
        .unwrap();
    sql_query("INSERT INTO __diesel_schema_migrations(version) VALUES(?)")
        .bind::<Text, _>(OLDER)
        .execute(&mut db)
        .unwrap();

    let started = Instant::now();
    let refused = Store::open(root).err().unwrap();
    assert!(matches!(refused, OpenError::InUse), "{refused}");
    assert!(started.elapsed() >= Duration::from_secs(5));
    assert_eq!(copies(root), Vec::<PathBuf>::new());
    assert_eq!(versions(&mut db), [OLDER]);

    drop(holder);
    Store::open(root).unwrap();
    assert_eq!(copies(root).len(), 1);
    assert_ne!(versions(&mut db), [OLDER]);
}

#[test]
fn openers_of_a_new_or_older_store_take_turns_and_reset_it_once() {
    for start_older in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = &super::state(tmp.path());
        std::fs::create_dir_all(root).unwrap();
        if start_older {
            drop(older(root));
        }
        let barrier = Barrier::new(6);
        thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    barrier.wait();
                    // Each holds the store only briefly, so every waiting opener gets its turn.
                    let mut store = Store::open(root).unwrap();
                    assert!(store.waits().unwrap().is_empty());
                });
            }
        });
        let mut db = read_only(&root.join("store.sqlite3"));
        assert_eq!(versions(&mut db), current());
        assert_eq!(copies(root).len(), usize::from(start_older));
        assert_eq!(
            count(&mut db, "SELECT count(*) FROM reports"),
            i64::from(start_older)
        );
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
fn an_update_keeps_the_newest_copy_of_three_builds_and_never_a_resets_copy() {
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
    let reset = root
        .path()
        .join("store.sqlite3.unversioned.20261205T000000.000000Z.bak");
    fs::write(&reset, "a reset's copy").unwrap();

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
    let mut expected = vec![reset, kept[1].clone(), kept[2].clone(), newest.clone()];
    expected.sort();
    assert_eq!(copies(root.path()), expected);
    assert!(
        newest
            .to_str()
            .unwrap()
            .ends_with("store.sqlite3.20261205T010500.000000Z.dddddddddddd.bak"),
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
            claim,
            &Err::<Receipt, _>(Failure::Unsubmitted(std::io::Error::other(
                "the client never started",
            ))),
        )
        .unwrap();
    assert_eq!(delivery(&mut db), "pending");
    let claim = store.begin_submission(&notice).unwrap().unwrap();
    store
        .finish(claim, &Ok::<_, Failure<std::io::Error>>(Receipt::Prompted))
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

    assert_eq!(claimed.len(), 2);
    assert_eq!(deliveries(&mut db), ["dispatching", "dispatching"]);
    assert!(store.claim_all(&owner).unwrap().is_empty());
}
