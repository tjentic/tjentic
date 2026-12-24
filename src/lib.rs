//! `tj`, `TJentic`'s command: its store of sessions, items, handoffs, linked-PR waits and messages,
//! recovery of saved Claude and Codex conversations, trackers and reviews.

/// Keeping the computer from idle-sleeping while a review runs.
pub mod awake;
/// Azure Boards work items through the Azure DevOps REST API.
pub mod azure;
/// Claude Code's own screen, as TJ starts it.
pub mod claude;
/// Codex, as TJ starts it.
pub mod codex;
/// Child processes the tracker adapters run to completion.
mod command;
pub mod config;
/// Values and transitions shared by the native adapters.
pub mod domain;
/// Text from files and other programs, made safe to show on the developer's terminal.
pub mod escape;
/// One-line excerpts of text another program wrote, for error messages.
mod excerpt;
/// TJ's folders and the clients' profiles, as the environment names them, and folders created for
/// their user alone.
pub mod folders;
/// GitHub's closing pull-request links.
pub mod github;
/// The clients' headless modes, as a review runs them.
pub mod headless;
/// Saved native conversations.
pub mod history;
pub mod ipc;
/// The plugin marketplace's manifest.
pub mod marketplace;
pub mod notes;
/// The operating system's process table, and the process groups a session starts and ends.
pub mod processes;
/// What a project selects in its own files: its plugins, and the trackers for new items.
pub mod project;
/// Each plugin revision's tree on disk.
pub mod revisions;
/// TJ's store, `store.sqlite3` in its state folder.
pub mod sqlite;
/// The terminal a handoff opens its recipient's tab in: Kitty, through its remote control.
pub mod terminal;
/// The update check: an installed `tj` whose branch moved rebuilds itself before a session starts.
pub mod update;
/// A project's registered Git worktrees.
pub mod workspace;
/// Registered Git worktrees, their filesystem identities and their default branch's files.
pub mod worktree;
