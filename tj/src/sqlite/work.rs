//! Sessions' work: the checkouts TJ reads, the commits and branches it found, the changes it
//! dated, sessions' pull requests and the outbox of finished and reopened work.

/// The rows this module reads.
mod rows;

use std::{
    collections::HashSet,
    fmt,
    num::NonZeroU32,
    path::{Path, PathBuf},
    str::FromStr,
};

use chrono::{DateTime, Utc};
use diesel::{
    ExpressionMethods, JoinOnDsl, NullableExpressionMethods, OptionalExtension, QueryDsl,
    RunQueryDsl, SelectableHelper, sqlite::SqliteConnection, upsert::excluded,
};
use easy_ext::ext;
use uuid::Uuid;

use super::{
    DateTimeExt, ReadError, SqliteConnectionExt as _, StorageError, Store,
    rows::ReferenceColumns,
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
            self, Birth, Commit, Declarer, Folder, Link, Outcome, Pull, Summary, Tool, Worktree,
            ports::{
                Basis, Change, Occupancy, Reading, RecordedChange, RecordedCommit, Records,
                SaveError, StoreError,
            },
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

/// Text the work tables store.
#[ext(StrExt)]
impl str {
    /// The time this text holds in `field`.
    fn time(&self, field: &'static str) -> Result<DateTime<Utc>, ReadError> {
        DateTime::parse_from_rfc3339(self)
            .map(|t| t.with_timezone(&Utc))
            .map_err(|e| ReadError::invalid(field, e))
    }

    /// The object name this text holds in `field`.
    fn oid(&self, field: &'static str) -> Result<Oid, ReadError> {
        Oid::parse(self).map_err(|e| ReadError::invalid(field, e))
    }

    /// The [`Birth`] this text holds in `field`, as [`StoredBirth`] writes it.
    fn birth(&self, field: &'static str) -> Result<Birth, ReadError> {
        let Some(inode) = self.strip_prefix(INODE) else {
            return self.time(field).map(Birth::At);
        };
        let (device, inode) = inode
            .split_once(':')
            .ok_or_else(|| invalid(field, "an inode without its device"))?;
        Ok(Birth::Inode {
            device: device.parse().map_err(|e| ReadError::invalid(field, e))?,
            inode: inode.parse().map_err(|e| ReadError::invalid(field, e))?,
        })
    }
}

/// How `git_dir_created_at` holds a [`Birth::Inode`]: this, then the device and the inode,
/// apart from a time.
const INODE: &str = "inode:";

/// A [`Birth`] as `git_dir_created_at` holds it: a creation time as a stamp, else
/// `inode:<device>:<inode>`.
struct StoredBirth(Birth);

impl fmt::Display for StoredBirth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Birth::At(at) => f.write_str(&at.stamp()),
            Birth::Inode { device, inode } => write!(f, "{INODE}{device}:{inode}"),
        }
    }
}

impl TryFrom<rows::Worktree> for Worktree {
    type Error = ReadError;

    fn try_from(tree: rows::Worktree) -> Result<Self, ReadError> {
        let read = match (tree.head_log_at, tree.head_log_oid) {
            (Some(at), Some(commit)) => Some(work::LogPosition::new(
                at.time("head_log_at")?,
                commit.oid("head_log_oid")?,
            )),
            _ => None,
        };
        Ok(Self::restore(
            PathBuf::from(tree.path),
            Folder::new(
                PathBuf::from(tree.git_dir),
                PathBuf::from(tree.common_dir),
                tree.git_dir_created_at.birth("git_dir_created_at")?,
            ),
            tree.branch,
            tree.head.as_deref().map(|h| h.oid("head")).transpose()?,
            tree.starter.session()?,
            read,
            tree.seen_at.time("seen_at")?,
        ))
    }
}

impl TryFrom<rows::Commit> for RecordedCommit {
    type Error = ReadError;

    fn try_from(made: rows::Commit) -> Result<Self, ReadError> {
        Ok(Self {
            path: PathBuf::from(made.path),
            folder: Folder::new(
                PathBuf::from(made.git_dir),
                PathBuf::from(made.common_dir),
                made.git_dir_created_at.birth("git_dir_created_at")?,
            ),
            commit: Commit::new(
                made.oid.oid("oid")?,
                made.branch,
                made.committed_at.time("committed_at")?,
                made.shared,
            ),
            recorded_at: made.recorded_at.time("recorded_at")?,
        })
    }
}

impl From<rows::Content> for Change {
    fn from(row: rows::Content) -> Self {
        Self {
            path: row.path,
            content: row.content,
        }
    }
}

impl rows::JoinedSession {
    /// The session this joined row names, if any.
    fn session(self) -> Result<Option<Handle>, ReadError> {
        match (self.host, self.native_id) {
            (Some(host), Some(native)) => Ok(Some(Handle::new(
                Host::parse(&host).map_err(|e| ReadError::invalid("host", e))?,
                Uuid::from_str(&native).map_err(|e| ReadError::invalid("native_id", e))?,
            ))),
            (None, None) => Ok(None),
            _ => Err(invalid("session", "a host without its UUID")),
        }
    }
}

fn read_failed(error: impl Into<ReadError>) -> StoreError {
    StoreError::Unavailable(Box::new(error.into()))
}

/// A refused write: a conflict when it broke a constraint of what is recorded.
fn write_failed(error: impl Into<StorageError>) -> SaveError {
    match error.into() {
        conflict @ StorageError::Constraint(_) => SaveError::Conflict(Box::new(conflict)),
        error => SaveError::Unavailable(Box::new(error)),
    }
}

/// Reads of sessions' work that other records need too.
#[ext(SqliteConnectionExt)]
pub(super) impl SqliteConnection {
    /// The `sessions` row of a handle.
    fn session_row(&mut self, session: Handle) -> Result<i64, StoreError> {
        sessions::table
            .filter(sessions::host.eq(session.host().as_str()))
            .filter(sessions::native_id.eq(session.native_id().to_string()))
            .select(sessions::id)
            .first::<Option<i64>>(self)
            .optional()
            .map_err(read_failed)?
            .flatten()
            .ok_or(StoreError::NotFound(session))
    }

    /// The `worktrees` row of a Git folder, if recorded.
    fn worktree_row(&mut self, folder: &Folder) -> Result<Option<i64>, ReadError> {
        let git_dir = folder
            .git_dir()
            .text()
            .map_err(|e| ReadError::invalid("git_dir", e))?;
        Ok(worktrees::table
            .filter(worktrees::git_dir.eq(git_dir))
            .filter(worktrees::git_dir_created_at.eq(StoredBirth(folder.birth()).to_string()))
            .select(worktrees::id)
            .first::<Option<i64>>(self)
            .optional()?
            .flatten())
    }

    /// A session's stored work.
    fn state_of(&mut self, row: i64) -> Result<work::State, ReadError> {
        let stored: rows::WorkColumns = sessions::table
            .filter(sessions::id.eq(row))
            .select(rows::WorkColumns::as_select())
            .first(self)?;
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
                    at: at.time("finished_at")?,
                    outcome: match outcome {
                        "merged" => Outcome::Merged {
                            head: stored
                                .outcome_head
                                .as_deref()
                                .unwrap_or_default()
                                .oid("outcome_head")?,
                        },
                        "item-closed" => {
                            let id = stored
                                .outcome_item
                                .ok_or_else(|| invalid("outcome_item", "missing"))?;
                            let stored: ReferenceColumns = tracker_references::table
                                .filter(tracker_references::id.eq(id))
                                .select(ReferenceColumns::as_select())
                                .first(self)?;
                            stored.check()?;
                            Outcome::ItemClosed {
                                item: Option::<Reference>::try_from(stored)?
                                    .ok_or_else(|| invalid("outcome_item", "no reference"))?,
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
    fn work_of(&mut self, row: i64) -> Result<(work::State, Vec<Pull>), ReadError> {
        let state = self.state_of(row)?;
        let stored: Vec<rows::Pull> = session_pulls::table
            .filter(session_pulls::session.eq(row))
            .order_by((session_pulls::linked_at, session_pulls::number))
            .select(rows::Pull::as_select())
            .load(self)?;
        let pulls = stored
            .into_iter()
            .map(|pull| {
                let link = match (pull.link.as_str(), pull.oid) {
                    ("pull-request", None) => Link::Recorded(Tool::PullRequest),
                    ("watch-pull-request", None) => Link::Recorded(Tool::WatchPullRequest),
                    ("corroborated", Some(commit)) => Link::Corroborated {
                        commit: commit.oid("oid")?,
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
                    pull.linked_at.time("linked_at")?,
                ))
            })
            .collect::<Result<_, ReadError>>()?;
        Ok((state, pulls))
    }
}

impl Tables<'_> {
    /// Every checkout TJ has read.
    fn worktrees(&mut self) -> Result<Vec<Worktree>, ReadError> {
        let stored: Vec<rows::Worktree> = worktrees::table
            .left_join(sessions::table.on(sessions::id.eq(worktrees::starter.nullable())))
            .order_by(worktrees::id)
            .select(rows::Worktree::as_select())
            .load(self.0)?;
        stored.into_iter().map(Worktree::try_from).collect()
    }

    /// Whether what `reading` was read from, its [`Occupancy`], is still recorded.
    pub(super) fn current(&mut self, reading: &Reading) -> Result<bool, SaveError> {
        let tree = &reading.worktree;
        let git_dir = tree.folder().git_dir().text().map_err(write_failed_path)?;
        let last_seen = worktrees::table
            .filter(worktrees::git_dir.eq(git_dir))
            .filter(
                worktrees::git_dir_created_at.eq(StoredBirth(tree.folder().birth()).to_string()),
            )
            .select(worktrees::seen_at)
            .first::<String>(self.0)
            .optional()
            .map_err(read_failed)?
            .map(|at| at.time("seen_at"))
            .transpose()
            .map_err(read_failed)?;
        let launches = self.launches().map_err(read_failed)?;
        Ok(Occupancy::of(tree, last_seen, &launches) == reading.basis)
    }

    /// Record a reading of one checkout, whatever it was read from.
    pub(super) fn record(
        &mut self,
        reading: &Reading,
        now: DateTime<Utc>,
    ) -> Result<(), SaveError> {
        let tree = &reading.worktree;
        let path = tree.path().text().map_err(write_failed_path)?;
        let git_dir = tree.folder().git_dir().text().map_err(write_failed_path)?;
        let common_dir = tree
            .folder()
            .common_dir()
            .text()
            .map_err(write_failed_path)?;
        let starter = tree.starter().map(|s| self.0.session_row(s)).transpose()?;
        let seen_at = now.stamp();
        let row: Option<i64> = diesel::insert_into(worktrees::table)
            .values((
                worktrees::path.eq(path),
                worktrees::git_dir.eq(git_dir),
                worktrees::git_dir_created_at.eq(StoredBirth(tree.folder().birth()).to_string()),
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
            let session = self.0.session_row(*session)?;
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
            let session = self.0.session_row(*session)?;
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
        let dated = reading.alone.map(|s| self.0.session_row(s)).transpose()?;
        let present: HashSet<&Change> = reading.changes.iter().collect();
        let recorded: HashSet<Change> = checkout_changes::table
            .filter(checkout_changes::checkout.eq(checkout))
            .select(rows::Content::as_select())
            .load(self.0)
            .map_err(read_failed)?
            .into_iter()
            .map(Change::from)
            .collect();
        for Change { path, content } in recorded.iter().filter(|r| !present.contains(r)) {
            diesel::delete(
                checkout_changes::table
                    .filter(checkout_changes::checkout.eq(checkout))
                    .filter(checkout_changes::path.eq(path))
                    .filter(checkout_changes::content.eq(content)),
            )
            .execute(self.0)
            .map_err(write_failed)?;
        }
        for Change { path, content } in present.into_iter().filter(|p| !recorded.contains(*p)) {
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
        crew: &[&Session],
        read: &Basis,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, SaveError> {
        let row = self.0.session_row(session.id())?;
        let stored = self
            .sessions(sessions::table.filter(sessions::id.eq(row)).into_boxed())
            .map_err(read_failed)?;
        // Only what its basis reads: its crew and their launches, and its own.
        let recorded = self.crew_of(session.id()).map_err(read_failed)?;
        let mut rows = vec![row];
        for subagent in &recorded {
            rows.push(self.0.session_row(subagent.id())?);
        }
        let parents: Vec<String> = std::iter::once(session.id())
            .chain(recorded.iter().map(Session::id))
            .map(|h| h.to_string())
            .collect();
        let launches = self
            .launches_serving(&rows, &parents)
            .map_err(read_failed)?;
        let recorded: Vec<&Session> = recorded.iter().collect();
        if stored
            .first()
            .map(|s| Basis::of(s, &recorded, &launches))
            .as_ref()
            != Some(read)
        {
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
        // Its items' states, and its crew's: a subagent's session is recorded only with its
        // main session's.
        for holder in std::iter::once(&*session).chain(crew.iter().copied()) {
            let holder_row = if holder.id() == session.id() {
                row
            } else {
                self.0.session_row(holder.id())?
            };
            for link in holder.links().iter().filter(|l| l.seen_open().is_some()) {
                let reference = self.0.reference_id(link.item()).map_err(write_failed)?;
                diesel::update(
                    session_links::table
                        .filter(session_links::session.eq(holder_row))
                        .filter(session_links::reference.eq(reference)),
                )
                .set((
                    session_links::item_was_open.eq(link.was_open()),
                    session_links::item_open.eq(link.seen_open()),
                ))
                .execute(self.0)
                .map_err(write_failed)?;
            }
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

fn write_failed_path(error: super::sessions::PathEncodingError) -> SaveError {
    SaveError::Unavailable(Box::new(error))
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

    fn record(&mut self, reading: &Reading, now: DateTime<Utc>) -> Result<bool, SaveError> {
        self.connection.write(write_failed, |tx| {
            let mut tables = Tables(tx);
            if !tables.current(reading)? {
                return Ok(false);
            }
            tables.record(reading, now)?;
            Ok(true)
        })
    }

    fn commits(&mut self, session: Handle) -> Result<Vec<RecordedCommit>, StoreError> {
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
            .map(RecordedCommit::try_from)
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
    }

    fn branches(&mut self, session: Handle, folder: &Folder) -> Result<Vec<String>, StoreError> {
        let (Some(checkout), row) = (
            self.connection.worktree_row(folder).map_err(read_failed)?,
            self.connection.session_row(session)?,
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

    fn changes(&mut self, folder: &Folder) -> Result<Vec<RecordedChange>, StoreError> {
        let Some(checkout) = self.connection.worktree_row(folder).map_err(read_failed)? else {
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
                Ok(RecordedChange {
                    seen_at: seen.seen_at.time("seen_at")?,
                    by: seen.by.session()?,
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
            .map(|commit| commit.oid("oid"))
            .collect::<Result<_, ReadError>>()
            .map_err(read_failed)
    }

    fn record_merged(&mut self, common_dir: &Path, commits: &[Oid]) -> Result<(), SaveError> {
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
        crew: &[&Session],
        read: &Basis,
        running: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, SaveError> {
        self.connection.write(write_failed, |tx| {
            Tables(tx).save_work(session, crew, read, running, now)
        })
    }
}

#[cfg(test)]
mod tests {
    use diesel::result::{DatabaseErrorKind, Error as DieselError};

    use super::*;

    #[test]
    fn a_birth_reads_back_as_it_was_stored() {
        for birth in [
            Birth::At(DateTime::from_timestamp(1_700_000_000, 5).unwrap()),
            Birth::Inode {
                device: 64_769,
                inode: 1_234,
            },
        ] {
            let stored = StoredBirth(birth).to_string();
            assert_eq!(
                stored.birth("git_dir_created_at").unwrap(),
                birth,
                "{stored}"
            );
        }
        assert!("inode:1".birth("git_dir_created_at").is_err());
    }

    #[test]
    fn a_broken_constraint_is_a_conflict_and_anything_else_unavailable() {
        let broken = DieselError::DatabaseError(
            DatabaseErrorKind::UniqueViolation,
            Box::new("taken".to_owned()),
        );
        assert!(matches!(write_failed(broken), SaveError::Conflict(_)));
        assert!(matches!(
            write_failed(DieselError::RollbackTransaction),
            SaveError::Unavailable(_)
        ));
    }
}
