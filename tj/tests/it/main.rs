//! Listener integration tests against native subprocesses and real `SQLite` databases.

#[cfg(test)]
mod azure;
#[cfg(test)]
mod conventions;
#[cfg(test)]
mod dispatch;
#[cfg(test)]
mod github;
#[cfg(test)]
mod items;
#[cfg(test)]
mod lanes;
#[cfg(test)]
mod messages;
#[cfg(test)]
mod migrations;
#[cfg(test)]
mod reports;
#[cfg(test)]
mod review;
#[cfg(test)]
mod runtime;
#[cfg(test)]
mod selection;
#[cfg(test)]
mod sessions;
#[cfg(test)]
mod waits;
#[cfg(test)]
mod write_outcomes;

use diesel::{Connection, sqlite::SqliteConnection};
use std::{path::Path, time::Duration};
use url::Url;

const THREAD: &str = "019a0000-0000-7000-8000-000000000001";
const NEXT: &str = "019a0000-0000-7000-8000-000000000002";
const ISSUE: &str = "https://github.com/paper/widget/issues/7";
const PR: &str = "https://github.com/paper/widget/pull/17";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MERGE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A single-threaded tokio runtime, to await the store's thread from a synchronous test.
fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("start tokio")
}

fn sql(path: &Path) -> SqliteConnection {
    open(&path.join("workflows.sqlite3"))
}

/// Open a fixture database file, creating it when absent, and wait up to five seconds for another
/// connection's lock.
fn open(file: &Path) -> SqliteConnection {
    connect(file.to_str().expect("a Unicode fixture path"))
}

/// Open an existing database file only to read it.
fn read_only(file: &Path) -> SqliteConnection {
    let url = Url::from_file_path(file).expect("an absolute fixture path");
    connect(&format!("{url}?mode=ro"))
}

fn connect(name: &str) -> SqliteConnection {
    let mut db = SqliteConnection::establish(name).expect("open the fixture database");
    db.set_busy_timeout(Duration::from_secs(5));
    db
}
