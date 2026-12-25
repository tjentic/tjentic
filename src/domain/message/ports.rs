use std::error::Error;

use newtype_uuid::TypedUuid;
use thiserror::Error;

use super::Message;
use crate::domain::session::Handle;

/// A message could not be sent.
#[derive(Debug, Error)]
pub enum SendError {
    /// The store holds another recipient or body under this ID.
    #[error("message {id} was already sent with other content")]
    Conflict {
        /// The sender's name for the message.
        id: TypedUuid<Message>,
    },
    /// The store could not write it, or holds one under its ID that it cannot read.
    #[error("cannot store the message")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// A session's pending messages could not be read.
#[derive(Debug, Error)]
pub enum PendingError {
    /// The store could not read them, or holds one it cannot read.
    #[error("cannot read the pending messages")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// A message's delivery could not be recorded.
#[derive(Debug, Error)]
pub enum RecordReceiptError {
    /// The store holds no message under this ID for the session.
    #[error("no message {id} was sent to this session")]
    UnknownMessage {
        /// The ID the session named.
        id: TypedUuid<Message>,
    },
    /// The store could not record it.
    #[error("cannot record the message's receipt")]
    Unavailable(#[source] Box<dyn Error + Send + Sync>),
}

/// The durable record of messages and of which ones their sessions have been given.
#[expect(
    async_fn_in_trait,
    reason = "TJ runs tokio's single-threaded runtime, so no caller needs a Send future"
)]
pub trait Messages {
    /// Store a message. Sending the same message again stores nothing new.
    async fn send(&self, message: &Message) -> Result<(), SendError>;

    /// The session's messages without a receipt, in the order they were first sent.
    async fn pending(&self, session: &Handle) -> Result<Vec<Message>, PendingError>;

    /// Record that the session's driver delivered the message, so it is not pending again.
    /// Recording it again changes nothing.
    async fn record_receipt(
        &self,
        session: &Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), RecordReceiptError>;
}
