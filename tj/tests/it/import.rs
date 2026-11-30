use diesel::{
    Connection, RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Bool, Nullable, Text},
    sqlite::SqliteConnection,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

use super::{ISSUE, PR, SHA, THREAD, open, sql};

const CODEX: &str = "01a1c269-0000-7000-8000-000000000001";
const LATER: &str = "01a1c269-0000-7000-8000-000000000002";

/// Agent Store 0.2.x, as installed on the maintainer's machine in November 2026.
const V0_2: &str = r#"
CREATE TABLE "seaql_migrations" ( "version" varchar NOT NULL PRIMARY KEY, "applied_at" integer NOT NULL );
CREATE TABLE "work_item_references" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "provider" varchar NOT NULL, "scope" varchar NOT NULL, "native_id" varchar NOT NULL, UNIQUE ("provider", "scope", "native_id") );
CREATE TABLE "sessions" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "host" varchar NOT NULL, "native_id" varchar NOT NULL, "cwd" varchar NOT NULL, "worktree_path" varchar NULL, "terminal_kind" varchar NULL, "terminal_id" varchar NULL, "wrapper_pid" integer NULL, "wrapper_started_at" timestamp_with_timezone_text NULL, "started_at" timestamp_with_timezone_text NOT NULL, "closing_requested_at" timestamp_with_timezone_text NULL, "ended_at" timestamp_with_timezone_text NULL, "end_reason" varchar NULL, "title" varchar NULL, "parent" varchar NULL, "launch_id" varchar NULL, UNIQUE ("host", "native_id") );
CREATE TABLE "session_links" ( "session_id" integer NOT NULL, "reference_id" integer NOT NULL, "role" varchar NOT NULL, "linked_at" timestamp_with_timezone_text NOT NULL, PRIMARY KEY ("session_id", "reference_id"), FOREIGN KEY ("session_id") REFERENCES "sessions" ("id") ON DELETE CASCADE, FOREIGN KEY ("reference_id") REFERENCES "work_item_references" ("id") ON DELETE CASCADE );
CREATE TABLE "launches" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "launch_id" varchar NOT NULL UNIQUE, "host" varchar NOT NULL, "title" varchar NOT NULL, "cwd" varchar NOT NULL, "worktree_path" varchar NULL, "terminal_kind" varchar NULL, "terminal_id" varchar NULL, "wrapper_pid" integer NOT NULL, "wrapper_started_at" timestamp_with_timezone_text NOT NULL, "reference_id" integer NULL, "parent" varchar NULL, "created_at" timestamp_with_timezone_text NOT NULL, "session_id" integer NULL, "closing_requested_at" timestamp_with_timezone_text NULL, "ended_at" timestamp_with_timezone_text NULL, "end_reason" varchar NULL, FOREIGN KEY ("reference_id") REFERENCES "work_item_references" ("id") ON DELETE SET NULL, FOREIGN KEY ("session_id") REFERENCES "sessions" ("id") ON DELETE SET NULL );
INSERT INTO seaql_migrations VALUES ('m20261108_000001_create_link_store', 1794261630), ('m20261108_000002_add_launches', 1794261630);
"#;

/// Agent Store 0.6.1 at e74cf48: open markers, worktree ownership and resume receipts.
const V0_6: &str = r#"
CREATE TABLE "seaql_migrations" ( "version" varchar NOT NULL PRIMARY KEY, "applied_at" integer NOT NULL );
CREATE TABLE "work_item_references" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "provider" varchar NOT NULL, "scope" varchar NOT NULL, "native_id" varchar NOT NULL, UNIQUE ("provider", "scope", "native_id") );
CREATE TABLE "sessions" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "host" varchar NOT NULL, "native_id" varchar NOT NULL, "cwd" varchar NOT NULL, "worktree_path" varchar NULL, "terminal_kind" varchar NULL, "terminal_id" varchar NULL, "wrapper_pid" bigint NULL, "wrapper_started_at" timestamp_with_timezone_text NULL, "started_at" timestamp_with_timezone_text NOT NULL, "closing_requested_at" timestamp_with_timezone_text NULL, "ended_at" timestamp_with_timezone_text NULL, "end_reason" varchar NULL, "title" varchar NULL, "parent" varchar NULL, "launch_id" varchar NULL, UNIQUE ("host", "native_id") );
CREATE TABLE "session_links" ( "session_id" bigint NOT NULL, "reference_id" bigint NOT NULL, "role" varchar NOT NULL, "linked_at" timestamp_with_timezone_text NOT NULL, PRIMARY KEY ("session_id", "reference_id"), FOREIGN KEY ("session_id") REFERENCES "sessions" ("id") ON DELETE CASCADE, FOREIGN KEY ("reference_id") REFERENCES "work_item_references" ("id") ON DELETE CASCADE );
CREATE TABLE "launches" ( "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "launch_id" varchar NOT NULL UNIQUE, "host" varchar NOT NULL, "title" varchar NOT NULL, "cwd" varchar NOT NULL, "worktree_path" varchar NULL, "terminal_kind" varchar NULL, "terminal_id" varchar NULL, "wrapper_pid" bigint NOT NULL, "wrapper_started_at" timestamp_with_timezone_text NOT NULL, "reference_id" bigint NULL, "parent" varchar NULL, "created_at" timestamp_with_timezone_text NOT NULL, "session_id" bigint NULL, "closing_requested_at" timestamp_with_timezone_text NULL, "ended_at" timestamp_with_timezone_text NULL, "end_reason" varchar NULL, "open" boolean NOT NULL DEFAULT FALSE, FOREIGN KEY ("reference_id") REFERENCES "work_item_references" ("id") ON DELETE SET NULL, FOREIGN KEY ("session_id") REFERENCES "sessions" ("id") ON DELETE SET NULL );
CREATE TABLE "worktree_ownerships" ( "path" varchar NOT NULL PRIMARY KEY, "session_id" bigint NOT NULL, "launch_id" varchar NULL, "claimed_at" timestamp_with_timezone_text NOT NULL, FOREIGN KEY ("session_id") REFERENCES "sessions" ("id"), FOREIGN KEY ("launch_id") REFERENCES "launches" ("launch_id") );
CREATE TABLE "session_resumes" ( "session_id" bigint NOT NULL, "source_launch_id" varchar NOT NULL, "destination_launch_id" varchar NOT NULL, PRIMARY KEY ("session_id", "source_launch_id", "destination_launch_id"), FOREIGN KEY ("session_id") REFERENCES "sessions" ("id"), FOREIGN KEY ("source_launch_id") REFERENCES "launches" ("launch_id"), FOREIGN KEY ("destination_launch_id") REFERENCES "launches" ("launch_id") );
INSERT INTO seaql_migrations VALUES ('m20261112_000001_create_store', 1794700000), ('m20261118_000001_record_resumes', 1795000000);
"#;

fn agent_store(path: &Path, schema: &str) -> SqliteConnection {
    let mut db = open(path);
    db.batch_execute(schema).unwrap();
    db.batch_execute(&format!(
        "INSERT INTO work_item_references VALUES (1,'github','github.com/tj-agents/personal','95'), (2,'url','https','//tracker.example/items/APP-12');
        INSERT INTO sessions(id,host,native_id,cwd,worktree_path,started_at,ended_at,end_reason,title)
          VALUES (3,'codex','{CODEX}','/home/dev/project','/home/dev/project','2026-11-10T00:07:45.309187182+00:00',NULL,NULL,'TJ onboarding'),
                 (9,'codex','{LATER}','/home/dev','','2026-11-10T00:09:33.217910011+00:00','2026-11-10T01:00:00+00:00','closed',NULL);
        INSERT INTO session_links VALUES (3,1,'owner','2026-11-10T00:07:45.309187182+00:00'), (9,2,'reviewer','2026-11-10T00:09:33.217910011+00:00');"
    ))
    .unwrap();
    db
}

/// A `TJentic` workflow database at schema 2 holding a workflow item and its listener receipts.
fn workflow(state: &Path) -> SqliteConnection {
    fs::create_dir_all(state).unwrap();
    let mut db = sql(state);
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

fn user_version(db: &mut SqliteConnection) -> i64 {
    dsl::sql::<BigInt>("PRAGMA user_version")
        .get_result(db)
        .unwrap()
}

fn import(state: &Path, source: &Path, extra: &[&str]) -> (bool, String, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(state)
        .args(["sessions", "import", "--from"])
        .arg(source)
        .args(extra)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        report,
    )
}

#[test]
fn the_installed_v0_2_store_imports_once_beside_existing_workflow_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let before = receipts(&mut workflow(&state));
    let source = tmp.path().join("agent-store.db");
    drop(agent_store(&source, V0_2));
    let original = fs::read(&source).unwrap();

    let (dry, error, preview) = import(&state, &source, &["--dry-run"]);
    assert!(dry, "{error}");
    assert_eq!(preview["sessions"], 2);
    let mut db = sql(&state);
    let version = user_version(&mut db);
    assert_eq!(version, 2, "a preview must not upgrade the database");

    let (ok, error, report) = import(&state, &source, &[]);
    assert!(ok, "{error}");
    assert_eq!(
        (report["sessions"].as_u64(), report["links"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(
        report["migrations"][0],
        "m20261108_000001_create_link_store"
    );
    let mut backup = open(Path::new(report["backup"].as_str().unwrap()));
    assert_eq!(receipts(&mut backup), before);
    assert_eq!(receipts(&mut db), before);
    assert_eq!(
        fs::read(&source).unwrap(),
        original,
        "the Agent Store file must not change"
    );
    let (title, ended): (String, Option<String>) = dsl::sql::<(Text, Nullable<Text>)>(
        "SELECT coalesce(title,''), ended_at FROM sessions WHERE native_id=",
    )
    .bind::<Text, _>(CODEX)
    .get_result(&mut db)
    .unwrap();
    assert_eq!((title.as_str(), ended), ("TJ onboarding", None));
    let link: String = dsl::sql::<Text>("SELECT r.provider||':'||r.scope||':'||r.native_id||'='||l.role FROM session_links l JOIN tracker_references r ON r.id=l.reference JOIN sessions s ON s.id=l.session WHERE s.native_id=")
        .bind::<Text, _>(LATER)
        .get_result(&mut db)
        .unwrap();
    assert_eq!(link, "url:https://tracker.example/items/APP-12=reviewer");

    // Repeating the import changes nothing and keeps TJentic's own records.
    let (again, error, repeat) = import(&state, &source, &[]);
    assert!(again, "{error}");
    assert_eq!(
        (
            repeat["sessions"].as_u64(),
            repeat["sessions_present"].as_u64()
        ),
        (Some(0), Some(2))
    );
    assert_eq!(repeat["links"], 0);
    assert_eq!(
        dsl::sql::<BigInt>("SELECT count(*) FROM sessions")
            .get_result::<i64>(&mut db)
            .unwrap(),
        2
    );
    assert_eq!(user_version(&mut db), 4);
}

#[test]
fn the_pinned_v0_6_store_brings_launches_claims_and_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let source = tmp.path().join("agent-store.db");
    let mut db = agent_store(&source, V0_6);
    // A claim path is absolute on the platform that recorded it.
    let claimed = tmp.path().join("project.worktrees").join("Fix-Parser");
    let claimed = claimed.to_str().unwrap();
    db.batch_execute(
        "INSERT INTO launches(id,launch_id,host,title,cwd,worktree_path,wrapper_pid,wrapper_started_at,reference_id,created_at,session_id,open)
             VALUES (1,'019a00000000700080000000000000a1','codex','core 95','/home/dev/project','/home/dev/project',4242,'2026-11-08T10:00:00Z',1,'2026-11-08T10:00:00Z',3,0),
                    (2,'019a00000000700080000000000000a2','codex','core 95','/home/dev/project','/home/dev/project',9000,'2026-11-09T11:00:00Z',1,'2026-11-09T11:00:00Z',3,1);
           UPDATE sessions SET launch_id='019a00000000700080000000000000a2', wrapper_pid=9000, wrapper_started_at='2026-11-09T11:00:00Z' WHERE id=3;
           INSERT INTO session_resumes VALUES (3,'019a00000000700080000000000000a1','019a00000000700080000000000000a2');",
    )
    .unwrap();
    sql_query(
        "INSERT INTO worktree_ownerships VALUES (?,3,'019a00000000700080000000000000a2','2026-11-08T10:05:00Z')",
    )
    .bind::<Text, _>(claimed)
    .execute(&mut db)
    .unwrap();
    drop(db);
    let (ok, error, report) = import(&state, &source, &[]);
    assert!(ok, "{error}");
    assert_eq!(
        (
            report["launches"].as_u64(),
            report["claims"].as_u64(),
            report["resumes"].as_u64()
        ),
        (Some(2), Some(1), Some(1))
    );
    let shown = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(&state)
        .args([
            "sessions",
            "claims",
            "--session",
            &format!("codex:{CODEX}"),
            "--launch-id",
            "019a0000-0000-7000-8000-0000000000a2",
        ])
        .output()
        .unwrap();
    let claims: Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(claims["worktrees"][0]["path"], claimed);
    let open: bool = dsl::sql::<Bool>(
        "SELECT open FROM launches WHERE launch_id='019a0000-0000-7000-8000-0000000000a2'",
    )
    .get_result(&mut sql(&state))
    .unwrap();
    assert!(open);
}

#[test]
fn an_unrepresentable_row_or_unknown_schema_imports_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let source = tmp.path().join("agent-store.db");
    let mut db = agent_store(&source, V0_2);
    db.batch_execute(
        "INSERT INTO sessions(host,native_id,cwd,started_at) VALUES('gemini','x','/w','2026-11-10T00:00:00Z')",
    )
    .unwrap();
    let (ok, error, _) = import(&state, &source, &[]);
    assert!(!ok);
    assert!(error.contains("sessions row"), "{error}");
    assert!(error.contains("nothing was imported"), "{error}");
    let count = |query: &str| -> i64 {
        dsl::sql::<BigInt>(query)
            .get_result(&mut sql(&state))
            .unwrap()
    };
    assert_eq!(
        (
            count("SELECT count(*) FROM sessions"),
            count("SELECT count(*) FROM tracker_references")
        ),
        (0, 0)
    );
    db.batch_execute("DELETE FROM sessions WHERE host='gemini'")
        .unwrap();
    db.batch_execute("INSERT INTO seaql_migrations VALUES('m20270101_000001_future',0)")
        .unwrap();
    let (ok, error, _) = import(&state, &source, &[]);
    assert!(!ok);
    assert!(
        error.contains("unsupported Agent Store migration"),
        "{error}"
    );
    assert_eq!(count("SELECT count(*) FROM sessions"), 0);
}

#[test]
fn a_failed_session_schema_upgrade_leaves_version_two_and_its_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let mut db = workflow(&state);
    let before = receipts(&mut db);
    // A table in the way makes the version 3 migration fail part-way.
    db.batch_execute("CREATE TABLE worktree_claims(path TEXT);")
        .unwrap();
    let init = || {
        Command::new(env!("CARGO_BIN_EXE_tj-listener"))
            .arg("--state")
            .arg(&state)
            .arg("init")
            .output()
            .unwrap()
    };
    assert!(!init().status.success());
    assert_eq!(user_version(&mut db), 2);
    let added: i64 = dsl::sql::<BigInt>("SELECT count(*) FROM sqlite_master WHERE name IN ('sessions','launches','tracker_references')")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(added, 0);
    assert_eq!(receipts(&mut db), before);
    db.batch_execute("DROP TABLE worktree_claims;").unwrap();
    assert!(init().status.success());
    assert_eq!(receipts(&mut db), before);
    let mut saved = open(&state.join("workflows.sqlite3.v2.bak"));
    assert_eq!(user_version(&mut saved), 2);
    assert_eq!(receipts(&mut saved), before);
    assert_eq!(user_version(&mut db), 4);
}

fn upgrade(state: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(state)
        .arg("init")
        .output()
        .unwrap()
}

fn saved_version(path: &Path) -> i64 {
    user_version(&mut open(path))
}

#[test]
fn concurrent_upgrades_of_a_large_database_keep_a_schema_two_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let mut db = workflow(&state);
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
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..8).map(|_| scope.spawn(|| upgrade(&state))).collect();
        for run in runs {
            let output = run.join().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    });
    let copy = state.join("workflows.sqlite3.v2.bak");
    assert_eq!(saved_version(&copy), 2);
    assert_eq!(receipts(&mut open(&copy)), before);
    assert_eq!(saved_version(&state.join("workflows.sqlite3")), 4);
}

#[test]
fn an_empty_copy_left_by_an_interrupted_upgrade_is_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let before = receipts(&mut workflow(&state));
    fs::write(state.join("workflows.sqlite3.v2.bak"), "").unwrap();
    fs::write(state.join("workflows.sqlite3.v2.bak.partial"), "torn").unwrap();
    assert!(upgrade(&state).status.success());
    let copy = state.join("workflows.sqlite3.v2.bak");
    assert_eq!(saved_version(&copy), 2);
    assert_eq!(receipts(&mut open(&copy)), before);
    assert!(!state.join("workflows.sqlite3.v2.bak.partial").exists());
}

#[test]
fn an_agent_store_in_wal_mode_imports_its_last_committed_write() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let source = tmp.path().join("agent-store.db");
    let mut db = agent_store(&source, V0_2);
    // SeaORM's SQLite driver opens databases in WAL mode. While this connection stays open, the
    // update stays in the write-ahead log rather than the main file.
    let mode: String = dsl::sql::<Text>("PRAGMA journal_mode=WAL")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(mode, "wal");
    db.batch_execute("UPDATE sessions SET title='renamed' WHERE id=3")
        .unwrap();
    let (dry, error, preview) = import(&state, &source, &["--dry-run"]);
    assert!(dry, "{error}");
    assert_eq!(preview["sessions"], 2);
    let (ok, error, report) = import(&state, &source, &[]);
    assert!(ok, "{error}");
    assert_eq!(report["sessions"], 2);
    let title: String = dsl::sql::<Text>("SELECT title FROM sessions WHERE native_id=")
        .bind::<Text, _>(CODEX)
        .get_result(&mut sql(&state))
        .unwrap();
    assert_eq!(title, "renamed");
}

#[test]
fn a_dry_run_leaves_the_workflow_database_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let file = state.join("workflows.sqlite3");
    let original = fs::read(&file).unwrap();
    let source = tmp.path().join("agent-store.db");
    drop(agent_store(&source, V0_2));
    let (ok, error, report) = import(&state, &source, &["--dry-run"]);
    assert!(ok, "{error}");
    assert_eq!(
        (report["sessions"].as_u64(), report["links"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(fs::read(&file).unwrap(), original);
    assert!(!state.join("workflows.sqlite3.v2.bak").exists());
}

/// Import `source` into a fresh workflow database and return the refusal.
fn refusal(tmp: &Path, source: &Path) -> String {
    let state = tmp.join("state");
    drop(workflow(&state));
    let (ok, error, _) = import(&state, source, &[]);
    assert!(!ok, "a row naming a missing record must refuse the import");
    error
}

#[test]
fn a_row_naming_a_missing_record_is_refused_in_agent_store_terms() {
    let cases = [
        (
            "INSERT INTO session_links VALUES (3,99,'reviewer','2026-11-10T00:00:00Z')",
            "session_links row 3/99 cannot be imported: links a missing session or reference",
        ),
        (
            "INSERT INTO session_links VALUES (99,1,'reviewer','2026-11-10T00:00:00Z')",
            "session_links row 99/1 cannot be imported: links a missing session or reference",
        ),
        (
            "INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,reference_id,created_at,session_id,open)
                 VALUES (1,'019a00000000700080000000000000a1','codex','t','/w',1,'2026-11-08T10:00:00Z',99,'2026-11-08T10:00:00Z',3,0)",
            "launches row 1 cannot be imported: links a missing reference",
        ),
        (
            "INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,reference_id,created_at,session_id,open)
                 VALUES (1,'019a00000000700080000000000000a1','codex','t','/w',1,'2026-11-08T10:00:00Z',1,'2026-11-08T10:00:00Z',99,0)",
            "launches row 1 cannot be imported: binds a missing session",
        ),
        (
            "INSERT INTO worktree_ownerships VALUES ('/w/tree',99,NULL,'2026-11-08T10:05:00Z')",
            "worktree_ownerships row /w/tree cannot be imported: owned by a missing session",
        ),
        (
            "INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,created_at,open)
                 VALUES (1,'019a00000000700080000000000000a1','codex','t','/w',1,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',0),
                        (2,'019a00000000700080000000000000a2','codex','t','/w',2,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',0);
             INSERT INTO session_resumes VALUES (99,'019a00000000700080000000000000a1','019a00000000700080000000000000a2')",
            "session_resumes row 99/019a00000000700080000000000000a1/019a00000000700080000000000000a2 cannot be imported: names a missing session",
        ),
    ];
    for (rows, expected) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("agent-store.db");
        let mut db = agent_store(&source, V0_6);
        // Agent Store's connections did not enforce foreign keys, so these rows exist.
        db.set_foreign_keys_enabled(false).unwrap();
        db.batch_execute(rows).unwrap();
        drop(db);
        let error = refusal(tmp.path(), &source);
        assert!(error.contains(expected), "{expected}\n{error}");
    }
}

#[test]
fn a_launch_bound_to_another_hosts_session_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("agent-store.db");
    agent_store(&source, V0_6)
        .batch_execute(
            "INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,created_at,session_id,open)
                 VALUES (1,'019a00000000700080000000000000a1','claude','t','/w',1,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',3,0)",
        )
        .unwrap();
    let error = refusal(tmp.path(), &source);
    assert!(
        error.contains("launches row 1 cannot be imported: invalid stored session"),
        "{error}"
    );
}

#[test]
fn an_upper_case_session_id_imports_as_the_lower_case_handle() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let source = tmp.path().join("agent-store.db");
    agent_store(&source, V0_2)
        .batch_execute("UPDATE sessions SET native_id=upper(native_id) WHERE id=3")
        .unwrap();
    let (ok, error, report) = import(&state, &source, &[]);
    assert!(ok, "{error}");
    assert_eq!(report["sessions"], 2);
    let stored: String = dsl::sql::<Text>("SELECT native_id FROM sessions WHERE native_id=lower(")
        .bind::<Text, _>(CODEX)
        .sql(")")
        .get_result(&mut sql(&state))
        .unwrap();
    assert_eq!(stored, CODEX);
}

#[test]
fn a_closing_launch_keeps_its_open_marker_and_an_ended_one_drops_it() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    drop(workflow(&state));
    let source = tmp.path().join("agent-store.db");
    agent_store(&source, V0_6)
        .batch_execute(
            "INSERT INTO launches(id,launch_id,host,title,cwd,wrapper_pid,wrapper_started_at,created_at,closing_requested_at,ended_at,end_reason,open)
                 VALUES (1,'019a00000000700080000000000000a3','codex','t','/w',1,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z','2026-11-08T11:00:00Z',NULL,NULL,1),
                        (2,'019a00000000700080000000000000a4','codex','t','/w',2,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',NULL,'2026-11-08T12:00:00Z','closed',1)",
        )
        .unwrap();
    let (ok, error, _) = import(&state, &source, &[]);
    assert!(ok, "{error}");
    let open = |launch: &str| -> bool {
        dsl::sql::<Bool>("SELECT open FROM launches WHERE launch_id=")
            .bind::<Text, _>(launch)
            .get_result(&mut sql(&state))
            .unwrap()
    };
    assert!(open("019a0000-0000-7000-8000-0000000000a3"));
    assert!(!open("019a0000-0000-7000-8000-0000000000a4"));
}
