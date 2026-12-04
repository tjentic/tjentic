//! Sessions' work: the checkouts TJ reads, the commits and branches it found, the changes it
//! dated, sessions' pull requests and the outbox of finished and reopened work.

/// The rows this module reads.
mod rows;

use std::{
    collections::HashSet,
    num::NonZeroU32,
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, JoinOnDsl, NullableExpressionMethods, OptionalExtension, QueryDsl,
    RunQueryDsl, SelectableHelper, sqlite::SqliteConnection, upsert::excluded,
};
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    schema::{
        checkout_changes, merged_commits, pr_waits, session_branches, session_commits,
        session_links, session_pulls, sessions, tracker_references, work_events, worktrees,
    },
    sessions::{PathExt, Tables},
};
use crate::domain::{
    forge::{Oid, PullRef, RepositoryId},
    owner::Host,
    session::{
        Handle, Session,
        work::{
            self, Commit, Declarer, Folder, Link, Outcome, Pull, Summary, Tool, Worktree,
            ports::{Change, Made, Reading, Records, Seen, StoreError},
        },
    },
    tracker::Reference,
};

/// A stored value the domain refuses.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Invalid(String);

fn invalid(field: &'static str, text: impl Into<String>) -> ReadError {
    ReadError::invalid(field, Invalid(text.into()))
}

fn time(field: &'static str, text: &str) -> Result<DateTime<Utc>, ReadError> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| ReadError::invalid(field, e))
}

fn oid(field: &'static str, text: &str) -> Result<Oid, ReadError> {
    Oid::parse(text).map_err(|e| ReadError::invalid(field, e))
}

fn handle(host: &str, native_id: &str) -> Result<Handle, ReadError> {
    Ok(Handle::new(
        Host::parse(host).map_err(|e| ReadError::invalid("host", e))?,
        Uuid::from_str(native_id).map_err(|e| ReadError::invalid("native_id", e))?,
    ))
}

/// The session a joined row names, if any.
fn joined(row: rows::JoinedSession) -> Result<Option<Handle>, ReadError> {
    match (row.host, row.native_id) {
        (Some(host), Some(native)) => Ok(Some(handle(&host, &native)?)),
        (None, None) => Ok(None),
        _ => Err(invalid("session", "a host without its UUID")),
    }
}

fn read_failed(error: impl Into<ReadError>) -> StoreError {
    StoreError("read", Box::new(error.into()))
}

fn write_failed(error: impl Into<StorageError>) -> StoreError {
    StoreError("write", Box::new(error.into()))
}

/// The `sessions` row of a handle.
fn session_row(db: &mut SqliteConnection, session: Handle) -> Result<i64, ReadError> {
    sessions::table
        .filter(sessions::host.eq(session.host().as_str()))
        .filter(sessions::native_id.eq(session.native_id().to_string()))
        .select(sessions::id)
        .first::<Option<i64>>(db)?
        .ok_or_else(|| invalid("session", "no row id"))
}

/// The `worktrees` row of a Git folder, if recorded.
fn worktree_row(db: &mut SqliteConnection, folder: &Folder) -> Result<Option<i64>, ReadError> {
    let git_dir = folder
        .git_dir()
        .text()
        .map_err(|e| ReadError::invalid("git_dir", e))?;
    Ok(worktrees::table
        .filter(worktrees::git_dir.eq(git_dir))
        .filter(worktrees::git_dir_created_at.eq(folder.created_at().stamp()))
        .select(worktrees::id)
        .first::<Option<i64>>(db)
        .optional()?
        .flatten())
}

/// A session's stored work.
fn state_of(db: &mut SqliteConnection, row: i64) -> Result<work::State, ReadError> {
    let stored: rows::WorkColumns = sessions::table
        .filter(sessions::id.eq(row))
        .select(rows::WorkColumns::as_select())
        .first(db)?;
    Ok(
        match (
            stored.work.as_str(),
            stored.outcome.as_deref(),
            stored.finished_at,
        ) {
            ("unknown", None, None) => work::State::Unknown,
            ("untracked", None, None) => work::State::Untracked,
            ("unfinished", None, None) => work::State::Unfinished,
            ("finished", Some(outcome), Some(at)) => work::State::Finished {
                at: time("finished_at", &at)?,
                outcome: match outcome {
                    "merged" => Outcome::Merged {
                        head: oid(
                            "outcome_head",
                            stored.outcome_head.as_deref().unwrap_or_default(),
                        )?,
                    },
                    "item-closed" => {
                        let id = stored
                            .outcome_item
                            .ok_or_else(|| invalid("outcome_item", "missing"))?;
                        let (provider, scope, native_id): (String, String, String) =
                            tracker_references::table
                                .filter(tracker_references::id.eq(id))
                                .select((
                                    tracker_references::provider,
                                    tracker_references::scope,
                                    tracker_references::native_id,
                                ))
                                .first(db)?;
                        Outcome::ItemClosed {
                            item: Reference::new(&provider, &scope, &native_id)
                                .map_err(|e| ReadError::invalid("outcome_item", e))?,
                        }
                    }
                    "declared" => Outcome::Declared {
                        by: stored
                            .declarer
                            .as_deref()
                            .and_then(Declarer::parse)
                            .ok_or_else(|| {
                                invalid("declarer", stored.declarer.clone().unwrap_or_default())
                            })?,
                        summary: stored
                            .summary
                            .as_deref()
                            .map(Summary::parse)
                            .transpose()
                            .map_err(|e| ReadError::invalid("summary", e))?,
                    },
                    other => return Err(invalid("outcome", other)),
                },
            },
            (other, _, _) => return Err(invalid("work", other)),
        },
    )
}

/// A session's stored work and pull requests.
pub(super) fn work_of(
    db: &mut SqliteConnection,
    row: i64,
) -> Result<(work::State, Vec<Pull>), ReadError> {
    let state = state_of(db, row)?;
    let stored: Vec<rows::Pull> = session_pulls::table
        .filter(session_pulls::session.eq(row))
        .order_by((session_pulls::linked_at, session_pulls::number))
        .select(rows::Pull::as_select())
        .load(db)?;
    let pulls = stored
        .into_iter()
        .map(|pull| {
            let link = match (pull.link.as_str(), pull.oid) {
                ("pull-request", None) => Link::Recorded(Tool::PullRequest),
                ("watch-pull-request", None) => Link::Recorded(Tool::WatchPullRequest),
                ("corroborated", Some(commit)) => Link::Corroborated {
                    commit: oid("oid", &commit)?,
                },
                (other, _) => return Err(invalid("link", other)),
            };
            Ok(Pull::new(
                RepositoryId::parse(&pull.repository)
                    .map_err(|e| ReadError::invalid("repository", e))?,
                u32::try_from(pull.number)
                    .ok()
                    .and_then(NonZeroU32::new)
                    .ok_or_else(|| invalid("number", pull.number.to_string()))?,
                link,
                time("linked_at", &pull.linked_at)?,
            ))
        })
        .collect::<Result<_, ReadError>>()?;
    Ok((state, pulls))
}

impl Tables<'_> {
    /// Every checkout TJ has read.
    fn worktrees(&mut self) -> Result<Vec<Worktree>, ReadError> {
        let stored: Vec<rows::Worktree> = worktrees::table
            .left_join(sessions::table.on(sessions::id.eq(worktrees::starter.nullable())))
            .order_by(worktrees::id)
            .select(rows::Worktree::as_select())
            .load(self.0)?;
        stored
            .into_iter()
            .map(|tree| {
                let read = match (tree.head_log_at, tree.head_log_oid) {
                    (Some(at), Some(commit)) => Some(work::Read::new(
                        time("head_log_at", &at)?,
                        oid("head_log_oid", &commit)?,
                    )),
                    _ => None,
                };
                Ok(Worktree::restore(
                    PathBuf::from(tree.path),
                    Folder::new(
                        PathBuf::from(tree.git_dir),
                        PathBuf::from(tree.common_dir),
                        time("git_dir_created_at", &tree.git_dir_created_at)?,
                    ),
                    tree.branch,
                    tree.head.as_deref().map(|h| oid("head", h)).transpose()?,
                    joined(tree.starter)?,
                    read,
                    time("seen_at", &tree.seen_at)?,
                ))
            })
            .collect()
    }

    /// Record a reading of one checkout.
    fn record(&mut self, reading: &Reading, now: DateTime<Utc>) -> Result<(), StoreError> {
        let tree = &reading.worktree;
        let path = tree.path().text().map_err(write_failed_path)?;
        let git_dir = tree.folder().git_dir().text().map_err(write_failed_path)?;
        let common_dir = tree
            .folder()
            .common_dir()
            .text()
            .map_err(write_failed_path)?;
        let starter = tree
            .starter()
            .map(|s| session_row(self.0, s))
            .transpose()
            .map_err(read_failed)?;
        let seen_at = now.stamp();
        let row: Option<i64> = diesel::insert_into(worktrees::table)
            .values((
                worktrees::path.eq(path),
                worktrees::git_dir.eq(git_dir),
                worktrees::git_dir_created_at.eq(tree.folder().created_at().stamp()),
                worktrees::common_dir.eq(common_dir),
                worktrees::branch.eq(tree.branch()),
                worktrees::head.eq(tree.head().map(Oid::as_str)),
                worktrees::starter.eq(starter),
                worktrees::head_log_at.eq(tree.last_read().map(|r| r.at().stamp())),
                worktrees::head_log_oid.eq(tree.last_read().map(|r| r.oid().as_str())),
                worktrees::seen_at.eq(&seen_at),
            ))
            .on_conflict((worktrees::git_dir, worktrees::git_dir_created_at))
            .do_update()
            .set((
                worktrees::path.eq(excluded(worktrees::path)),
                worktrees::branch.eq(excluded(worktrees::branch)),
                worktrees::head.eq(excluded(worktrees::head)),
                // A starter is set once, and never changes.
                worktrees::starter.eq(diesel::dsl::sql::<
                    diesel::sql_types::Nullable<diesel::sql_types::BigInt>,
                >(
                    "coalesce(worktrees.starter, excluded.starter)"
                )),
                worktrees::head_log_at.eq(excluded(worktrees::head_log_at)),
                worktrees::head_log_oid.eq(excluded(worktrees::head_log_oid)),
                worktrees::seen_at.eq(excluded(worktrees::seen_at)),
            ))
            .returning(worktrees::id)
            .get_result(self.0)
            .map_err(write_failed)?;
        let checkout = row.ok_or_else(|| read_failed(invalid("worktrees", "no row id")))?;
        for (session, commit) in &reading.commits {
            let session = session_row(self.0, *session).map_err(read_failed)?;
            diesel::insert_into(session_commits::table)
                .values((
                    session_commits::session.eq(session),
                    session_commits::checkout.eq(checkout),
                    session_commits::oid.eq(commit.oid().as_str()),
                    session_commits::branch.eq(commit.branch()),
                    session_commits::committed_at.eq(commit.committed_at().stamp()),
                    session_commits::shared.eq(commit.is_shared()),
                    session_commits::recorded_at.eq(now.stamp()),
                ))
                // A commit read again as shared stays shared, the safer of the two.
                .on_conflict((
                    session_commits::session,
                    session_commits::checkout,
                    session_commits::oid,
                ))
                .do_update()
                .set(
                    session_commits::shared.eq(diesel::dsl::sql::<diesel::sql_types::Bool>(
                        "session_commits.shared OR excluded.shared",
                    )),
                )
                .execute(self.0)
                .map_err(write_failed)?;
        }
        for (session, branch) in &reading.branches {
            let session = session_row(self.0, *session).map_err(read_failed)?;
            diesel::insert_into(session_branches::table)
                .values((
                    session_branches::session.eq(session),
                    session_branches::checkout.eq(checkout),
                    session_branches::branch.eq(branch),
                    session_branches::first_seen_at.eq(now.stamp()),
                ))
                .on_conflict_do_nothing()
                .execute(self.0)
                .map_err(write_failed)?;
        }
        let dated = reading
            .alone
            .map(|s| session_row(self.0, s))
            .transpose()
            .map_err(read_failed)?;
        let present: Vec<(String, String)> = reading
            .changes
            .iter()
            .map(|c| (c.path.clone(), c.content.clone()))
            .collect();
        let recorded: Vec<(String, String)> = checkout_changes::table
            .filter(checkout_changes::checkout.eq(checkout))
            .select((checkout_changes::path, checkout_changes::content))
            .load(self.0)
            .map_err(read_failed)?;
        for (path, content) in recorded.iter().filter(|r| !present.contains(r)) {
            diesel::delete(
                checkout_changes::table
                    .filter(checkout_changes::checkout.eq(checkout))
                    .filter(checkout_changes::path.eq(path))
                    .filter(checkout_changes::content.eq(content)),
            )
            .execute(self.0)
            .map_err(write_failed)?;
        }
        for (path, content) in present.iter().filter(|p| !recorded.contains(p)) {
            diesel::insert_into(checkout_changes::table)
                .values((
                    checkout_changes::checkout.eq(checkout),
                    checkout_changes::path.eq(path),
                    checkout_changes::content.eq(content),
                    checkout_changes::seen_at.eq(now.stamp()),
                    checkout_changes::session.eq(dated),
                ))
                .execute(self.0)
                .map_err(write_failed)?;
        }
        Ok(())
    }

    /// Record a session's work, pull requests and the events it raised, if its work is still
    /// recorded as `read`. Returns whether it was recorded.
    fn save_work(
        &mut self,
        session: &mut Session,
        read: &work::State,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        let row = session_row(self.0, session.id()).map_err(read_failed)?;
        if state_of(self.0, row).map_err(read_failed)? != *read {
            return Ok(false);
        }
        let (outcome, item, head, declarer, summary, finished_at) = match session.work() {
            work::State::Finished { at, outcome } => {
                let (item, head, declarer, summary) = match outcome {
                    Outcome::Merged { head } => (None, Some(head.as_str().to_owned()), None, None),
                    Outcome::ItemClosed { item } => (
                        Some(self.0.reference_id(item).map_err(write_failed)?),
                        None,
                        None,
                        None,
                    ),
                    Outcome::Declared { by, summary } => (
                        None,
                        None,
                        Some(by.as_str()),
                        summary.as_ref().map(|s| s.as_str().to_owned()),
                    ),
                };
                (
                    Some(outcome.as_str()),
                    item,
                    head,
                    declarer,
                    summary,
                    Some(at.stamp()),
                )
            }
            _ => (None, None, None, None, None, None),
        };
        diesel::update(sessions::table.filter(sessions::id.eq(row)))
            .set((
                sessions::work.eq(session.work().as_str()),
                sessions::outcome.eq(outcome),
                sessions::outcome_item.eq(item),
                sessions::outcome_head.eq(head),
                sessions::declarer.eq(declarer),
                sessions::summary.eq(summary),
                sessions::finished_at.eq(finished_at),
            ))
            .execute(self.0)
            .map_err(write_failed)?;
        for link in session.links() {
            let Some(open) = link.was_open() else {
                continue;
            };
            let reference = self.0.reference_id(link.item()).map_err(write_failed)?;
            diesel::update(
                session_links::table
                    .filter(session_links::session.eq(row))
                    .filter(session_links::reference.eq(reference)),
            )
            .set(session_links::item_was_open.eq(open))
            .execute(self.0)
            .map_err(write_failed)?;
        }
        for pull in session.pulls() {
            let (link, commit) = match pull.link() {
                Link::Recorded(Tool::PullRequest) => ("pull-request", None),
                Link::Recorded(Tool::WatchPullRequest) => ("watch-pull-request", None),
                Link::Corroborated { commit } => ("corroborated", Some(commit.as_str())),
            };
            diesel::insert_into(session_pulls::table)
                .values((
                    session_pulls::session.eq(row),
                    session_pulls::repository.eq(pull.repository().as_str()),
                    session_pulls::number.eq(i64::from(pull.number().get())),
                    session_pulls::link.eq(link),
                    session_pulls::oid.eq(commit),
                    session_pulls::linked_at.eq(pull.linked_at().stamp()),
                ))
                .on_conflict_do_nothing()
                .execute(self.0)
                .map_err(write_failed)?;
        }
        for event in session.take_events() {
            diesel::insert_into(work_events::table)
                .values((
                    work_events::session.eq(row),
                    work_events::kind.eq(event.as_str()),
                    work_events::recorded_at.eq(now.stamp()),
                    work_events::session_received_at
                        .eq((event == work::Event::Finished && !running).then(|| now.stamp())),
                ))
                .execute(self.0)
                .map_err(write_failed)?;
        }
        Ok(true)
    }
}

fn write_failed_path(error: super::sessions::PathEncodingError) -> StoreError {
    StoreError("write", Box::new(error))
}

impl work::ports::Store for Store {
    fn records(&mut self) -> Result<Records, StoreError> {
        self.connection
            .read(ReadError::from, |tx| {
                let mut tables = Tables(tx);
                Ok(Records {
                    sessions: tables.sessions(sessions::table.into_boxed())?,
                    launches: tables.launches()?,
                    worktrees: tables.worktrees()?,
                })
            })
            .map_err(read_failed)
    }

    fn record(&mut self, reading: &Reading, now: DateTime<Utc>) -> Result<(), StoreError> {
        self.connection
            .write(write_failed, |tx| Tables(tx).record(reading, now))
    }

    fn commits(&mut self, session: Handle) -> Result<Vec<Made>, StoreError> {
        let stored: Vec<rows::Commit> = session_commits::table
            .inner_join(
                worktrees::table.on(worktrees::id
                    .nullable()
                    .eq(session_commits::checkout.nullable())),
            )
            .inner_join(
                sessions::table.on(sessions::id
                    .nullable()
                    .eq(session_commits::session.nullable())),
            )
            .filter(sessions::host.eq(session.host().as_str()))
            .filter(sessions::native_id.eq(session.native_id().to_string()))
            .order_by((session_commits::committed_at, session_commits::oid))
            .select(rows::Commit::as_select())
            .load(&mut self.connection)
            .map_err(read_failed)?;
        stored
            .into_iter()
            .map(|made| {
                Ok(Made {
                    path: PathBuf::from(made.path),
                    folder: Folder::new(
                        PathBuf::from(made.git_dir),
                        PathBuf::from(made.common_dir),
                        time("git_dir_created_at", &made.git_dir_created_at)?,
                    ),
                    commit: Commit::new(
                        oid("oid", &made.oid)?,
                        made.branch,
                        time("committed_at", &made.committed_at)?,
                        made.shared,
                    ),
                    recorded_at: time("recorded_at", &made.recorded_at)?,
                })
            })
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
    }

    fn branches(&mut self, session: Handle, folder: &Folder) -> Result<Vec<String>, StoreError> {
        let (Some(checkout), row) = (
            worktree_row(&mut self.connection, folder).map_err(read_failed)?,
            session_row(&mut self.connection, session).map_err(read_failed)?,
        ) else {
            return Ok(Vec::new());
        };
        session_branches::table
            .filter(session_branches::session.eq(row))
            .filter(session_branches::checkout.eq(checkout))
            .order_by(session_branches::first_seen_at)
            .select(session_branches::branch)
            .load(&mut self.connection)
            .map_err(read_failed)
    }

    fn changes(&mut self, folder: &Folder) -> Result<Vec<Seen>, StoreError> {
        let Some(checkout) = worktree_row(&mut self.connection, folder).map_err(read_failed)?
        else {
            return Ok(Vec::new());
        };
        let stored: Vec<rows::Change> = checkout_changes::table
            .left_join(sessions::table.on(sessions::id.eq(checkout_changes::session)))
            .filter(checkout_changes::checkout.eq(checkout))
            .select(rows::Change::as_select())
            .load(&mut self.connection)
            .map_err(read_failed)?;
        stored
            .into_iter()
            .map(|seen| {
                Ok(Seen {
                    seen_at: time("seen_at", &seen.seen_at)?,
                    by: joined(seen.by)?,
                    change: Change {
                        path: seen.path,
                        content: seen.content,
                    },
                })
            })
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
    }

    fn merged(&mut self, common_dir: &Path) -> Result<HashSet<Oid>, StoreError> {
        let common_dir = common_dir
            .text()
            .map_err(|e| read_failed(ReadError::invalid("common_dir", e)))?;
        let stored: Vec<String> = merged_commits::table
            .filter(merged_commits::common_dir.eq(common_dir))
            .select(merged_commits::oid)
            .load(&mut self.connection)
            .map_err(read_failed)?;
        stored
            .iter()
            .map(|commit| oid("oid", commit))
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
    }

    fn record_merged(&mut self, common_dir: &Path, commits: &[Oid]) -> Result<(), StoreError> {
        if commits.is_empty() {
            return Ok(());
        }
        let common_dir = common_dir.text().map_err(write_failed_path)?;
        let rows: Vec<_> = commits
            .iter()
            .map(|commit| {
                (
                    merged_commits::common_dir.eq(common_dir),
                    merged_commits::oid.eq(commit.as_str()),
                )
            })
            .collect();
        self.connection.write(write_failed, |tx| {
            diesel::insert_into(merged_commits::table)
                .values(&rows)
                .on_conflict_do_nothing()
                .execute(tx)
                .map_err(write_failed)?;
            Ok(())
        })
    }

    fn watched(&mut self, session: Handle) -> Result<Vec<PullRef>, StoreError> {
        let urls: Vec<String> = pr_waits::table
            .filter(pr_waits::host.eq(session.host().as_str()))
            .filter(pr_waits::thread.eq(session.native_id().to_string()))
            .select(pr_waits::pr)
            .load(&mut self.connection)
            .map_err(read_failed)?;
        // A wait whose pull request can't be read links nothing.
        Ok(urls
            .iter()
            .filter_map(|url| PullRef::parse(url).ok())
            .collect())
    }

    fn session(&mut self, handle: Handle) -> Result<Option<Session>, StoreError> {
        Store::session(self, handle).map_err(read_failed)
    }

    fn save_work(
        &mut self,
        session: &mut Session,
        read: &work::State,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        self.connection.write(write_failed, |tx| {
            Tables(tx).save_work(session, read, running, now)
        })
    }
}
