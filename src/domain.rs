//! Values and transitions for linked-PR waits, native sessions and tracker links.

pub mod client;
/// Notifications recorded for an exact native session.
pub mod delivery;
/// GitHub issue, pull request and commit identities.
pub mod forge;
/// Durable local entity identifiers.
pub mod id;
/// Creating tracker work items once, across lost replies, restarts and concurrent callers.
pub mod item;
pub mod lane;
pub mod message;
pub mod note;
/// The native session responsible for an item.
pub mod owner;
/// A repository's parts, and the parts a work item affects and needs.
pub mod part;
pub mod plugin;
/// How soon a work item's work comes: P1, P2 or P3.
pub mod priority;
pub mod report;
/// Reviews of a pull request's exact head, and the `review` status they set.
pub mod review;
/// Native sessions, TJ launches, tracker links and worktree claims.
pub mod session;
/// Short lowercase names shared by providers, roles and reasons.
pub mod slug;
pub mod standards;
pub mod subagent;
/// What a session's tab is called.
pub mod tab;
/// Provider-scoped tracker work item references.
pub mod tracker;
/// What a client's account has left, and where work opens when a model is at its limit.
pub mod usage;
/// Decisions made while observing one accepted candidate.
pub mod wait;
