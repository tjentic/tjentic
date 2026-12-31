//! A subagent: a piece of work a session's agent gave to another agent, on a lane of its own. TJ
//! runs it without a screen for the tab whose agent asked, and keeps what it said.

/// Where subagents are saved, and what runs one.
pub mod ports;

use std::path::{Path, PathBuf};

use newtype_uuid::{GenericUuid as _, TypedUuid, TypedUuidKind, TypedUuidTag};

use super::{
    lane::judgement::Judgement,
    session::{Handle, Wrapper},
};

/// What TJ tells a subagent about itself, whichever client it runs on.
pub const HINT: &str = "You are a subagent: another agent gave you this task, and reads your last \
                        message, so end with everything it needs from you. Nobody answers \
                        questions while you work. A call that needs the user's yes is refused: do \
                        what you can without it, and say what you couldn't do. You can't start \
                        other agents or tabs.";

/// One piece of work given to another agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subagent {
    id: TypedUuid<Subagent>,
    tab: Wrapper,
    asker: Handle,
    parent: Handle,
    folder: PathBuf,
    state: State,
}

/// A subagent's ID is a `TypedUuid<Subagent>`.
impl TypedUuidKind for Subagent {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("subagent");
        TAG
    }
}

/// How far a subagent is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Its tab's `tj`, or its chat's, is about to start it.
    Waiting,
    /// It works.
    Running,
    /// It said this.
    Finished(Finished),
    /// It ended without an answer, for this reason.
    Failed(String),
    /// It was stopped, or its tab or its chat's app closed.
    Stopped,
}

/// What a subagent came back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// Its last message.
    pub message: String,
    /// Each call its client refused because it needed the user's yes.
    pub refused: Vec<String>,
}

impl State {
    /// Whether nothing more comes of it.
    pub fn ended(&self) -> bool {
        !matches!(self, Self::Waiting | Self::Running)
    }
}

impl Subagent {
    /// The subagent that the answer to `judgement` starts in `folder`, for the tab of the `tj`
    /// process `tab`. It takes the judgement's ID, so one judgement starts one.
    pub fn new(judgement: &Judgement, tab: Wrapper, folder: PathBuf) -> Self {
        Self {
            id: TypedUuid::from_untyped_uuid(judgement.id().into_untyped_uuid()),
            tab,
            asker: judgement.asker(),
            parent: judgement.asker(),
            folder,
            state: State::Waiting,
        }
    }

    /// A subagent as the store holds it.
    pub fn restore(
        id: TypedUuid<Self>,
        tab: Wrapper,
        asker: Handle,
        parent: Handle,
        folder: PathBuf,
        state: State,
    ) -> Self {
        Self {
            id,
            tab,
            asker,
            parent,
            folder,
            state,
        }
    }

    /// Its ID.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// The judgement that started it, which holds its task, lane, model and effort.
    pub fn judgement(&self) -> TypedUuid<Judgement> {
        TypedUuid::from_untyped_uuid(self.id.into_untyped_uuid())
    }

    /// The `tj` process whose tab it belongs to, which starts it and ends it with the tab. One that
    /// an app's chat asked for is its own process's once that has begun it.
    pub fn tab(&self) -> Wrapper {
        self.tab
    }

    /// The conversation that asked for it, whose permissions it has.
    pub fn asker(&self) -> Handle {
        self.asker
    }

    /// The conversation it reports to: the last its tab is known to have had open since it asked.
    pub fn parent(&self) -> Handle {
        self.parent
    }

    /// The folder it works in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// How far it is.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Whether `conversation`, open in the tab of the `tj` process `tab`, may ask about it and
    /// stop it: any in its own tab, and after a crash the one that asked for it or the last that
    /// tab had, wherever that is open.
    pub fn answers_to(&self, conversation: Handle, tab: Option<Wrapper>) -> bool {
        tab == Some(self.tab) || [self.asker, self.parent].contains(&conversation)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::*;
    use crate::domain::client::Client;

    #[test]
    fn a_subagent_answers_to_its_tab_and_to_the_conversations_that_tab_had() {
        let handle = || Handle::new(Client::Claude, Uuid::new_v4());
        let (asker, parent, other) = (handle(), handle(), handle());
        let (tab, elsewhere) = (Wrapper::new(7, Utc::now()), Wrapper::new(8, Utc::now()));
        let folder = PathBuf::from("/work");
        let id = TypedUuid::new_v4();
        let subagent = Subagent::restore(id, tab, asker, parent, folder, State::Running);

        for (conversation, open_in, may) in [
            (asker, Some(elsewhere), true),
            (parent, Some(elsewhere), true),
            (parent, None, true),
            (other, Some(tab), true),
            (other, Some(elsewhere), false),
            (other, None, false),
        ] {
            assert_eq!(subagent.answers_to(conversation, open_in), may);
        }
    }
}
