//! A fork: a copy of a conversation, made for one task. Its client starts with everything the
//! original said, and the original never sees what the copy does.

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
    /// the original's history before its task. The first message names the launch, which tells
    /// the copy's conversation from the original's.
    pub fn start(&self, fresh: Start) -> Start {
        let place = match self.into {
            Destination::Tab => TAB,
            Destination::Subagent => SUBAGENT,
        };
        let task = fresh.prompt.as_deref().unwrap_or_default();
        let prompt = format!("{COPY} {place}\n{}\n\n{task}", Launch::label(fresh.launch));
        Start {
            conversation: Conversation::Fork(self.from),
            prompt: Some(prompt),
            ..fresh
        }
    }
}
