use std::error::Error;

use crate::domain::{
    client::Client,
    delivery::{Notice, Submission},
    message::Message,
};

/// Gives one client's sessions what waits for them.
pub trait Transport {
    /// The client whose sessions it reaches.
    const HOST: Client;
    /// Why a session can't be given anything now.
    type PreflightError: Error + Send + Sync + 'static;
    /// Why the client didn't take what it was sent.
    type SendError: Error + Send + Sync + 'static;

    /// Whether `notice` can be sent now, which [`Self::send`] does.
    fn prepare(&self, notice: &Notice) -> Result<(), Self::PreflightError>;
    /// Give `notice` to the session it is for.
    fn send(&self, notice: &Notice) -> Submission<Self::SendError>;

    /// Whether a running session can be given a message now, which [`Self::tell`] does.
    fn can_tell(&self) -> Result<(), Self::PreflightError>;
    /// Give `message` to the session it is for.
    fn tell(&self, message: &Message) -> Submission<Self::SendError>;
}
