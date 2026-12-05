//! Handing an item's work to another session: who owns an item, each offer of it, and the
//! rules that keep an item's work in its owner's tab.

use std::path::{Path, PathBuf};

use newtype_uuid::{TypedUuid, TypedUuidKind, TypedUuidTag};
use thiserror::Error;

use crate::domain::{
    client::Client,
    lane::{Lane, Setting},
    session::Handle,
};

/// An item as handoff sees it: its name in one worktree, and the session that owns its work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    key: String,
    name: String,
    client: Client,
    owner: Option<Handle>,
    worktree: PathBuf,
    title: Option<String>,
    open: bool,
    /// A handoff created it for a new task, and no recipient has accepted it yet.
    unanswered_task: bool,
}

impl Item {
    /// An item as the store holds it. `owner` is `None` for a task a shell handed off, which no
    /// session owns until its recipient accepts it.
    #[expect(clippy::too_many_arguments, reason = "one argument per stored column")]
    pub fn restore(
        key: String,
        name: String,
        client: Client,
        owner: Option<Handle>,
        worktree: PathBuf,
        title: Option<String>,
        open: bool,
        unanswered_task: bool,
    ) -> Self {
        Self {
            key,
            name,
            client,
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

    /// The client its sessions run.
    pub fn client(&self) -> Client {
        self.client
    }

    /// The session recorded as its owner, if any.
    pub fn owner(&self) -> Option<Handle> {
        self.owner
    }

    /// Its worktree's root.
    pub fn worktree(&self) -> &Path {
        &self.worktree
    }

    /// The tab title its first offer recorded.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Whether a session owns its work: an open item with an owner, unless it is a new task no
    /// recipient has accepted, which never became anyone's work.
    pub fn is_owned(&self) -> bool {
        self.open && self.owner.is_some() && !self.unanswered_task
    }

    /// Whether `caller` owns this item's work.
    pub fn is_owned_by(&self, caller: Handle) -> bool {
        self.is_owned() && self.owner == Some(caller)
    }
}

/// A transfer's ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferKind {}

impl TypedUuidKind for TransferKind {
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
    pub fn parse(name: &str) -> Option<Self> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|state| state.to_string() == name)
    }
}

/// The lane an offer was made on, and what it gives the recipient's client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// The lane.
    pub lane: Lane,
    /// Its model family and effort on the recipient's client.
    pub setting: Setting,
    /// Why the work has that lane.
    pub reason: String,
}

/// One offer of an item to a recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    id: TypedUuid<TransferKind>,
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
        owner: uuid::Uuid,
    },
    /// The item runs on the other client.
    #[error("{0} belongs to a session of the other client; hand it off from that client")]
    OtherClient(String),
    /// The item's work is finished.
    #[error("{0} is closed")]
    Closed(String),
    /// Another offer of the item waits.
    #[error("{name} has an offer waiting, transfer {transfer}: retry or cancel it")]
    Outstanding {
        /// The item.
        name: String,
        /// The waiting offer.
        transfer: TypedUuid<TransferKind>,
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
    NotOffered(TypedUuid<TransferKind>, State),
    /// It names another recipient.
    #[error("transfer {0} was offered to another session")]
    OtherRecipient(TypedUuid<TransferKind>),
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
        item: &Item,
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
        if caller.is_some_and(|caller| caller.client() != item.client()) {
            return Err(OfferError::OtherClient(name));
        }
        if let Some(owner) = item.owner().filter(|_| item.is_owned()) {
            return Err(match caller {
                Some(caller) if caller == owner => OfferError::OwnItem(name),
                _ => OfferError::Owned {
                    name,
                    owner: owner.native_id(),
                },
            });
        }
        if to.is_some() && to == item.owner() {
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
        id: TypedUuid<TransferKind>,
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
    pub fn repeats(&self, caller: Option<Handle>, next_action: &str, to: Option<Handle>) -> bool {
        self.state == State::Offered
            && self.sender == caller
            && self.next_action == next_action
            && self.requested == to
    }

    /// The recipient's session took the item.
    ///
    /// # Errors
    ///
    /// [`AnswerError`] when the offer no longer waits, or was made to another session.
    pub fn accept(&mut self, receiver: Handle) -> Result<(), AnswerError> {
        if self.state == State::Accepted && self.receiver == Some(receiver) {
            return Ok(());
        }
        if self.state != State::Offered {
            return Err(AnswerError::NotOffered(self.id, self.state));
        }
        if self
            .requested
            .is_some_and(|requested| requested != receiver)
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
    pub fn id(&self) -> TypedUuid<TransferKind> {
        self.id
    }

    /// The item's store key.
    pub fn item(&self) -> &str {
        &self.item
    }

    /// Who offered it, or `None` from a shell.
    pub fn sender(&self) -> Option<Handle> {
        self.sender
    }

    /// The session it was offered to, when one was named.
    pub fn requested(&self) -> Option<Handle> {
        self.requested
    }

    /// The session that took it.
    pub fn receiver(&self) -> Option<Handle> {
        self.receiver
    }

    /// What the recipient is to do.
    pub fn next_action(&self) -> &str {
        &self.next_action
    }

    /// Where it stands.
    pub fn state(&self) -> State {
        self.state
    }
}

/// The most words a tab title has.
pub const TITLE_WORDS: usize = 6;
/// The most characters a tab title has.
pub const TITLE_CHARACTERS: usize = 32;

/// A tab title TJ refuses.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "--title says what the work is in plain words: at most {TITLE_WORDS} words and {TITLE_CHARACTERS} characters, and not only a number"
)]
pub struct TitleError;

/// The title that names a recipient's tab and session: what the work is, in at most
/// [`TITLE_WORDS`] words and [`TITLE_CHARACTERS`] characters, and not only a number.
///
/// # Errors
///
/// [`TitleError`] for any other text.
pub fn tab_title(text: &str) -> Result<String, TitleError> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let title = words.join(" ");
    let numeric = title.chars().all(|c| c.is_ascii_digit() || c == '#');
    if words.is_empty()
        || words.len() > TITLE_WORDS
        || title.chars().count() > TITLE_CHARACTERS
        || numeric
    {
        return Err(TitleError);
    }
    Ok(title)
}

/// The first prompt a recipient's client submits: the transfer, the item, its worktree and the
/// assignment.
pub fn assignment(transfer: &Transfer, item: &Item) -> String {
    format!(
        "TJ handoff {}\nItem: {}\nWorktree: {}\n\nAssignment:\n{}",
        transfer.id(),
        item.name(),
        item.worktree().display(),
        transfer.next_action()
    )
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn handle(client: Client) -> Handle {
        Handle::new(client, Uuid::new_v4())
    }

    fn item(owner: Option<Handle>, unanswered_task: bool) -> Item {
        Item::restore(
            "k".into(),
            "Parser review".into(),
            Client::Claude,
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
            tab_title("  Parser   review ").as_deref(),
            Ok("Parser review")
        );
        assert_eq!(tab_title("#150"), Err(TitleError));
        assert_eq!(
            tab_title("one two three four five six seven"),
            Err(TitleError)
        );
        assert_eq!(tab_title(&"x".repeat(33)), Err(TitleError));
    }

    #[test]
    fn a_session_cannot_hand_off_an_item_it_owns() {
        let owner = handle(Client::Claude);

        let refused = Transfer::offer(&item(Some(owner), false), Some(owner), "go", None, None);

        assert_eq!(refused, Err(OfferError::OwnItem("Parser review".into())));
    }

    #[test]
    fn a_shell_is_told_which_session_owns_an_item_and_how_to_reopen_it() {
        let owner = handle(Client::Claude);

        let refused =
            Transfer::offer(&item(Some(owner), false), None, "go", None, None).unwrap_err();

        assert!(
            refused
                .to_string()
                .contains(&format!("tj recover {}", owner.native_id()))
        );
    }

    #[test]
    fn a_new_task_no_one_accepted_is_nobodys_work_and_can_be_offered_again() {
        let sender = handle(Client::Claude);
        let task = item(Some(sender), true);

        let offered = Transfer::offer(&task, Some(sender), "go", None, None).unwrap();

        assert!(!task.is_owned());
        assert_eq!(offered.state(), State::Offered);
    }

    #[test]
    fn a_second_offer_waits_for_the_first() {
        let sender = handle(Client::Codex);
        let mut task = item(Some(sender), true);
        task.client = Client::Codex;
        let first = Transfer::offer(&task, Some(sender), "go", None, None).unwrap();

        let refused = Transfer::offer(&task, Some(sender), "other", None, Some(&first));

        assert!(matches!(refused, Err(OfferError::Outstanding { .. })));
        assert!(first.repeats(Some(sender), "go", None));
    }

    #[test]
    fn a_session_of_the_other_client_cannot_offer_the_item() {
        let refused = Transfer::offer(
            &item(None, true),
            Some(handle(Client::Codex)),
            "go",
            None,
            None,
        );

        assert_eq!(
            refused,
            Err(OfferError::OtherClient("Parser review".into()))
        );
    }

    #[test]
    fn only_the_named_recipient_accepts_and_a_cancelled_offer_takes_no_one() {
        let named = handle(Client::Claude);
        let mut offered =
            Transfer::offer(&item(None, true), None, "go", Some(named), None).unwrap();

        assert!(matches!(
            offered.accept(handle(Client::Claude)),
            Err(AnswerError::OtherRecipient(_))
        ));
        offered.accept(named).unwrap();
        offered.accept(named).unwrap();
        assert_eq!(offered.receiver(), Some(named));
        assert!(matches!(
            offered.cancel(),
            Err(AnswerError::NotOffered(_, State::Accepted))
        ));
    }
}
