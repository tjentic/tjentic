//! `TJentic`'s native component: linked-PR waits and their delivery receipts, the native session
//! store, and recovery of saved Claude and Codex conversations.

/// Azure Boards work items through the Azure DevOps REST API.
pub mod azure;
/// Child processes the tracker adapters run to completion.
mod child;
pub mod config;
/// Values and transitions shared by the native adapters.
pub mod domain;
/// Text from files and other programs, made safe to show on the developer's terminal.
pub mod escape;
/// One-line excerpts of text another program wrote, for error messages.
mod excerpt;
/// GitHub's closing pull-request links.
pub mod github;
/// The clients' headless modes, as a review runs them.
pub mod headless;
/// Saved native conversations.
pub mod history;
pub mod ipc;
/// The plugin marketplace's manifest.
pub mod marketplace;
/// The operating system's process table.
pub mod processes;
/// What a project selects in its own files: its plugins, and the trackers for new items.
pub mod project;
/// Each plugin revision's tree on disk.
pub mod revisions;
/// The SQLite repository shared with managed terminal sessions.
pub mod sqlite;
/// What every open agent tab is doing, gathered from the terminal, the clients and GitHub.
pub mod status;
/// The terminals TJ's sessions run in.
pub mod terminal;
/// A project's registered Git worktrees.
pub mod workspace;
/// Registered Git worktrees, their filesystem identities and their default branch's files.
pub mod worktree;
