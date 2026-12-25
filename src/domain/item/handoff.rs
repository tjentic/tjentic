//! Handing an item's work to another session: who owns an item, each offer of it, and the
//! rules that keep an item's work in its owner's tab.

use std::path::{Path, PathBuf};

use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;

use crate::domain::{
    agent::{Agent, NativeId},
    lane::{Lane, Setting},
    session::{self, Handle},
};

/// What TJ tells an agent about handing work to a new tab, whichever agent it runs on: the
/// command's two forms and what each lane is for.
pub fn hint() -> String {
    format!(
        "tj handoff opens work in a tab of its own: tj handoff 'TASK' --title 'TAB NAME' \
         --lane LANE --reason 'WHY', or for a tracked item no session owns tj handoff ITEM \
         --next ACTION --title 'TAB NAME' --lane LANE --reason 'WHY', with several as '#1 #2'. TAB \
         NAME says what the work is in at most {} words and {} characters; TJ puts the items \
         before it. LANE is the \
         capability the work needs, from L1, the most capable, to L6; TJ sets the model and \
         effort. The lanes: {}.",
        TabTitle::WORDS,
        TabTitle::CHARACTERS,
        Lane::purposes()
    )
}

/// A piece of work as handoff sees it, a tracked item or a task with none: its name in one
/// worktree, and the session that owns it.
#[derive(Debug, Clone)]
pub struct Work {
    key: String,
    name: String,
    agent: Agent,
    owner: Option<Handle>,
    worktree: PathBuf,
    title: Option<TabTitle>,
    open: bool,
    /// A handoff created it for a new task, and no recipient has accepted it yet.
    unanswered_task: bool,
}

impl Work {
    /// An item as the store holds it. `owner` is `None` for a task a shell handed off, which no
    /// session owns until its recipient accepts it.
    #[expect(clippy::too_many_arguments, reason = "one argument per stored column")]
    pub fn restore(
        key: String,
        name: String,
        agent: Agent,
        owner: Option<Handle>,
        worktree: PathBuf,
        title: Option<TabTitle>,
        open: bool,
        unanswered_task: bool,
    ) -> Self {
        Self {
            key,
            name,
            agent,
            owner,
            worktree,
            title,
            open,
            unanswered_task,
        }
    }

    /// The store's key.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Its name in its worktree.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The agent its sessions run.
    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    /// The session recorded as its owner, if any.
    pub fn owner(&self) -> Option<&Handle> {
        self.owner.as_ref()
    }

    /// Its worktree's root.
    pub fn worktree(&self) -> &Path {
        &self.worktree
    }

    /// The tab title its first offer recorded.
    pub fn title(&self) -> Option<&TabTitle> {
        self.title.as_ref()
    }

    /// Whether a session owns its work: an open item with an owner, unless it is a new task no
    /// recipient has accepted, which never became anyone's work.
    pub fn is_owned(&self) -> bool {
        self.open && self.owner.is_some() && !self.unanswered_task
    }

    /// The item once the tracker item it names is no session's any more: nobody's work.
    #[must_use]
    pub fn released(self) -> Self {
        Self {
            owner: None,
            ..self
        }
    }

    /// Whether `caller` owns this item's work.
    pub fn is_owned_by(&self, caller: &Handle) -> bool {
        self.is_owned() && self.owner.as_ref() == Some(caller)
    }
}

/// A transfer's ID is a `TypedUuid<Transfer>`.
impl TypedUuidKind for Transfer {
    fn tag() -> TypedUuidTag {
        const TAG: TypedUuidTag = TypedUuidTag::new("transfer");
        TAG
    }
}

/// Where an offer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display, strum::VariantArray)]
#[strum(serialize_all = "lowercase")]
pub enum State {
    /// Waiting for its recipient.
    Offered,
    /// Its recipient took the item.
    Accepted,
    /// Withdrawn before any recipient took it.
    Cancelled,
}

impl State {
    /// The state its stored name names.
    ///
    /// # Errors
    ///
    /// [`StateError`] for a name no state has.
    pub fn parse(name: &str) -> Result<Self, StateError> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|state| state.to_string() == name)
            .ok_or_else(|| StateError(name.to_owned()))
    }
}

/// A stored transfer state that names no [`State`].
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{0:?} is not a transfer state")]
pub struct StateError(String);

/// The lane an offer was made on, and what it gives the recipient's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// The lane.
    pub lane: Lane,
    /// Its model and effort on the recipient's agent.
    pub setting: Setting,
    /// Why the work has that lane.
    pub reason: String,
}

/// One offer of an item to a recipient.
#[derive(Debug, Clone)]
pub struct Transfer {
    id: TypedUuid<Transfer>,
    item: String,
    sender: Option<Handle>,
    requested: Option<Handle>,
    receiver: Option<Handle>,
    next_action: String,
    state: State,
}

/// An offer TJ refuses.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OfferError {
    /// The caller's session owns the item, whose work stays in its tab.
    #[error(
        "this session owns {0}, so its work stays in this tab: TJ never moves an item to another tab. Hand off separate work as a new task"
    )]
    OwnItem(String),
    /// A shell named an item a session owns.
    #[error(
        "session {owner} owns {name}, so its work stays in that session's tab: TJ never moves an item to another tab. Resume that session with tj recover {owner}"
    )]
    Owned {
        /// The item.
        name: String,
        /// Its owner's conversation ID.
        owner: NativeId,
    },
    /// The item runs on another agent.
    #[error("{0} runs on another agent: hand it off from that agent, or pass its --host")]
    OtherAgent(String),
    /// The item's work is finished.
    #[error("{0} is closed")]
    Closed(String),
    /// Another offer of the item waits.
    #[error("{name} has an offer waiting, transfer {transfer}: retry or cancel it")]
    Outstanding {
        /// The item.
        name: String,
        /// The waiting offer.
        transfer: TypedUuid<Transfer>,
    },
    /// The recipient named already owns the item.
    #[error("the recipient already owns {0}")]
    ToOwner(String),
    /// Nothing to do was given.
    #[error("the recipient's next action is empty")]
    NoAction,
}

/// A change to a transfer that its state doesn't allow.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AnswerError {
    /// It was cancelled or accepted already.
    #[error("transfer {0} is {1}, not waiting for a recipient")]
    NotOffered(TypedUuid<Transfer>, State),
    /// It names another recipient.
    #[error("transfer {0} was offered to another session")]
    OtherRecipient(TypedUuid<Transfer>),
}

impl Transfer {
    /// Offer `item` from `caller` (`None` from a shell) for `next_action`, to the session
    /// `to` or a new one, given the offer still waiting for it, if any.
    ///
    /// # Errors
    ///
    /// [`OfferError`] when the item's work stays where it is: the caller owns it, or a shell
    /// names an item a session owns; or the offer can't be made as asked.
    pub fn offer(
        item: &Work,
        agent: &Agent,
        caller: Option<Handle>,
        next_action: &str,
        to: Option<Handle>,
        waiting: Option<&Self>,
    ) -> Result<Self, OfferError> {
        let name = item.name().to_owned();
        if next_action.trim().is_empty() {
            return Err(OfferError::NoAction);
        }
        if !item.open {
            return Err(OfferError::Closed(name));
        }
        if agent != item.agent()
            || caller
                .as_ref()
                .is_some_and(|caller| caller.agent() != agent)
        {
            return Err(OfferError::OtherAgent(name));
        }
        if let Some(owner) = item.owner().filter(|_| item.is_owned()) {
            return Err(match caller {
                Some(caller) if caller == *owner => OfferError::OwnItem(name),
                _ => OfferError::Owned {
                    name,
                    owner: owner.native_id().clone(),
                },
            });
        }
        if to.is_some() && to.as_ref() == item.owner() {
            return Err(OfferError::ToOwner(name));
        }
        if let Some(waiting) = waiting {
            return Err(OfferError::Outstanding {
                name,
                transfer: waiting.id,
            });
        }
        Ok(Self {
            id: TypedUuid::new_v4(),
            item: item.key().to_owned(),
            sender: caller,
            requested: to,
            receiver: None,
            next_action: next_action.to_owned(),
            state: State::Offered,
        })
    }

    /// A transfer as the store holds it.
    pub fn restore(
        id: TypedUuid<Transfer>,
        item: String,
        sender: Option<Handle>,
        requested: Option<Handle>,
        receiver: Option<Handle>,
        next_action: String,
        state: State,
    ) -> Self {
        Self {
            id,
            item,
            sender,
            requested,
            receiver,
            next_action,
            state,
        }
    }

    /// Whether this is the same offer as one for `next_action` to `to` by `caller`, which a
    /// rerun repeats rather than offering again.
    pub fn repeats(&self, caller: Option<&Handle>, next_action: &str, to: Option<&Handle>) -> bool {
        self.state == State::Offered
            && self.sender.as_ref() == caller
            && self.next_action == next_action
            && self.requested.as_ref() == to
    }

    /// The recipient's session took the item.
    ///
    /// # Errors
    ///
    /// [`AnswerError`] when the offer no longer waits, or was made to another session.
    pub fn accept(&mut self, receiver: Handle) -> Result<(), AnswerError> {
        if self.state == State::Accepted && self.receiver.as_ref() == Some(&receiver) {
            return Ok(());
        }
        if self.state != State::Offered {
            return Err(AnswerError::NotOffered(self.id, self.state));
        }
        if self
            .requested
            .as_ref()
            .is_some_and(|requested| *requested != receiver)
        {
            return Err(AnswerError::OtherRecipient(self.id));
        }
        self.receiver = Some(receiver);
        self.state = State::Accepted;
        Ok(())
    }

    /// Withdraw the offer before any recipient took it.
    ///
    /// # Errors
    ///
    /// [`AnswerError::NotOffered`] once it was accepted or cancelled.
    pub fn cancel(&mut self) -> Result<(), AnswerError> {
        if self.state != State::Offered {
            return Err(AnswerError::NotOffered(self.id, self.state));
        }
        self.state = State::Cancelled;
        Ok(())
    }

    /// Its ID.
    pub fn id(&self) -> TypedUuid<Transfer> {
        self.id
    }

    /// The item's store key.
    pub fn item(&self) -> &str {
        &self.item
    }

    /// Who offered it, or `None` from a shell.
    pub fn sender(&self) -> Option<&Handle> {
        self.sender.as_ref()
    }

    /// The session it was offered to, when one was named.
    pub fn requested(&self) -> Option<&Handle> {
        self.requested.as_ref()
    }

    /// The session that took it.
    pub fn receiver(&self) -> Option<&Handle> {
        self.receiver.as_ref()
    }

    /// What the recipient is to do.
    pub fn next_action(&self) -> &str {
        &self.next_action
    }

    /// Whether it offers `item` as a tracked item with an action of its own, rather than as a task
    /// whose text is both.
    pub fn is_of_an_item(&self, item: &Work) -> bool {
        self.next_action != item.name()
    }

    /// Where it stands.
    pub fn state(&self) -> State {
        self.state
    }

    /// The first prompt a recipient's agent submits: this transfer, its item `item`, the item's
    /// worktree and the assignment.
    pub fn assignment(&self, item: &Work) -> String {
        format!(
            "TJ handoff {}\nItem: {}\nWorktree: {}\n\nAssignment:\n{}",
            self.id,
            item.name(),
            item.worktree().display(),
            self.next_action
        )
    }
}

/// A tab title TJ refuses.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "--title says what the work is in plain words: at most {} words and {} characters, and not only a number",
    TabTitle::WORDS,
    TabTitle::CHARACTERS
)]
pub struct TitleError;

/// The title that names a recipient's tab and session: what the work is, in at most
/// [`TabTitle::WORDS`] words and [`TabTitle::CHARACTERS`] characters, and not only a number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TabTitle(String);

impl TabTitle {
    /// The most words a title has.
    pub const WORDS: usize = 6;
    /// The most characters a title has.
    pub const CHARACTERS: usize = 32;

    /// `text` as a title, its words separated by single spaces.
    ///
    /// # Errors
    ///
    /// [`TitleError`] for text that breaks the title's rules.
    pub fn new(text: &str) -> Result<Self, TitleError> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let title = words.join(" ");
        let numeric = title.chars().all(|c| c.is_ascii_digit() || c == '#');
        if words.is_empty()
            || words.len() > Self::WORDS
            || title.chars().count() > Self::CHARACTERS
            || numeric
        {
            return Err(TitleError);
        }
        Ok(Self(title))
    }

    /// The title's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The session title this tab title gives the recipient's session.
    pub fn to_session_title(&self) -> session::Title {
        session::Title::parse(&self.0).expect("a tab title has at least one word")
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn handle(agent: Agent) -> Handle {
        Handle::new(agent, Uuid::new_v4())
    }

    fn item(owner: Option<Handle>, unanswered_task: bool) -> Work {
        Work::restore(
            "k".into(),
            "Parser review".into(),
            Agent::named("claude"),
            owner,
            PathBuf::from("/w"),
            None,
            true,
            unanswered_task,
        )
    }

    #[test]
    fn a_tab_title_is_a_few_plain_words() {
        assert_eq!(
            TabTitle::new("  Parser   review ").map(|title| title.as_str().to_owned()),
            Ok("Parser review".to_owned())
        );
        assert_eq!(TabTitle::new("#150"), Err(TitleError));
        assert_eq!(
            TabTitle::new("one two three four five six seven"),
            Err(TitleError)
        );
        assert_eq!(TabTitle::new(&"x".repeat(33)), Err(TitleError));
    }

    #[test]
    fn a_session_cannot_hand_off_an_item_it_owns() {
        let owner = handle(Agent::named("claude"));

        let refused = Transfer::offer(
            &item(Some(owner.clone()), false),
            &Agent::named("claude"),
            Some(owner.clone()),
            "go",
            None,
            None,
        );

        assert_eq!(
            refused.unwrap_err(),
            OfferError::OwnItem("Parser review".into())
        );
    }

    #[test]
    fn a_shell_is_told_which_session_owns_an_item_and_how_to_reopen_it() {
        let owner = handle(Agent::named("claude"));

        let refused = Transfer::offer(
            &item(Some(owner.clone()), false),
            &Agent::named("claude"),
            None,
            "go",
            None,
            None,
        )
        .unwrap_err();

        assert!(
            refused
                .to_string()
                .contains(&format!("tj recover {}", owner.native_id()))
        );
    }

    #[test]
    fn a_new_task_no_one_accepted_is_nobodys_work_and_can_be_offered_again() {
        let sender = handle(Agent::named("claude"));
        let task = item(Some(sender.clone()), true);

        let offered = Transfer::offer(
            &task,
            &Agent::named("claude"),
            Some(sender.clone()),
            "go",
            None,
            None,
        )
        .unwrap();

        assert!(!task.is_owned());
        assert_eq!(offered.state(), State::Offered);
    }

    #[test]
    fn a_second_offer_waits_for_the_first() {
        let sender = handle(Agent::named("codex"));
        let mut task = item(Some(sender.clone()), true);
        task.agent = Agent::named("codex");
        let first = Transfer::offer(
            &task,
            &Agent::named("codex"),
            Some(sender.clone()),
            "go",
            None,
            None,
        )
        .unwrap();

        let refused = Transfer::offer(
            &task,
            &Agent::named("codex"),
            Some(sender.clone()),
            "other",
            None,
            Some(&first),
        );

        assert!(matches!(refused, Err(OfferError::Outstanding { .. })));
        assert!(first.repeats(Some(&sender), "go", None));
    }

    #[test]
    fn a_session_of_another_agent_cannot_offer_the_item() {
        let refused = Transfer::offer(
            &item(None, true),
            &Agent::named("codex"),
            Some(handle(Agent::named("codex"))),
            "go",
            None,
            None,
        );

        assert_eq!(
            refused.unwrap_err(),
            OfferError::OtherAgent("Parser review".into())
        );
    }

    #[test]
    fn only_the_named_recipient_accepts_and_a_cancelled_offer_takes_no_one() {
        let named = handle(Agent::named("claude"));
        let mut offered = Transfer::offer(
            &item(None, true),
            &Agent::named("claude"),
            None,
            "go",
            Some(named.clone()),
            None,
        )
        .unwrap();

        assert!(matches!(
            offered.accept(handle(Agent::named("claude"))),
            Err(AnswerError::OtherRecipient(_))
        ));
        offered.accept(named.clone()).unwrap();
        offered.accept(named.clone()).unwrap();
        assert_eq!(offered.receiver(), Some(&named));
        assert!(matches!(
            offered.cancel(),
            Err(AnswerError::NotOffered(_, State::Accepted))
        ));
    }
}
