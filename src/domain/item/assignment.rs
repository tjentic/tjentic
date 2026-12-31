//! Assignment: which session does a filed item's work, as whoever files the item names it.

use chrono::{DateTime, Utc};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use thiserror::Error;
use uuid::Uuid;

use super::{Created, Request, Title};
use crate::domain::{
    lane::judgement::Judgement,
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
    told: Option<Told>,
}

/// What TJ tells a session that another one gave an item.
#[derive(Debug, Clone)]
struct Told {
    message: Message,
    /// The judgement the message names, which its agent makes before it starts. An app's chat
    /// makes none.
    judgement: Option<Judgement>,
}

impl Assignment {
    /// Give the item `created`, which `request` filed as `title`, to `owner`. The owner is told,
    /// unless it is `filer`, the session that filed it, and is to judge its lane where it was asked
    /// to at `judging`. The message is named after the request and the owner, so repeating the
    /// request never tells one owner twice, and another session the item goes to later is told too.
    pub fn filed(
        request: TypedUuid<Request>,
        created: &Created,
        title: &Title,
        owner: Handle,
        filer: Option<Handle>,
        judging: Option<DateTime<Utc>>,
    ) -> Self {
        let item = created.reference().clone();
        let told = (filer != Some(owner)).then(|| {
            let judgement = judging.map(|at| Judgement::given(owner, item.clone(), at));
            let from = filer.map_or_else(
                || "A person at a shell".to_owned(),
                |filer| format!("Session {filer}"),
            );
            let place = created
                .url()
                .map_or_else(|| item.to_string(), str::to_owned);
            let judge = judgement.as_ref().map_or_default(|judgement| {
                format!(
                    " Before you start its work, call `lane` with the judgement {}, which returns \
                     what to judge its lane by.",
                    judgement.id()
                )
            });
            let text = format!(
                "{from} filed an item for this session, which now owns it: \"{}\", {place}. Read \
                 it, and tell the user you have it.{judge}",
                title.as_str()
            );
            let message = Message::new(
                Self::message_id(request, owner),
                owner,
                Body::new(text).expect("the text is never blank"),
            );
            Told { message, judgement }
        });
        Self { item, owner, told }
    }

    /// The ID of the message that tells `owner` it has the item `request` filed.
    pub(crate) fn message_id(request: TypedUuid<Request>, owner: Handle) -> TypedUuid<Message> {
        TypedUuid::from_untyped_uuid(Uuid::new_v5(
            &request.into_untyped_uuid(),
            owner.to_string().as_bytes(),
        ))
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
        self.told.as_ref().map(|told| &told.message)
    }

    /// The judgement the owner makes before it starts, if it is told to make one.
    pub fn judgement(&self) -> Option<&Judgement> {
        self.told.as_ref()?.judgement.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "claude:019a0000-0000-7000-8000-000000000001";
    const FILER: &str = "codex:019a0000-0000-7000-8000-000000000002";

    fn assignment(filer: Option<&str>) -> Assignment {
        given_to(OWNER, filer)
    }

    fn given_to(owner: &str, filer: Option<&str>) -> Assignment {
        Assignment::filed(
            TypedUuid::from_untyped_uuid(Uuid::from_u128(7)),
            &Created::new(
                Reference::new("github", "github.com/paper/widget", "8").unwrap(),
                Some("https://github.com/paper/widget/issues/8".to_owned()),
            ),
            &Title::parse("Fix the login").unwrap(),
            Handle::parse(owner).unwrap(),
            filer.map(|filer| Handle::parse(filer).unwrap()),
            Some(Utc::now()),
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
    fn an_owner_is_told_what_was_filed_and_by_whom() {
        let told = assignment(Some(FILER));
        let message = told.message().unwrap();
        assert_eq!(message.recipient(), Handle::parse(OWNER).unwrap());
        let text = message.body().as_str();
        for part in [
            FILER,
            "Fix the login",
            "https://github.com/paper/widget/issues/8",
            &told.judgement().unwrap().id().to_string(),
        ] {
            assert!(text.contains(part), "{text}");
        }
        assert!(assignment(None).message().is_some());
    }

    #[test]
    fn a_request_tells_each_owner_once_whoever_repeats_it() {
        let id = |told: Assignment| told.message().unwrap().id();
        let first = id(assignment(Some(FILER)));
        assert_eq!(id(assignment(None)), first);
        assert_ne!(id(given_to(FILER, None)), first);
    }

    #[test]
    fn a_session_that_files_its_own_item_is_told_nothing() {
        assert!(assignment(Some(OWNER)).message().is_none());
    }
}
