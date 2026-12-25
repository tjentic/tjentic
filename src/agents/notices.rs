use std::error::Error;

use crate::domain::{
    delivery::{Notice, Submission},
    message::Message,
};

/// Gives one agent's sessions what waits for them.
pub trait Transport: Sync {
    /// Whether `notice` can be sent now, which [`Self::send`] does.
    fn prepare(&self, notice: &Notice) -> Result<(), TransportError>;
    /// Give `notice` to the session it is for.
    fn send(&self, notice: &Notice) -> Submission<TransportError>;

    /// Whether a running session can be given anything now: a message, which [`Self::tell`]
    /// does, or a notice.
    fn can_tell(&self) -> Result<(), TransportError>;
    /// Give `message` to the session it is for.
    fn tell(&self, message: &Message) -> Submission<TransportError>;

    /// How a session is told to run `command`, a `tj watch` of its own, in the background, for
    /// an agent whose sessions receive what waits for them that way. `None` for one that TJ
    /// itself wakes.
    fn watching(&self, command: &str) -> Option<String>;
}

/// An agent couldn't be given something, in its own words.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct TransportError(Box<dyn Error + Send + Sync>);

impl TransportError {
    /// The failure `error`.
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }
}
