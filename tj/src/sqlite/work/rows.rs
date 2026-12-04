//! The rows a look reads, each selected by name, so a column added or reordered can't swap
//! values.

use diesel::{NullableExpressionMethods, Queryable, Selectable, sqlite::Sqlite};

use crate::sqlite::schema::{
    checkout_changes, session_commits, session_pulls, sessions, worktrees,
};

/// A session as a joined, possibly absent, row of `sessions`: host and UUID, NULL together.
#[derive(Queryable, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(super) struct JoinedSession {
    #[diesel(select_expression = sessions::host.nullable())]
    pub(super) host: Option<String>,
    #[diesel(select_expression = sessions::native_id.nullable())]
    pub(super) native_id: Option<String>,
}

/// A session's work columns.
#[derive(Queryable, Selectable)]
#[diesel(table_name = sessions, check_for_backend(Sqlite))]
pub(super) struct WorkColumns {
    pub(super) work: String,
    pub(super) outcome: Option<String>,
    pub(super) outcome_item: Option<i64>,
    pub(super) outcome_head: Option<String>,
    pub(super) declarer: Option<String>,
    pub(super) summary: Option<String>,
    pub(super) finished_at: Option<String>,
}

/// A row of `session_pulls`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = session_pulls, check_for_backend(Sqlite))]
pub(super) struct Pull {
    pub(super) repository: String,
    pub(super) number: i64,
    pub(super) link: String,
    pub(super) oid: Option<String>,
    pub(super) linked_at: String,
}

/// A row of `worktrees`, with its starter.
#[derive(Queryable, Selectable)]
#[diesel(table_name = worktrees, check_for_backend(Sqlite))]
pub(super) struct Worktree {
    pub(super) path: String,
    pub(super) git_dir: String,
    pub(super) git_dir_created_at: String,
    pub(super) common_dir: String,
    pub(super) branch: Option<String>,
    pub(super) head: Option<String>,
    #[diesel(embed)]
    pub(super) starter: JoinedSession,
    pub(super) head_log_at: Option<String>,
    pub(super) head_log_oid: Option<String>,
    pub(super) seen_at: String,
}

/// A row of `session_commits`, with the checkout it was made in.
#[derive(Queryable, Selectable)]
#[diesel(table_name = session_commits, check_for_backend(Sqlite))]
pub(super) struct Commit {
    #[diesel(select_expression = worktrees::path)]
    pub(super) path: String,
    #[diesel(select_expression = worktrees::git_dir)]
    pub(super) git_dir: String,
    #[diesel(select_expression = worktrees::git_dir_created_at)]
    pub(super) git_dir_created_at: String,
    #[diesel(select_expression = worktrees::common_dir)]
    pub(super) common_dir: String,
    pub(super) oid: String,
    pub(super) branch: Option<String>,
    pub(super) committed_at: String,
    pub(super) shared: bool,
    pub(super) recorded_at: String,
}

/// A row of `checkout_changes`, with the session it was dated to.
#[derive(Queryable, Selectable)]
#[diesel(table_name = checkout_changes, check_for_backend(Sqlite))]
pub(super) struct Change {
    pub(super) path: String,
    pub(super) content: String,
    pub(super) seen_at: String,
    #[diesel(embed)]
    pub(super) by: JoinedSession,
}

/// A change a checkout's record holds: its path and content.
#[derive(Queryable, Selectable)]
#[diesel(table_name = checkout_changes, check_for_backend(Sqlite))]
pub(super) struct Content {
    pub(super) path: String,
    pub(super) content: String,
}
