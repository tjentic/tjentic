use std::{path::Path, process::Command};

use chrono::{DateTime, Utc};
use diesel::{RunQueryDsl, sql_query};
use tj::{
    domain::{
        id::Id,
        report::{
            Failure, Report,
            ports::{ListError, RecordError, Reports},
        },
        session::Handle,
    },
    sqlite::{Store, worker::Worker},
};

use super::{THREAD, sql, tokio};

/// The store's thread, awaited from a synchronous test.
struct Opened {
    worker: Worker,
    tokio: tokio::runtime::Runtime,
}

fn open(root: &Path) -> Opened {
    Opened {
        worker: Worker::spawn(Store::open(root).unwrap()).unwrap(),
        tokio: tokio(),
    }
}

impl Opened {
    fn record(&self, failure: &Failure) -> Result<Id<Report>, RecordError> {
        self.tokio.block_on(self.worker.record(failure))
    }

    fn list(&self) -> Result<Vec<Report>, ListError> {
        self.tokio.block_on(self.worker.list())
    }
}

fn report(root: &Path) -> std::process::Output {
    super::tj_at(root).arg("report").output().unwrap()
}

fn time(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text).unwrap().to_utc()
}

/// A Codex driver's failure inside a session, with a command that tries to start another report
/// and output that tries to clear the screen.
fn in_session() -> Failure {
    Failure {
        at: time("2026-12-02T10:15:30Z"),
        session: Some(Handle::parse(&format!("codex:{THREAD}")).unwrap()),
        tj_version: "0.1.0".to_owned(),
        client_version: Some("codex-cli 0.172.0".to_owned()),
        command: "thread/start\nReport 99".to_owned(),
        output: "refused\n\u{1b}[2Jmodel unavailable".to_owned(),
    }
}

/// The runtime's failure, which belongs to no session or client.
fn outside_session() -> Failure {
    Failure {
        at: time("2026-12-02T10:16:00.250Z"),
        session: None,
        tj_version: "0.1.0".to_owned(),
        client_version: None,
        command: "gh api repos/tjentic/marketplace/commits/main".to_owned(),
        output: "HTTP 503".to_owned(),
    }
}

#[test]
fn a_recorded_report_holds_everything_and_is_listed_by_number() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let store = open(root);
    let empty = report(root);
    assert!(empty.status.success());
    assert_eq!(String::from_utf8(empty.stdout).unwrap(), "No reports.\n");

    let first = store.record(&in_session()).unwrap();
    let second = store.record(&outside_session()).unwrap();
    assert_eq!((first.get(), second.get()), (1, 2));

    // Another connection reads both back whole, in the order they were recorded.
    let listed = open(root).list().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id(), first);
    assert_eq!(listed[0].failure(), &in_session());
    assert_eq!(listed[1].id(), second);
    assert_eq!(listed[1].failure(), &outside_session());

    let output = report(root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "Report 1
recorded  2026-12-02T10:15:30Z
session   codex:{THREAD}
tj        0.1.0
client    codex-cli 0.172.0
command   thread/start\\nReport 99
output:
  refused
  \\u{{1b}}[2Jmodel unavailable

Report 2
recorded  2026-12-02T10:16:00.250Z
tj        0.1.0
command   gh api repos/tjentic/marketplace/commits/main
output:
  HTTP 503
"
        )
    );
}

#[test]
fn a_damaged_report_is_an_error_naming_its_column_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let store = open(root);
    store.record(&in_session()).unwrap();
    sql_query("UPDATE reports SET native_id='not-a-uuid'")
        .execute(&mut sql(root))
        .unwrap();

    let ListError::Unavailable(source) = store.list().unwrap_err();
    assert!(source.to_string().contains("native_id"), "{source}");
    assert!(source.source().is_some());

    let output = report(root);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("native_id"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn a_report_number_below_1_is_an_error_naming_the_row_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let root = &super::state(tmp.path());
    std::fs::create_dir_all(root).unwrap();
    let store = open(root);
    store.record(&in_session()).unwrap();
    for number in [0, -4] {
        sql_query("UPDATE reports SET id=?")
            .bind::<diesel::sql_types::BigInt, _>(number)
            .execute(&mut sql(root))
            .unwrap();

        let ListError::Unavailable(source) = store.list().unwrap_err();
        assert!(
            source.to_string().contains(&format!("report {number} ")),
            "{source}"
        );

        let output = report(root);
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(&format!("report {number} has a number below 1")),
            "{stderr}"
        );
        assert!(!stderr.contains("panicked"), "{stderr}");
    }

    // After a row numbered -4, SQLite numbers the next one -3: it is refused and not kept.
    assert!(store.record(&outside_session()).is_err());
    let count: i64 = diesel::dsl::sql::<diesel::sql_types::BigInt>("SELECT count(*) FROM reports")
        .get_result(&mut sql(root))
        .unwrap();
    assert_eq!(count, 1);
}
