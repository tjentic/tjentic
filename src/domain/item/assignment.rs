//! Assignment: which session does a filed item's work, as whoever files the item names it.

use newtype_uuid::{GenericUuid as _, TypedUuid};
use thiserror::Error;

use super::{Created, Request, Title};
use crate::domain::{
    message::{Body, Message},
    session::{Handle, HandleError},
    tracker::Reference,
};

/// Who does a new item's work, as its filer names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Assignee {
    /// The session that files the item.
    Caller,
    /// Another session.
    Session(Handle),
    /// No session yet, so the item is listed as unowned.
    Nobody,
}

/// Text names no assignee.
#[derive(Debug, Error)]
#[error("`{text}` names no owner: give `self`, `none` or a session such as claude:UUID")]
pub struct AssigneeError {
    text: String,
    #[source]
    source: HandleError,
}

impl Assignee {
    /// The word for the session that files the item.
    pub const CALLER: &str = "self";
    /// The word for no session.
    pub const NOBODY: &str = "none";

    /// Read `self`, `none` or a session's handle.
    pub fn parse(text: &str) -> Result<Self, AssigneeError> {
        match text {
            Self::CALLER => Ok(Self::Caller),
            Self::NOBODY => Ok(Self::Nobody),
            _ => Handle::parse(text)
                .map(Self::Session)
                .map_err(|source| AssigneeError {
                    text: text.to_owned(),
                    source,
                }),
        }
    }
}

/// A filed item and the session that owns its work, with what TJ tells that session.
#[derive(Debug, Clone)]
pub struct Assignment {
    item: Reference,
    owner: Handle,
    message: Option<Message>,
}

impl Assignment {
    /// Give the item `created`, which `request` filed as `title`, to `owner`. The owner is told,
    /// unless it is `filer`, the session that filed it. The message is named after the request,
    /// so repeating the request never tells the owner twice.
    pub fn filed(
        request: TypedUuid<Request>,
        created: &Created,
        title: &Title,
        owner: Handle,
        filer: Option<Handle>,
    ) -> Self {
        let item = created.reference().clone();
        let message = (filer != Some(owner)).then(|| {
            let from = filer.map_or_else(
                || "A person at a shell".to_owned(),
                |filer| format!("Session {filer}"),
            );
            let place = created
                .url()
                .map_or_else(|| item.to_string(), str::to_owned);
            let text = format!(
                "{from} filed an item for this session, which now owns it: \"{}\", {place}. Read \
                 it, and tell the user you have it.",
                title.as_str()
            );
            Message::new(
                TypedUuid::from_untyped_uuid(request.into_untyped_uuid()),
                owner,
                Body::new(text).expect("the text is never blank"),
            )
        });
        Self {
            item,
            owner,
            message,
        }
    }

    /// Record that `owner` already does the work of `item`, which tells it nothing.
    pub fn kept(item: Reference, owner: Handle) -> Self {
        Self {
            item,
            owner,
            message: None,
        }
    }

    /// The item.
    pub fn item(&self) -> &Reference {
        &self.item
    }

    /// The session that owns its work.
    pub fn owner(&self) -> Handle {
        self.owner
    }

    /// What TJ tells the owner; `None` when the owner filed the item itself.
    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const OWNER: &str = "claude:019a0000-0000-7000-8000-000000000001";
    const FILER: &str = "codex:019a0000-0000-7000-8000-000000000002";

    fn assignment(filer: Option<&str>) -> Assignment {
        Assignment::filed(
            TypedUuid::from_untyped_uuid(Uuid::from_u128(7)),
            &Created::new(
                Reference::new("github", "github.com/paper/widget", "8").unwrap(),
                Some("https://github.com/paper/widget/issues/8".to_owned()),
            ),
            &Title::parse("Fix the login").unwrap(),
            Handle::parse(OWNER).unwrap(),
            filer.map(|filer| Handle::parse(filer).unwrap()),
        )
    }

    #[test]
    fn an_assignee_is_the_caller_nobody_or_a_session() {
        assert_eq!(Assignee::parse("self").unwrap(), Assignee::Caller);
        assert_eq!(Assignee::parse("none").unwrap(), Assignee::Nobody);
        assert_eq!(
            Assignee::parse(OWNER).unwrap(),
            Assignee::Session(Handle::parse(OWNER).unwrap())
        );
        let error = Assignee::parse("me").unwrap_err().to_string();
        assert!(error.contains("`me` names no owner"), "{error}");
    }

    #[test]
    fn an_owner_is_told_what_was_filed_and_by_whom_under_the_requests_own_id() {
        let told = assignment(Some(FILER));
        let message = told.message().unwrap();
        assert_eq!(message.id().into_untyped_uuid(), Uuid::from_u128(7));
        assert_eq!(message.recipient(), Handle::parse(OWNER).unwrap());
        let text = message.body().as_str();
        for part in [
            FILER,
            "Fix the login",
            "https://github.com/paper/widget/issues/8",
        ] {
            assert!(text.contains(part), "{text}");
        }
        assert!(assignment(None).message().is_some());
    }

    #[test]
    fn a_session_that_files_its_own_item_is_told_nothing() {
        assert!(assignment(Some(OWNER)).message().is_none());
    }
}
