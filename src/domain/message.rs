//! Messages: text addressed to one session, stored until its driver delivers it.

/// The store that keeps messages until each is delivered.
pub mod ports;

use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;

use super::session::Handle;

/// What a message says.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Body(String);

/// A body is empty or only whitespace.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a message must have text other than whitespace")]
pub struct EmptyBody;

impl Body {
    /// Accept text with at least one character that isn't whitespace.
    pub fn new(text: String) -> Result<Self, EmptyBody> {
        if text.trim().is_empty() {
            Err(EmptyBody)
        } else {
            Ok(Self(text))
        }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What TJ knows of a message it gave to its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Receipt {
    /// It is being given to the session, so nothing else gives it meanwhile.
    Claimed,
    /// It may have reached the session.
    Uncertain,
    /// It reached the session.
    Delivered,
}

impl Receipt {
    /// The name the store keeps it under.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "claimed",
            Self::Uncertain => "uncertain",
            Self::Delivered => "delivered",
        }
    }
}

/// Text for one session. The sender names it before sending, so sending it again is the same
/// message, not a second one.
#[derive(Debug, Clone)]
pub struct Message {
    id: TypedUuid<Self>,
    recipient: Handle,
    body: Body,
}

impl TypedUuidKind for Message {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("message");
        TAG
    }
}

impl Message {
    /// A message the sender has named.
    pub fn new(id: TypedUuid<Self>, recipient: Handle, body: Body) -> Self {
        Self {
            id,
            recipient,
            body,
        }
    }

    /// A message as the store holds it, with its body checked again.
    pub(crate) fn restore(
        id: TypedUuid<Self>,
        recipient: Handle,
        body: String,
    ) -> Result<Self, EmptyBody> {
        Ok(Self::new(id, recipient, Body::new(body)?))
    }

    /// The sender's name for it.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// The session it is for.
    pub fn recipient(&self) -> Handle {
        self.recipient
    }

    /// What it says.
    pub fn body(&self) -> &Body {
        &self.body
    }

    /// Whether `other` is this message sent again: the same ID, recipient and body.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.id == other.id && self.recipient == other.recipient && self.body == other.body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_needs_text_other_than_whitespace() {
        assert_eq!(Body::new(String::new()), Err(EmptyBody));
        assert_eq!(Body::new(" \n\t".to_owned()), Err(EmptyBody));
        assert_eq!(Body::new(" done\n".to_owned()).unwrap().as_str(), " done\n");
    }
}
