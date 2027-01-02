//! A judgement: who does a piece of work, and on which lane. TJ asks for it once, shows the agent
//! the text to judge by, and acts on its answer.

use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use super::{Lane, Reason, Setting};
use crate::domain::{item::handoff::TabTitle, session::Handle, tracker::Reference};

/// What an agent judges by where its repository names no skill: each lane's purpose, and what
/// each place is for.
pub fn text() -> String {
    format!(
        "Choose who does this work, and the lane it needs.\n\n\
         The lane is the capability the work needs: {}. Pick the least capable one that does it \
         reliably.\n\n\
         The place:\n\
         - `here`: this conversation, for its own main work. It moves to the lane's model, and \
         keeps what was said.\n\
         - `{}` to `{}`: a subagent on that lane, for a self-contained part that needs no \
         back-and-forth. It does the task and reports back to you.\n\
         - `tab`: a new tab, for separate work that needs its own back-and-forth with the user.\n\n\
         A subagent or a tab knows only the task you give it. With `fork` it starts as a copy of \
         this conversation instead: for work that needs what was said here, and never for an \
         independent review, since a copy shares your opinions.\n",
        Lane::purposes(),
        Lane::L1.subagent(),
        Lane::L6.subagent(),
    )
}

/// What an agent answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Who does the work.
    pub place: Place,
    /// The capability the work needs.
    pub lane: Lane,
    /// Why.
    pub reason: Reason,
}

/// Who does the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The conversation that asked.
    Here,
    /// A headless run that reports back to it.
    Subagent {
        /// What it knows when it starts.
        context: Context,
    },
    /// A new session, in a tab of its own.
    Tab {
        /// What the tab is called.
        title: TabTitle,
        /// What its agent knows when it starts.
        context: Context,
    },
}

/// What a new agent knows when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Only the task it is given.
    Task,
    /// What the conversation that asked knows, because it starts as a copy of it: a fork.
    Conversation,
}

/// What TJ does with an answer. No agent chooses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The conversation carries on, on the lane's model and effort already.
    Stay(Setting),
    /// The conversation restarts on this model and effort before its next turn.
    Move(Setting),
    /// A subagent starts.
    Subagent {
        /// Its model and effort.
        setting: Setting,
        /// What it knows.
        context: Context,
    },
    /// A tab opens.
    Tab {
        /// Its session's model and effort.
        setting: Setting,
        /// What it is called.
        title: TabTitle,
        /// What its agent knows.
        context: Context,
    },
}

impl Answer {
    /// What TJ does with this answer, for which there is `setting`, when the conversation runs on
    /// `running` now, as its client last recorded it.
    fn outcome(&self, running: Option<&Setting>, setting: Setting) -> Outcome {
        match &self.place {
            Place::Here if running == Some(&setting) => Outcome::Stay(setting),
            Place::Here => Outcome::Move(setting),
            Place::Subagent { context } => Outcome::Subagent {
                setting,
                context: *context,
            },
            Place::Tab { title, context } => Outcome::Tab {
                setting,
                title: title.clone(),
                context: *context,
            },
        }
    }
}

/// The work a judgement is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    /// A task, in the agent's words.
    Task(String),
    /// A work item the session would own, by its title, or by its name where only that is known.
    Item(String),
    /// A work item another session gave it, which it owns already.
    Given(Reference),
    /// Code its agent is about to write, in TJ's words: the next stage of work that was judged for
    /// design or review.
    Code(String),
}

impl Work {
    /// Refuse a `place` that can't do it: a work item is one session's, from its start to its end,
    /// and code its own agent writes is that agent's.
    pub fn check(&self, place: &Place) -> Result<(), Refusal> {
        match (self, place) {
            (Self::Item(_), Place::Subagent { .. }) => Err(Refusal::WholeItem),
            (Self::Given(_), Place::Subagent { .. } | Place::Tab { .. }) => Err(Refusal::Owned),
            (Self::Code(_), Place::Subagent { .. } | Place::Tab { .. }) => Err(Refusal::OwnCode),
            _ => Ok(()),
        }
    }
}

impl fmt::Display for Work {
    /// The task, the item's title, the item or the code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Task(text) | Self::Item(text) | Self::Code(text) => f.write_str(text),
            Self::Given(item) => item.fmt(f),
        }
    }
}

/// A way an agent starts work. Each asks for a judgement first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display, strum::VariantArray)]
#[strum(serialize_all = "lowercase")]
pub enum Door {
    /// The `lane` tool, or `tj lane`.
    Lane,
    /// `tj handoff`.
    Handoff,
    /// `tj fork`.
    Fork,
    /// The `create_item` tool, or `tj item create`.
    Item,
    /// `tj sessions link`.
    Link,
}

/// A stored name that no door has.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} is not a way to start work")]
pub struct DoorError(String);

impl Door {
    /// The door its stored name names.
    pub fn parse(name: &str) -> Result<Self, DoorError> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|door| door.to_string() == name)
            .ok_or_else(|| DoorError(name.to_owned()))
    }

    /// The call an agent makes there, as messages name it.
    fn call(self) -> &'static str {
        match self {
            Self::Lane => "`lane`",
            Self::Handoff => "`tj handoff`",
            Self::Fork => "`tj fork`",
            Self::Item => "`create_item`",
            Self::Link => "`tj sessions link`",
        }
    }
}

/// The call that asked for a judgement, which the answer repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    door: Door,
    digest: Option<[u8; 32]>,
}

impl Call {
    /// A call of `lane`, whose answer names only the judgement.
    pub fn lane() -> Self {
        Self {
            door: Door::Lane,
            digest: None,
        }
    }

    /// A call at `door` with `arguments`, apart from the answer's own.
    pub fn new<'a>(door: Door, arguments: impl IntoIterator<Item = &'a str>) -> Self {
        let mut digest = Sha256::new();
        for argument in arguments {
            digest.update(argument.len().to_le_bytes());
            digest.update(argument);
        }
        Self {
            door,
            digest: Some(digest.finalize().into()),
        }
    }

    /// The call a store holds.
    pub fn restore(door: Door, digest: Option<[u8; 32]>) -> Self {
        Self { door, digest }
    }

    /// Where it was made.
    pub fn door(&self) -> Door {
        self.door
    }

    /// What tells its arguments from another call's, or `None` where they don't count.
    pub fn digest(&self) -> Option<&[u8; 32]> {
        self.digest.as_ref()
    }
}

/// How far a judgement is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// A notice named it to the session, whose agent hasn't asked for the text yet.
    Noticed {
        /// Since when.
        at: DateTime<Utc>,
    },
    /// The agent has the text to judge by.
    Asked {
        /// Since when.
        at: DateTime<Utc>,
    },
    /// It answered.
    Answered {
        /// What.
        answer: Answer,
        /// What TJ does with it.
        outcome: Outcome,
        /// When.
        at: DateTime<Utc>,
    },
}

impl State {
    /// When it came to this.
    pub fn at(&self) -> DateTime<Utc> {
        match self {
            Self::Noticed { at } | Self::Asked { at } | Self::Answered { at, .. } => *at,
        }
    }
}

/// One piece of work an agent was asked to judge.
#[derive(Debug, Clone)]
pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: Handle,
    work: Work,
    call: Call,
    state: State,
}

/// A judgement's ID is a `TypedUuid<Judgement>`.
impl TypedUuidKind for Judgement {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("judgement");
        TAG
    }
}

/// An answer that doesn't count.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    /// Another conversation asked.
    #[error("another session asked for this judgement")]
    NotYours,
    /// Another call asked.
    #[error("{} asked for this judgement; repeat that call, with the same arguments, to answer it", .0.call())]
    OtherCall(Door),
    /// The agent hasn't read what to judge by.
    #[error("read what to judge it by first: call `lane` with only the judgement")]
    Unread,
    /// A subagent can't do a whole work item.
    #[error(
        "a subagent does only part of an item, and this is the whole of one: answer `here` or \
         `tab`, and give a subagent its part as a task"
    )]
    WholeItem,
    /// The session owns the work item already.
    #[error(
        "this session owns the item, so its work stays here: answer `here`, and give a subagent \
         or a tab only a task of its own"
    )]
    Owned,
    /// The code is what this agent was about to write.
    #[error(
        "this is about code you write yourself: answer `here`, or call `lane` with a task to have \
         a subagent or a tab write it"
    )]
    OwnCode,
    /// It has another answer.
    #[error("this judgement was already answered differently")]
    Answered,
    /// The answer came late.
    #[error(
        "this judgement is more than {} minutes old; ask again",
        Judgement::LASTS.num_minutes()
    )]
    Expired,
}

impl Judgement {
    /// How long an answer may take. Later, the agent has read much else since the text.
    pub const LASTS: TimeDelta = TimeDelta::minutes(10);

    /// `asker` is shown, at `now`, what to judge `work` by, after `call`.
    pub fn ask(asker: Handle, work: Work, call: Call, now: DateTime<Utc>) -> Self {
        Self {
            id: TypedUuid::new_v4(),
            asker,
            work,
            call,
            state: State::Asked { at: now },
        }
    }

    /// `owner`, which another session gave `item` at `now`, is to judge its lane before it starts:
    /// a notice says so, and its agent then asks for the text.
    pub fn given(owner: Handle, item: Reference, now: DateTime<Utc>) -> Self {
        Self {
            id: TypedUuid::new_v4(),
            asker: owner,
            work: Work::Given(item),
            call: Call::lane(),
            state: State::Noticed { at: now },
        }
    }

    /// A judgement as the store holds it.
    pub fn restore(
        id: TypedUuid<Self>,
        asker: Handle,
        work: Work,
        call: Call,
        state: State,
    ) -> Self {
        Self {
            id,
            asker,
            work,
            call,
            state,
        }
    }

    /// The agent of `by` reads the text to judge by at `now`, which starts its time to answer. Its
    /// tab had the conversation `left` open before, whose judgements are its own, since `/clear`
    /// changes the conversation and not the tab.
    pub fn show(
        &mut self,
        by: Handle,
        left: Option<Handle>,
        now: DateTime<Utc>,
    ) -> Result<(), Refusal> {
        if self.asker != by && Some(self.asker) != left {
            return Err(Refusal::NotYours);
        }
        if self.call.door != Door::Lane {
            return Err(Refusal::OtherCall(self.call.door));
        }
        if matches!(self.state, State::Answered { .. }) {
            return Err(Refusal::Answered);
        }
        self.asker = by;
        self.state = State::Asked { at: now };
        Ok(())
    }

    /// `by` answers with `call` at `now`, while its conversation runs on `running`, and `setting`
    /// is what the answer's lane has now. The same answer again changes nothing.
    pub fn answer(
        &mut self,
        by: Handle,
        call: &Call,
        answer: Answer,
        running: Option<&Setting>,
        setting: &Setting,
        now: DateTime<Utc>,
    ) -> Result<(), Refusal> {
        match &self.state {
            // Whose it is shows once it is read, which `/clear` may leave to another conversation.
            State::Noticed { .. } => Err(Refusal::Unread),
            _ if self.asker != by => Err(Refusal::NotYours),
            _ if self.call != *call => Err(Refusal::OtherCall(self.call.door)),
            State::Answered { answer: given, .. } if *given == answer => Ok(()),
            State::Answered { .. } => Err(Refusal::Answered),
            State::Asked { at } if now - at > Self::LASTS => Err(Refusal::Expired),
            State::Asked { .. } => {
                self.work.check(&answer.place)?;
                let outcome = answer.outcome(running, setting.clone());
                self.state = State::Answered {
                    answer,
                    outcome,
                    at: now,
                };
                Ok(())
            }
        }
    }

    /// Its ID.
    pub fn id(&self) -> TypedUuid<Self> {
        self.id
    }

    /// The conversation asked.
    pub fn asker(&self) -> Handle {
        self.asker
    }

    /// The work.
    pub fn work(&self) -> &Work {
        &self.work
    }

    /// The call that asked.
    pub fn call(&self) -> &Call {
        &self.call
    }

    /// How far it is.
    pub fn state(&self) -> &State {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::domain::client::Client;

    const CLIENT: Client = Client::Claude;

    fn answer(place: Place, lane: Lane) -> Answer {
        Answer {
            place,
            lane,
            reason: Reason::new("why").unwrap(),
        }
    }

    #[test]
    fn here_stays_only_on_the_lane_s_own_model_and_effort() {
        let l4 = &CLIENT.default_setting(Lane::L4);
        let l2 = &CLIENT.default_setting(Lane::L2);
        for (running, outcome) in [
            (Some(l4), Outcome::Stay(l4.clone())),
            (Some(l2), Outcome::Move(l4.clone())),
            (None, Outcome::Move(l4.clone())),
        ] {
            let here = answer(Place::Here, Lane::L4);

            assert_eq!(here.outcome(running, l4.clone()), outcome);
        }
    }

    #[test]
    fn an_answer_counts_once_from_the_session_and_the_call_that_asked_and_in_time() {
        let asker = Handle::new(CLIENT, Uuid::new_v4());
        let other = Handle::new(CLIENT, Uuid::new_v4());
        let asked = Call::new(Door::Handoff, ["Read it", ""]);
        let changed = Call::new(Door::Handoff, ["Read it all", ""]);
        let now = Utc::now();
        let late = now + Judgement::LASTS + TimeDelta::seconds(1);
        let judge = |judgement: &mut Judgement, by, call: &Call, lane, at| {
            let given = answer(Place::Here, lane);
            let setting = CLIENT.default_setting(lane);
            judgement.answer(by, call, given, None, &setting, at)
        };
        let new = || Judgement::ask(asker, Work::Task("Read it".into()), asked.clone(), now);

        assert_eq!(
            judge(&mut new(), other, &asked, Lane::L6, now),
            Err(Refusal::NotYours)
        );
        for call in [&changed, &Call::lane()] {
            assert_eq!(
                judge(&mut new(), asker, call, Lane::L6, now),
                Err(Refusal::OtherCall(Door::Handoff))
            );
        }
        assert_eq!(
            judge(&mut new(), asker, &asked, Lane::L6, late),
            Err(Refusal::Expired)
        );
        let mut judgement = new();
        assert_eq!(judge(&mut judgement, asker, &asked, Lane::L6, now), Ok(()));
        let first = judgement.state().clone();
        assert_eq!(
            judge(&mut judgement, asker, &asked, Lane::L1, now),
            Err(Refusal::Answered)
        );
        assert_eq!(
            judge(&mut judgement, asker, &asked, Lane::L6, late),
            Ok(()),
            "the same answer again is no late one"
        );
        assert_eq!(*judgement.state(), first);
    }

    #[test]
    fn a_work_item_is_done_whole_by_the_session_that_owns_it() {
        let asker = Handle::new(CLIENT, Uuid::new_v4());
        let item = || Reference::parse("https://github.com/paper/widget/issues/8", None).unwrap();
        let tab = Place::Tab {
            title: TabTitle::new("Fix the login").unwrap(),
            context: Context::Task,
        };
        let subagent = Place::Subagent {
            context: Context::Task,
        };
        let taken = || Work::Item("Fix the login".into());
        let code = || Work::Code("Write login.rs".into());
        for (work, place, expected) in [
            (taken(), Place::Here, Ok(())),
            (taken(), tab.clone(), Ok(())),
            (taken(), subagent.clone(), Err(Refusal::WholeItem)),
            (Work::Given(item()), Place::Here, Ok(())),
            (Work::Given(item()), tab, Err(Refusal::Owned)),
            (Work::Given(item()), subagent.clone(), Err(Refusal::Owned)),
            (code(), Place::Here, Ok(())),
            (code(), subagent, Err(Refusal::OwnCode)),
        ] {
            let now = Utc::now();
            let mut judgement = Judgement::ask(asker, work, Call::lane(), now);

            let setting = CLIENT.default_setting(Lane::L4);
            let given = answer(place, Lane::L4);
            let answered = judgement.answer(asker, &Call::lane(), given, None, &setting, now);

            assert_eq!(answered, expected);
        }
    }

    #[test]
    fn a_given_item_is_judged_once_its_owner_s_tab_has_read_what_by() {
        let owner = Handle::new(CLIENT, Uuid::new_v4());
        let cleared = Handle::new(CLIENT, Uuid::new_v4());
        let item = Reference::parse("https://github.com/paper/widget/issues/8", None).unwrap();
        let noticed = Utc::now();
        let mut judgement = Judgement::given(owner, item, noticed);
        let read = noticed + Judgement::LASTS * 6;
        let setting = CLIENT.default_setting(Lane::L4);
        let judge = |judgement: &mut Judgement, by, at| {
            let given = answer(Place::Here, Lane::L4);
            judgement.answer(by, &Call::lane(), given, None, &setting, at)
        };

        for by in [owner, cleared] {
            assert_eq!(judge(&mut judgement, by, noticed), Err(Refusal::Unread));
        }
        assert_eq!(judgement.show(cleared, None, read), Err(Refusal::NotYours));
        assert_eq!(judgement.show(cleared, Some(owner), read), Ok(()));
        assert_eq!(judge(&mut judgement, owner, read), Err(Refusal::NotYours));
        assert_eq!(judge(&mut judgement, cleared, read), Ok(()));
        assert_eq!(
            judgement.show(cleared, Some(owner), read),
            Err(Refusal::Answered)
        );
    }

    #[test]
    fn a_call_is_told_from_one_whose_arguments_split_otherwise() {
        assert_ne!(
            Call::new(Door::Handoff, ["ab", "c"]),
            Call::new(Door::Handoff, ["a", "bc"])
        );
    }
}
