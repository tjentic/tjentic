//! `TJentic`'s native component: linked-PR waits and their delivery receipts, the native session
//! store, and recovery of saved Claude and Codex conversations.

/// Azure Boards work items through the Azure DevOps REST API.
pub mod azure;
/// Child processes the tracker adapters run to completion.
mod child;
pub mod config;
/// Values and transitions shared by the native adapters.
pub mod domain;
/// One-line excerpts of text another program wrote, for error messages.
mod excerpt;
/// GitHub's closing pull-request links.
pub mod github;
/// Saved native conversations.
pub mod history;
/// The operating system's process table.
pub mod processes;
/// The trackers a project selects for new items.
pub mod project;
/// The SQLite repository shared with managed terminal sessions.
pub mod sqlite;
/// A project's registered Git worktrees.
pub mod workspace;
/// Registered Git worktrees and their filesystem identities.
pub mod worktree;

/// The native session identifier used by both supported hosts.
pub use uuid::Uuid;
