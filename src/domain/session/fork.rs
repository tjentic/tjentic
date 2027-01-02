//! A fork: a copy of a conversation, made for one task. Its client starts with everything the
//! original said, and the original never sees what the copy does.

use newtype_uuid::TypedUuid;

use super::{Conversation, Handle, Launch, Start};

/// What tells a copy whose work is whose. Without it, a copy may take the original's unfinished
/// work for its own.
const COPY: &str = "You are a copy of another conversation, made for the one task below. The \
                    original carries on with everything before this message, and keeps its work \
                    item. Do only this task.";

/// What a copy in a tab of its own is told of the folder it opens in.
const TAB: &str = "Change files only in a worktree of your own: the original still uses this one.";

/// What a copy that is a subagent is told.
const SUBAGENT: &str = "Work in this folder, and report back when the task is done.";

/// A copy of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fork {
    /// The original.
    pub from: Handle,
    /// Where the copy works.
    pub into: Destination,
}

/// Where a copy works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// In a tab of its own.
    Tab,
    /// Without a screen, for the original.
    Subagent,
}

impl Fork {
    /// `fresh`, which is prepared as for any new tab or subagent, as a start of this copy: with
    /// the original's history before its task.
    pub fn start(&self, fresh: Start) -> Start {
        let task = fresh.prompt.as_deref().unwrap_or_default();
        Start {
            conversation: Conversation::Fork(self.from),
            prompt: Some(self.message(fresh.launch, task)),
            ..fresh
        }
    }

    /// The first message of the copy that `launch` opens for `task`. It names the launch, which
    /// tells the copy's conversation from the original's.
    pub fn message(&self, launch: TypedUuid<Launch>, task: &str) -> String {
        format!("{}\n{}\n\n{task}", self.notice(), Launch::label(launch))
    }

    /// The first message of the copy that an app opens for a handoff's `assignment`, whose first
    /// line stays first: the chat takes the handoff by it.
    pub fn assign(&self, assignment: &str) -> String {
        let (handoff, task) = assignment.split_once('\n').unwrap_or((assignment, ""));
        format!("{handoff}\n{}\n{task}", self.notice())
    }

    fn notice(&self) -> String {
        let place = match self.into {
            Destination::Tab => TAB,
            Destination::Subagent => SUBAGENT,
        };
        format!("{COPY} {place}")
    }

    /// Whether `message` is one that a copy starts with.
    pub fn starts_with(message: &str) -> bool {
        message.starts_with(COPY)
    }
}
