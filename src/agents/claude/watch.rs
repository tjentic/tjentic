use serde::Serialize;
use std::{
    io::{self, Write},
    path::Path,
};
use thiserror::Error;

use crate::{
    agents::notices::{Transport, TransportError},
    domain::{
        delivery::{Failure, Notice, Receipt, Submission},
        message::Message,
    },
};

/// Gives a Claude session its notices and messages, each a line of JSON on standard output, which
/// the session's monitor shows.
pub struct Monitor;

#[derive(Serialize)]
struct Event<'a> {
    id: u64,
    item: &'a str,
    pr: String,
    revision: &'a str,
    reason: &'a str,
    profile: &'a Path,
    thread: String,
}

/// A message for the session, as the monitor's event.
#[derive(Serialize)]
struct Told<'a> {
    message: String,
    text: &'a str,
}

impl Monitor {
    /// Write `event` as one line of JSON and flush it.
    fn emit(event: &impl Serialize) -> Submission<TransportError> {
        let mut line = serde_json::to_vec(event)
            .map_err(|e| Failure::Unsubmitted(TransportError::new(SendError::Encode(e))))?;
        line.push(b'\n');
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(&line)
            .and_then(|()| stdout.flush())
            .map_err(|e| Failure::Uncertain(TransportError::new(SendError::Write(e))))?;
        Ok(Receipt::Emitted)
    }
}

/// An event couldn't be given to Claude's monitor.
#[derive(Debug, Error)]
pub enum SendError {
    /// It couldn't be written as JSON.
    #[error("could not encode the Claude monitor event")]
    Encode(#[source] serde_json::Error),
    /// Standard output took none or part of it.
    #[error("could not finish writing the Claude monitor event")]
    Write(#[source] io::Error),
}

impl Transport for Monitor {
    fn prepare(&self, _: &Notice) -> Result<(), TransportError> {
        Ok(())
    }

    fn send(&self, notice: &Notice) -> Submission<TransportError> {
        Self::emit(&Event {
            id: notice.id().get(),
            item: notice.item().as_str(),
            pr: notice.pr().to_string(),
            revision: notice.revision().as_str(),
            reason: notice.reason(),
            profile: notice.owner().profile(),
            thread: notice.owner().thread().to_string(),
        })
    }

    fn can_tell(&self) -> Result<(), TransportError> {
        Ok(())
    }

    fn tell(&self, message: &Message) -> Submission<TransportError> {
        Self::emit(&Told {
            message: message.id().to_string(),
            text: message.body().as_str(),
        })
    }

    fn watching(&self, command: &str) -> Option<String> {
        Some(format!(
            "start native Bash with run_in_background=true and command `{command}`"
        ))
    }
}
