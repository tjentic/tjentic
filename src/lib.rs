//! `tj`, `TJentic`'s command: its store of sessions, items, handoffs, linked-PR waits and messages,
//! recovery of saved Claude and Codex conversations, trackers and reviews.

/// The agents TJ starts, and what gives a running session its notices.
pub mod agents;
pub mod app;
/// Keeping the computer from idle-sleeping while a review runs.
pub mod awake;
/// Azure Boards work items through the Azure DevOps REST API.
pub mod azure;
/// Child processes the tracker adapters run to completion.
mod command;
pub mod config;
pub mod development;
/// Values and transitions shared by the native adapters.
pub mod domain;
/// Text from files and other programs, made safe to show on the developer's terminal.
pub mod escape;
/// One-line excerpts of text another program wrote, for error messages.
mod excerpt;
/// TJ's folders and the clients' profiles, as the environment names them, and folders created for
/// their user alone.
pub mod folders;
pub mod gates;
/// GitHub's closing pull-request links.
pub mod github;
/// Saved native conversations.
pub mod history;
pub mod ipc;
pub mod lessons;
pub mod notes;
/// The marketplace, each plugin revision's tree on disk, and Claude's record of its installs.
pub mod plugins;
/// The operating system's process table, and the process groups a session starts and ends.
pub mod processes;
/// What a project selects in its own files: its plugins, and the trackers for new items.
pub mod project;
/// The clients' headless modes, as a review runs them.
pub mod review;
pub mod session;
pub mod setup;
/// A Bash command, read without running it: the files it writes and the commands it runs.
pub mod shell;
/// Which skills some work needs, and which of them an agent has.
pub mod skills;
/// TJ's store, one `SQLite` file in its state folder.
pub mod sqlite;
pub mod terminal;
mod tools;
/// The update check: an installed `tj` whose branch moved rebuilds itself before a session starts.
pub mod update;
/// A project's registered Git worktrees.
pub mod workspace;
/// Registered Git worktrees, their filesystem identities and their default branch's files.
pub mod worktree;
