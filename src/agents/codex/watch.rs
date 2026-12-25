use std::{io, path::Path, process::Stdio};
use thiserror::Error;

use crate::{
    agents::notices::Transport,
    development::CommandExt as _,
    domain::{
        client::Client,
        delivery::{Failure, Notice, Receipt, Submission},
        message::Message,
    },
};

/// Wakes a Codex session by queueing a notice for its thread.
pub struct Queue;

impl Queue {
    /// Whether TJ checks a thread before waking it. Until it does, the runtime's poller sends no
    /// Codex notice: each stays pending, without a failure logged every round, until the session is
    /// next opened through TJ, which gives it the notice in its first prompt.
    pub const CHECKS_THREADS: bool = false;
}

/// A Codex wake can't be checked yet.
#[derive(Debug, Error)]
pub enum PrepareError {
    /// Before a wake, TJ must check the thread with its own code: that it exists, belongs to the
    /// item's worktree and runs on the pinned plugins. Until it can, the notice stays pending.
    #[error(
        "TJ can't yet check a Codex thread before waking it, so the notice waits for the session's next tj recover"
    )]
    Unchecked,
}

/// `codex queue` didn't take a notice or a message.
#[derive(Debug, Error)]
pub enum SendError {
    /// It didn't start.
    #[error("could not start codex queue")]
    Start(#[source] io::Error),
    /// Its answer couldn't be read.
    #[error("could not read the Codex queue acknowledgement")]
    Acknowledgement(#[source] io::Error),
    /// It failed, saying this.
    #[error("Codex queue failed: {0}")]
    Rejected(String),
}

impl Transport for Queue {
    const HOST: Client = Client::Codex;
    type PreflightError = PrepareError;
    type SendError = SendError;

    fn prepare(&self, _: &Notice) -> Result<(), PrepareError> {
        Err(PrepareError::Unchecked)
    }

    fn can_tell(&self) -> Result<(), PrepareError> {
        Err(PrepareError::Unchecked)
    }

    fn tell(&self, message: &Message) -> Submission<SendError> {
        // The profile is the one this process runs with, as for the session it watches.
        let thread = message.recipient().native_id().to_string();
        Self::queue(&thread, message.body().as_str(), None)
    }

    fn send(&self, notice: &Notice) -> Submission<SendError> {
        let owner = notice.owner();
        Self::queue(
            &owner.thread().to_string(),
            &notice.to_string(),
            Some(owner.profile()),
        )
    }
}

impl Queue {
    /// Queue `text` for `thread` in the Codex profile `profile`, or this process's own.
    fn queue(thread: &str, text: &str, profile: Option<&Path>) -> Submission<SendError> {
        let mut command = std::process::Command::new("codex");
        command.on_own_profiles();
        if let Some(profile) = profile {
            command.env("CODEX_HOME", profile);
        }
        let child = command
            .args(["queue", "--thread", thread, "--resume", "--message", text])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Failure::Unsubmitted(SendError::Start(error)))?;
        let output = child
            .wait_with_output()
            .map_err(|error| Failure::Uncertain(SendError::Acknowledgement(error)))?;
        if !output.status.success() {
            return Err(Failure::Uncertain(SendError::Rejected(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            )));
        }
        // A resume warning can follow a successful enqueue. Replaying would duplicate it.
        if !output.stderr.is_empty() {
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
        }
        Ok(Receipt::Queued)
    }
}
