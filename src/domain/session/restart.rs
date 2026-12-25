//! A restart: a session's client is closed between two turns and opened again in the same tab, on
//! the same conversation, with its repository's plugins, skills and notes as they are now. Nothing
//! else in TJ ends a client to start it again: a new need for it is a new [`Reason`].

/// Where restarts are saved.
pub mod ports;

use newtype_uuid::{GenericUuid as _, TypedUuid, TypedUuidKind, TypedUuidTag};

use super::{Conversation, Handle, Start};
use crate::domain::lane::{Setting, judgement::Judgement};

/// What the agent of a session that carries on by itself is told.
const CONTINUE: &str = "TJ restarted this session: it is the same conversation, with its \
                        project's skills and settings as they are now. Go on with the work from \
                        where you stopped.";

/// A restart a conversation is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restart {
    id: TypedUuid<Restart>,
    conversation: Handle,
    reason: Reason,
}

/// A restart's ID is a `TypedUuid<Restart>`.
impl TypedUuidKind for Restart {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("restart");
        TAG
    }
}

/// Why a session restarts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Its work was judged to stay in it, on a lane with this model and effort.
    Lane(Setting),
    /// Its own agent asked, and carries on after it.
    Agent,
    /// A person asked, and types next.
    Person,
}

/// How far a restart is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// It waits for the turn to end.
    Due,
    /// The client opened again.
    Done,
    /// The client stayed open, for this reason.
    Failed(String),
    /// It is no longer needed: a restart for a lane took its place, or the session closed.
    Dropped,
}

impl Restart {
    /// A restart of `conversation` that its own agent or a person asked for.
    pub fn new(conversation: Handle, reason: Reason) -> Self {
        Self::restore(TypedUuid::new_v4(), conversation, reason)
    }

    /// The restart of `conversation` onto `setting` that the answer to `judgement` starts. It
    /// takes the judgement's ID, so one judgement makes one restart.
    pub fn judged(judgement: TypedUuid<Judgement>, conversation: Handle, setting: Setting) -> Self {
        Self::restore(
            TypedUuid::from_untyped_uuid(judgement.into_untyped_uuid()),
            conversation,
            Reason::Lane(setting),
        )
    }

    /// A restart as the store holds it.
    pub fn restore(id: TypedUuid<Self>, conversation: Handle, reason: Reason) -> Self {
        Self {
            id,
            conversation,
            reason,
        }
    }

    /// Its ID.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// The conversation it opens again.
    pub fn conversation(&self) -> Handle {
        self.conversation
    }

    /// Why.
    pub fn reason(&self) -> &Reason {
        &self.reason
    }

    /// Whether it takes the place of `due`, one its conversation already waits for. A lane's does
    /// all that a plain one does and also changes the model, so it is never lost to one.
    pub fn replaces(&self, due: &Self) -> bool {
        matches!(self.reason, Reason::Lane(_)) && !matches!(due.reason, Reason::Lane(_))
    }

    /// What the client starts with next: `fresh`, prepared again as the repository is now, on the
    /// model and effort the conversation runs on, unless the reason changes them.
    pub fn start(&self, fresh: Start) -> Start {
        let setting = match &self.reason {
            Reason::Lane(setting) => Some(setting.clone()),
            Reason::Agent | Reason::Person => fresh.setting.clone(),
        };
        let prompt = match self.reason {
            Reason::Lane(_) | Reason::Agent => Some(CONTINUE.to_owned()),
            Reason::Person => None,
        };
        Start {
            conversation: Conversation::Resume(self.conversation),
            setting,
            prompt,
            ..fresh
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use uuid::Uuid;

    use super::*;
    use crate::domain::{
        client::Client,
        lane::{Ladder, Lane},
        session::Launch,
        standards::Skills,
    };

    #[test]
    fn a_restart_keeps_the_model_unless_a_lane_changes_it_and_goes_on_unless_a_person_asked() {
        let conversation = Handle::new(Client::Claude, Uuid::new_v4());
        let ladder = Ladder::default();
        let runs_on = ladder.setting(Lane::L4, Client::Claude);
        let judged = ladder.setting(Lane::L2, Client::Claude);
        for (reason, setting, goes_on) in [
            (Reason::Lane(judged.clone()), judged, true),
            (Reason::Agent, runs_on, true),
            (Reason::Person, runs_on, false),
        ] {
            let fresh = Start {
                launch: TypedUuid::<Launch>::new_v4(),
                conversation: Conversation::New,
                folder: PathBuf::from("project"),
                plugins: Vec::new(),
                always_on: Skills::new([]),
                listing: 0,
                personal: Vec::new(),
                notes: None,
                setting: Some(runs_on.clone()),
                title: None,
                tab_named: false,
                prompt: Some("the first launch's own".to_owned()),
                scratch: PathBuf::from("scratch"),
            };

            let start = Restart::new(conversation, reason.clone()).start(fresh);

            assert_eq!(start.conversation, Conversation::Resume(conversation));
            assert_eq!(start.setting.as_ref(), Some(setting), "{reason:?}");
            assert_eq!(start.prompt.as_deref(), goes_on.then_some(CONTINUE));
        }
    }
}
