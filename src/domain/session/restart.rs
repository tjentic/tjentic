//! A restart: a session's client is closed between two turns and opened again in the same tab, on
//! the same conversation, with its repository's plugins, skills and notes as they are now. Nothing
//! else in TJ ends a client to start it again: a new need for it is a new [`Reason`].

/// Where restarts are saved.
pub mod ports;

use newtype_uuid::{GenericUuid as _, TypedUuid, TypedUuidKind, TypedUuidTag};

use super::{Handle, Launch};
use crate::domain::lane::{Setting, judgement::Judgement};

/// What TJ tells every agent about restarting, whichever client it runs on.
pub const HINT: &str = "tj restart opens this conversation again in the same place once your \
                        turn ends, with the project's skills and settings as they are now. Run it \
                        when you need them, and never end your own client yourself. What you left \
                        running in the background ends with it.";

/// What the agent of a session that carries on by itself is told.
pub const CONTINUE: &str = "TJ restarted this session: it is the same conversation, with its \
                        project's skills and settings as they are now. Go on with the work from \
                        where you stopped.";

/// What the agent of a session that couldn't restart for `why` is told in place of [`CONTINUE`].
pub fn undone(why: &str) -> String {
    format!(
        "TJ couldn't restart this session, so it is as it was: {why}. Go on with the work from \
         where you stopped."
    )
}

/// Why a client doesn't restart onto a conversation that isn't the one on its screen.
pub const ELSEWHERE: &str = "another conversation was opened in it since";

/// A restart a launch is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restart {
    id: TypedUuid<Restart>,
    launch: TypedUuid<Launch>,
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
    /// A restart for a lane took its place.
    Replaced,
}

/// What a running client does, as a restart sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activity {
    /// It is in the middle of a turn, which nothing in TJ ends.
    Working,
    /// It is between two turns. Its conversation last ran with this model and effort, where the
    /// client's own history says.
    Resting(Option<Setting>),
    /// It can't restart now without losing something, which this says.
    Unfit(&'static str),
}

impl Restart {
    /// A restart of `launch`, on the `conversation` its client has open, that the session's own
    /// agent or a person asked for.
    pub fn new(launch: TypedUuid<Launch>, conversation: Handle, reason: Reason) -> Self {
        Self::restore(TypedUuid::new_v4(), launch, conversation, reason)
    }

    /// The restart of `launch` onto `setting`, on the `conversation` its client has open, that
    /// the answer to `judgement` starts. It takes the judgement's ID, so one judgement makes one
    /// restart.
    pub fn judged(
        judgement: TypedUuid<Judgement>,
        launch: TypedUuid<Launch>,
        conversation: Handle,
        setting: Setting,
    ) -> Self {
        let id = TypedUuid::from_untyped_uuid(judgement.into_untyped_uuid());
        Self::restore(id, launch, conversation, Reason::Lane(setting))
    }

    /// A restart as the store holds it.
    pub fn restore(
        id: TypedUuid<Self>,
        launch: TypedUuid<Launch>,
        conversation: Handle,
        reason: Reason,
    ) -> Self {
        Self {
            id,
            launch,
            conversation,
            reason,
        }
    }

    /// Its ID.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// The launch it ends, for another in the same tab.
    pub fn launch(&self) -> TypedUuid<Launch> {
        self.launch
    }

    /// The conversation it opens again.
    pub fn conversation(&self) -> Handle {
        self.conversation
    }

    /// Why.
    pub fn reason(&self) -> &Reason {
        &self.reason
    }

    /// Whether it takes the place of `due`, one its launch already waits for. A lane's does
    /// all that a plain one does and also changes the model, so it is never lost to one.
    pub fn replaces(&self, due: &Self) -> bool {
        matches!(self.reason, Reason::Lane(_)) && !matches!(due.reason, Reason::Lane(_))
    }

    /// The model and effort the conversation goes on with, given those it runs on: its own,
    /// unless a lane changes them.
    pub fn setting(&self, running: Option<Setting>) -> Option<Setting> {
        match &self.reason {
            Reason::Lane(setting) => Some(setting.clone()),
            Reason::Agent | Reason::Person => running,
        }
    }

    /// What its agent is told first: to go on, unless a person types next.
    pub fn prompt(&self) -> Option<&'static str> {
        match self.reason {
            Reason::Lane(_) | Reason::Agent => Some(CONTINUE),
            Reason::Person => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::domain::{
        client::Client,
        lane::{Ladder, Lane},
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
            let restart = Restart::new(TypedUuid::new_v4(), conversation, reason);

            assert_eq!(
                restart.setting(Some(runs_on.clone())).as_ref(),
                Some(setting)
            );
            assert_eq!(restart.prompt().is_some(), goes_on, "{restart:?}");
        }
    }
}
