use std::error::Error;
use tj::domain::{
    client::Client,
    delivery::{Notice, Submission},
    message::Message,
};

pub(crate) mod claude {
    pub(crate) mod watch;
}
pub(crate) mod codex {
    pub(crate) mod watch;
}

pub(crate) trait Transport {
    const HOST: Client;
    type PreflightError: Error + Send + Sync + 'static;
    type SendError: Error + Send + Sync + 'static;

    fn prepare(&self, notice: &Notice) -> Result<(), Self::PreflightError>;
    fn send(&self, notice: &Notice) -> Submission<Self::SendError>;

    /// Whether a running session can be given a message now, which [`Self::tell`] does.
    fn can_tell(&self) -> Result<(), Self::PreflightError>;
    /// Give `message` to the session it is for.
    fn tell(&self, message: &Message) -> Submission<Self::SendError>;
}
