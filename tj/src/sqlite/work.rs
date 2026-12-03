//! Sessions' work: the checkouts TJ reads, the commits and branches it found, the changes it
//! dated, sessions' pull requests and the outbox of finished and reopened work.

use std::{num::NonZeroU32, path::PathBuf, str::FromStr};

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, JoinOnDsl, NullableExpressionMethods, OptionalExtension, QueryDsl,
    RunQueryDsl, sqlite::SqliteConnection, upsert::excluded,
};
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt, StorageError, Store,
    schema::{
        checkout_changes, pr_waits, session_branches, session_commits, session_links,
        session_pulls, sessions, tracker_references, work_events, worktrees,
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
            ports::{Change, Made, Reading, Records, StoreError},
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

/// A session's stored work and pull requests.
pub(super) fn work_of(
    db: &mut SqliteConnection,
    row: i64,
) -> Result<(work::State, Vec<Pull>), ReadError> {
    type Columns = (
        String,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let (state, outcome, item, head, declarer, summary, finished_at): Columns = sessions::table
        .filter(sessions::id.eq(row))
        .select((
            sessions::work,
            sessions::outcome,
            sessions::outcome_item,
            sessions::outcome_head,
            sessions::declarer,
            sessions::summary,
            sessions::finished_at,
        ))
        .first(db)?;
    let state = match (state.as_str(), outcome.as_deref(), finished_at) {
        ("unknown", None, None) => work::State::Unknown,
        ("untracked", None, None) => work::State::Untracked,
        ("unfinished", None, None) => work::State::Unfinished,
        ("finished", Some(outcome), Some(at)) => work::State::Finished {
            at: time("finished_at", &at)?,
            outcome: match outcome {
                "merged" => Outcome::Merged {
                    head: oid("outcome_head", head.as_deref().unwrap_or_default())?,
                },
                "item-closed" => {
                    let id = item.ok_or_else(|| invalid("outcome_item", "missing"))?;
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
                    by: declarer
                        .as_deref()
                        .and_then(Declarer::parse)
                        .ok_or_else(|| invalid("declarer", declarer.clone().unwrap_or_default()))?,
                    summary: summary
                        .as_deref()
                        .map(Summary::parse)
                        .transpose()
                        .map_err(|e| ReadError::invalid("summary", e))?,
                },
                other => return Err(invalid("outcome", other)),
            },
        },
        (other, _, _) => return Err(invalid("work", other)),
    };
    let rows: Vec<(String, i64, String, Option<String>, String)> = session_pulls::table
        .filter(session_pulls::session.eq(row))
        .order_by((session_pulls::linked_at, session_pulls::number))
        .select((
            session_pulls::repository,
            session_pulls::number,
            session_pulls::link,
            session_pulls::oid,
            session_pulls::linked_at,
        ))
        .load(db)?;
    let pulls = rows
        .into_iter()
        .map(|(repository, number, link, commit, linked_at)| {
            let link = match (link.as_str(), commit) {
                ("pull-request", None) => Link::Recorded(Tool::PullRequest),
                ("watch-pull-request", None) => Link::Recorded(Tool::WatchPullRequest),
                ("corroborated", Some(commit)) => Link::Corroborated {
                    commit: oid("oid", &commit)?,
                },
                (other, _) => return Err(invalid("link", other)),
            };
            Ok(Pull::new(
                RepositoryId::parse(&repository)
                    .map_err(|e| ReadError::invalid("repository", e))?,
                u32::try_from(number)
                    .ok()
                    .and_then(NonZeroU32::new)
                    .ok_or_else(|| invalid("number", number.to_string()))?,
                link,
                time("linked_at", &linked_at)?,
            ))
        })
        .collect::<Result<_, ReadError>>()?;
    Ok((state, pulls))
}

impl Tables<'_> {
    /// Every checkout TJ has read.
    fn worktrees(&mut self) -> Result<Vec<Worktree>, ReadError> {
        type Row = (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
        );
        let rows: Vec<Row> = worktrees::table
            .left_join(sessions::table.on(sessions::id.eq(worktrees::starter.nullable())))
            .order_by(worktrees::id)
            .select((
                worktrees::path,
                worktrees::git_dir,
                worktrees::git_dir_created_at,
                worktrees::branch,
                worktrees::head,
                sessions::host.nullable(),
                sessions::native_id.nullable(),
                worktrees::head_log_at,
                worktrees::head_log_oid,
                worktrees::seen_at,
            ))
            .load(self.0)?;
        rows.into_iter()
            .map(
                |(path, git_dir, created, branch, head, host, native, log_at, log_oid, seen)| {
                    let starter = match (host, native) {
                        (Some(host), Some(native)) => Some(handle(&host, &native)?),
                        _ => None,
                    };
                    let read = match (log_at, log_oid) {
                        (Some(at), Some(commit)) => Some(work::Read::new(
                            time("head_log_at", &at)?,
                            oid("head_log_oid", &commit)?,
                        )),
                        _ => None,
                    };
                    Ok(Worktree::restore(
                        PathBuf::from(path),
                        Folder::new(
                            PathBuf::from(git_dir),
                            time("git_dir_created_at", &created)?,
                        ),
                        branch,
                        head.as_deref().map(|h| oid("head", h)).transpose()?,
                        starter,
                        read,
                        time("seen_at", &seen)?,
                    ))
                },
            )
            .collect()
    }

    /// Record a reading of one checkout.
    fn record(&mut self, reading: &Reading, now: DateTime<Utc>) -> Result<(), StoreError> {
        let tree = &reading.worktree;
        let path = tree.path().text().map_err(write_failed_path)?;
        let git_dir = tree.folder().git_dir().text().map_err(write_failed_path)?;
        let starter = tree
            .starter()
            .map(|s| session_row(self.0, s))
            .transpose()
            .map_err(read_failed)?;
        let seen_at = tree.seen_at().unwrap_or(now).stamp();
        let row: Option<i64> = diesel::insert_into(worktrees::table)
            .values((
                worktrees::path.eq(path),
                worktrees::git_dir.eq(git_dir),
                worktrees::git_dir_created_at.eq(tree.folder().created_at().stamp()),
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
        if let Some((changes, dated)) = &reading.changes {
            let dated = dated
                .map(|s| session_row(self.0, s))
                .transpose()
                .map_err(read_failed)?;
            let present: Vec<(String, String)> = changes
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
        }
        Ok(())
    }

    /// Record a session's work, pull requests and the events it raised.
    fn save_work(
        &mut self,
        session: &mut Session,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        let row = session_row(self.0, session.id()).map_err(read_failed)?;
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
        Ok(())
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

    fn record(&mut self, reading: &Reading) -> Result<(), StoreError> {
        let now = reading.worktree.seen_at().unwrap_or_else(Utc::now);
        self.connection
            .write(write_failed, |tx| Tables(tx).record(reading, now))
    }

    fn commits(&mut self, session: Handle) -> Result<Vec<Made>, StoreError> {
        type Row = (String, String, String, String, Option<String>, String, bool);
        let rows: Vec<Row> = session_commits::table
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
            .select((
                worktrees::path,
                worktrees::git_dir,
                worktrees::git_dir_created_at,
                session_commits::oid,
                session_commits::branch,
                session_commits::committed_at,
                session_commits::shared,
            ))
            .load(&mut self.connection)
            .map_err(read_failed)?;
        rows.into_iter()
            .map(|(path, git_dir, created, commit, branch, at, shared)| {
                Ok(Made {
                    path: PathBuf::from(path),
                    folder: Folder::new(
                        PathBuf::from(git_dir),
                        time("git_dir_created_at", &created)?,
                    ),
                    commit: Commit::new(
                        oid("oid", &commit)?,
                        branch,
                        time("committed_at", &at)?,
                        shared,
                    ),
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

    fn changes(&mut self, folder: &Folder) -> Result<Vec<(Change, Option<Handle>)>, StoreError> {
        let Some(checkout) = worktree_row(&mut self.connection, folder).map_err(read_failed)?
        else {
            return Ok(Vec::new());
        };
        let rows: Vec<(String, String, Option<String>, Option<String>)> = checkout_changes::table
            .left_join(sessions::table.on(sessions::id.eq(checkout_changes::session)))
            .filter(checkout_changes::checkout.eq(checkout))
            .select((
                checkout_changes::path,
                checkout_changes::content,
                sessions::host.nullable(),
                sessions::native_id.nullable(),
            ))
            .load(&mut self.connection)
            .map_err(read_failed)?;
        rows.into_iter()
            .map(|(path, content, host, native)| {
                let by = match (host, native) {
                    (Some(host), Some(native)) => Some(handle(&host, &native)?),
                    _ => None,
                };
                Ok((Change { path, content }, by))
            })
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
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

    fn save_work(
        &mut self,
        session: &mut Session,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        self.connection.write(write_failed, |tx| {
            Tables(tx).save_work(session, running, now)
        })
    }
}
