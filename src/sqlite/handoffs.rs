//! Items, their transfers, the lane each offer was made on, and what `tj item status` shows.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use diesel::{
    BoolExpressionMethods, ExpressionMethods, JoinOnDsl, NullableExpressionMethods,
    OptionalExtension, QueryDsl, RunQueryDsl, SqliteConnection,
};
use newtype_uuid::{GenericUuid, TypedUuid};
use thiserror::Error;
use uuid::Uuid;

use super::{
    ReadError, SqliteConnectionExt as _, StorageError, Store,
    schema::{
        items, lane_decisions, launches, messages, offers, pr_decisions, pr_waits, receipts,
        recipient_launches, sessions, transfer_assignments, transfers,
    },
    sessions::{LinkError, Tables},
};
use crate::domain::{
    client::{Client, Effort, Family},
    delivery,
    item::handoff::{AnswerError, Decision, State, TabTitle, Transfer, Work},
    lane::{Lane, Reason, Setting, Stated},
    session::Handle,
    tracker::Reference,
    wait::{DecisionKind, ItemState},
};

/// A new item an offer records with itself: a new task, or a tracked item no session holds.
#[derive(Debug)]
pub struct NewItem<'a> {
    /// The item's worktree's Git folder.
    pub git_dir: &'a Path,
}

/// An offer and everything recorded with it, in one write.
#[derive(Debug)]
pub struct Offer<'a> {
    /// The item, as offered.
    pub item: &'a Work,
    /// Set when the item is recorded with the offer.
    pub new_item: Option<NewItem<'a>>,
    /// The offer.
    pub transfer: &'a Transfer,
    /// Its lane, and a hash of what the offer was asked with, so a rerun asking otherwise is told
    /// apart. `None` for a copy that keeps its original's model and effort.
    pub decision: Option<(&'a Decision, &'a str)>,
    /// The tab title, which the item keeps from its first offer.
    pub title: Option<&'a str>,
    /// The recipient's first prompt.
    pub prompt: &'a str,
    /// The folder the recipient opens in: the named session's own, or the item's worktree.
    pub directory: &'a Path,
    /// The conversation the recipient opens a copy of.
    pub copy_of: Option<Handle>,
}

/// An offer as the recipient's launch reads it.
#[derive(Debug)]
pub struct Handoff {
    /// The offer.
    pub transfer: Transfer,
    /// Its item.
    pub item: Work,
    /// The client the recipient opens on.
    pub client: Client,
    /// Its lane.
    pub decision: Option<Decision>,
    /// What the offer was asked with.
    pub input_hash: Option<String>,
    /// The recipient's first prompt.
    pub prompt: Option<String>,
    /// The folder the recipient opens in.
    pub directory: Option<PathBuf>,
    /// The conversation the recipient opens a copy of.
    pub copy_of: Option<Handle>,
}

/// A pull request wait on an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    /// The pull request.
    pub pr: String,
    /// What closes the item.
    pub condition: String,
    /// `pending`, `rebind` or `decided`.
    pub state: String,
    /// The last poll's error.
    pub last_error: Option<String>,
}

/// A message to the item's owner and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The message's ID.
    pub id: String,
    /// For a message, `claimed`, `uncertain` or `delivered`. For a review notice, `dispatching`,
    /// `queued`, `emitted`, `prompted` or `uncertain`. `None` before any delivery.
    pub receipt: Option<String>,
}

/// What `tj item status` shows of an item.
#[derive(Debug)]
pub struct Status {
    /// The item.
    pub item: Work,
    /// Its transfers, oldest first, each with its lane.
    pub transfers: Vec<(Transfer, Option<Decision>)>,
    /// Its pull request waits.
    pub waits: Vec<Wait>,
    /// Its owner's messages.
    pub notices: Vec<Notice>,
}

/// An offer couldn't be recorded.
#[derive(Debug, Error)]
pub enum OfferError {
    /// A session took the item, or gave it up, after this offer read it.
    #[error("{0} changed owner while it was being offered: run the handoff again")]
    OwnerChanged(String),
    /// It couldn't be written.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// A transfer's recipient couldn't take its item.
#[derive(Debug, Error)]
pub enum AcceptError {
    /// No such transfer.
    #[error("no transfer {0}")]
    Unknown(TypedUuid<Transfer>),
    /// Its state doesn't allow it.
    #[error(transparent)]
    State(#[from] AnswerError),
    /// The item changed owner since it was offered.
    #[error("{0} changed owner since it was offered")]
    OwnerChanged(String),
    /// The recipient couldn't be linked to the items as their owner.
    #[error("cannot record that the recipient owns its items")]
    Own(#[source] LinkError),
    /// It couldn't be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// It couldn't be written.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// A transfer couldn't be cancelled.
#[derive(Debug, Error)]
pub enum CancelError {
    /// No such transfer.
    #[error("no transfer {0}")]
    Unknown(TypedUuid<Transfer>),
    /// Its state doesn't allow it.
    #[error(transparent)]
    State(#[from] AnswerError),
    /// It couldn't be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// It couldn't be written.
    #[error(transparent)]
    Storage(#[from] StorageError),
}

type ItemRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
);

fn delete_assignment(tx: &mut SqliteConnection, recipient: Handle) -> diesel::QueryResult<usize> {
    diesel::delete(transfer_assignments::table.find((
        recipient.client().as_str(),
        recipient.native_id().to_string(),
    )))
    .execute(tx)
}

fn invalid(
    field: &'static str,
    error: impl std::error::Error + Send + Sync + 'static,
) -> ReadError {
    ReadError::Invalid {
        field,
        source: Box::new(error),
    }
}

/// The handle of `thread` on `client`, or `None` for the empty thread a shell records.
fn thread(client: Client, thread: &str) -> Result<Option<Handle>, ReadError> {
    if thread.is_empty() {
        return Ok(None);
    }
    let id = Uuid::parse_str(thread).map_err(|error| invalid("thread", error))?;
    Ok(Some(Handle::new(client, id)))
}

fn thread_text(handle: Option<Handle>) -> String {
    handle.map_or_default(|handle| handle.native_id().to_string())
}

fn item(tx: &mut SqliteConnection, row: ItemRow) -> Result<Work, ReadError> {
    let (key, name, host, owner, worktree, title, state) = row;
    let client = Client::parse(&host).map_err(|error| invalid("host", error))?;
    let new_task: bool = offers::table
        .inner_join(transfers::table)
        .filter(transfers::item.eq(&key))
        .filter(offers::new_item.eq(true))
        .count()
        .get_result::<i64>(tx)
        .map_err(StorageError::from)?
        > 0;
    let accepted: bool = transfers::table
        .filter(transfers::item.eq(&key))
        .filter(transfers::state.eq(State::Accepted.to_string()))
        .count()
        .get_result::<i64>(tx)
        .map_err(StorageError::from)?
        > 0;
    Ok(Work::restore(
        key,
        name,
        client,
        thread(client, &owner)?,
        PathBuf::from(worktree),
        title
            .map(|title| TabTitle::new(&title))
            .transpose()
            .map_err(|error| invalid("item title", error))?,
        state == ItemState::Open.as_str(),
        new_task && !accepted,
    ))
}

fn item_columns() -> (
    items::id,
    items::name,
    items::host,
    items::thread,
    items::worktree,
    items::title,
    items::state,
) {
    (
        items::id,
        items::name,
        items::host,
        items::thread,
        items::worktree,
        items::title,
        items::state,
    )
}

type TransferRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    String,
);

/// The transfer in `row`, of an item `client` had last. Its recipient's sessions are on the client
/// it opens on.
fn transfer(
    tx: &mut SqliteConnection,
    client: Client,
    row: TransferRow,
) -> Result<Transfer, ReadError> {
    let client = recipient(tx, &row.0)?.unwrap_or(client);
    let (id, item, sender, requested, receiver, next_action, state) = row;
    let id = Uuid::parse_str(&id).map_err(|error| invalid("transfer", error))?;
    let optional = |text: Option<String>| -> Result<Option<Handle>, ReadError> {
        match text {
            Some(text) => thread(client, &text),
            None => Ok(None),
        }
    };
    Ok(Transfer::restore(
        TypedUuid::from_untyped_uuid(id),
        item,
        thread(client, &sender)?.map(Handle::native_id),
        optional(requested)?,
        optional(receiver)?,
        next_action,
        State::parse(&state).map_err(|error| invalid("state", error))?,
    ))
}

fn transfer_columns() -> (
    transfers::id,
    transfers::item,
    transfers::sender,
    transfers::requested_thread,
    transfers::receiver,
    transfers::next_action,
    transfers::state,
) {
    (
        transfers::id,
        transfers::item,
        transfers::sender,
        transfers::requested_thread,
        transfers::receiver,
        transfers::next_action,
        transfers::state,
    )
}

fn decision(
    client: Client,
    (lane, model, effort, reason): (String, String, String, String),
) -> Result<Decision, ReadError> {
    let lane = Lane::parse(&lane).map_err(|error| invalid("lane", error))?;
    let family = Family::parse(&model, client).map_err(|error| invalid("model", error))?;
    let effort = Effort::new(effort).map_err(|error| invalid("effort", error))?;
    let reason = Reason::new(&reason).map_err(|error| invalid("reason", error))?;
    Ok(Decision {
        stated: Stated { lane, reason },
        setting: Setting::new(family, effort),
    })
}

fn decision_of(
    tx: &mut SqliteConnection,
    client: Client,
    id: &str,
) -> Result<Option<(Decision, String)>, ReadError> {
    let row: Option<(String, String, String, String, String)> = lane_decisions::table
        .find(id)
        .select((
            lane_decisions::lane,
            lane_decisions::model,
            lane_decisions::effort,
            lane_decisions::reason,
            lane_decisions::input_hash,
        ))
        .first(tx)
        .optional()
        .map_err(StorageError::from)?;
    row.map(|(lane, model, effort, reason, hash)| {
        Ok((decision(client, (lane, model, effort, reason))?, hash))
    })
    .transpose()
}

/// The client the recipient of the transfer `id` opens on, or `None` for a transfer recorded
/// without a launch. It is the item's own once the recipient takes it, but not before, since the
/// recipient may open on another client than the sender's.
fn recipient(tx: &mut SqliteConnection, id: &str) -> Result<Option<Client>, ReadError> {
    recipient_launches::table
        .find(id)
        .select(recipient_launches::host)
        .first::<String>(tx)
        .optional()
        .map_err(StorageError::from)?
        .map(|host| Client::parse(&host).map_err(|error| invalid("recipient host", error)))
        .transpose()
}

/// Write `offer`, as [`Store::record_offer`] records it.
fn insert_offer(tx: &mut SqliteConnection, offer: &Offer<'_>) -> Result<(), StorageError> {
    let item = offer.item;
    let transfer = offer.transfer;
    let id = transfer.id().to_string();
    if let Some(new) = &offer.new_item {
        diesel::insert_into(items::table)
            .values((
                items::id.eq(item.key()),
                items::name.eq(item.name()),
                items::host.eq(item.client().as_str()),
                items::thread.eq(thread_text(item.owner())),
                items::worktree.eq(item.worktree().to_string_lossy()),
                items::git_dir.eq(new.git_dir.to_string_lossy()),
            ))
            .execute(tx)?;
    }
    if let Some(title) = offer.title {
        // The first title an offer records stays.
        diesel::update(items::table.find(item.key()).filter(items::title.is_null()))
            .set(items::title.eq(title))
            .execute(tx)?;
    }
    diesel::insert_into(transfers::table)
        .values((
            transfers::id.eq(&id),
            transfers::item.eq(item.key()),
            transfers::sender.eq(transfer
                .sender()
                .map_or_default(|sender| sender.to_string())),
            transfers::requested_thread.eq(transfer.requested().map(|h| h.native_id().to_string())),
            transfers::next_action.eq(transfer.next_action()),
        ))
        .execute(tx)?;
    diesel::insert_into(offers::table)
        .values((
            offers::transfer.eq(&id),
            offers::new_item.eq(offer.new_item.is_some()),
        ))
        .execute(tx)?;
    if let Some((decision, input_hash)) = offer.decision {
        diesel::insert_into(lane_decisions::table)
            .values((
                lane_decisions::id.eq(&id),
                lane_decisions::lane.eq(decision.stated.lane.to_string()),
                lane_decisions::model.eq(decision.setting.family().to_string()),
                lane_decisions::effort.eq(decision.setting.effort().as_str()),
                lane_decisions::reason.eq(decision.stated.reason.as_str()),
                lane_decisions::input_hash.eq(input_hash),
            ))
            .execute(tx)?;
    }
    let client = match (offer.decision, offer.copy_of) {
        (Some((decision, _)), _) => decision.setting.family().client(),
        (None, Some(original)) => original.client(),
        (None, None) => item.client(),
    };
    diesel::insert_into(recipient_launches::table)
        .values((
            recipient_launches::transfer.eq(&id),
            recipient_launches::host.eq(client.as_str()),
            recipient_launches::prompt.eq(offer.prompt),
            recipient_launches::directory.eq(offer.directory.to_string_lossy()),
            recipient_launches::history.eq(""),
            recipient_launches::copy_of.eq(offer.copy_of.map(|of| of.to_string())),
        ))
        .execute(tx)?;
    Ok(())
}

impl Store {
    /// The item named `name` in the worktree `worktree`, if TJ holds one.
    pub fn handoff_item(&mut self, worktree: &Path, name: &str) -> Result<Option<Work>, ReadError> {
        let worktree = worktree.to_string_lossy().into_owned();
        let name = name.to_owned();
        self.connection.read(ReadError::from, |tx| {
            let row: Option<ItemRow> = items::table
                .filter(items::worktree.eq(&worktree))
                .filter(items::name.eq(&name))
                .select(item_columns())
                .first(tx)
                .optional()
                .map_err(StorageError::from)?;
            row.map(|row| item(tx, row)).transpose()
        })
    }

    /// The offer of the item `key` still waiting for a recipient, if any.
    pub fn waiting_offer(&mut self, key: &str) -> Result<Option<Transfer>, ReadError> {
        let key = key.to_owned();
        self.connection.read(ReadError::from, |tx| {
            let row: Option<(TransferRow, String)> = transfers::table
                .inner_join(items::table)
                .filter(transfers::item.eq(&key))
                .filter(transfers::state.eq(State::Offered.to_string()))
                .select((transfer_columns(), items::host))
                .first(tx)
                .optional()
                .map_err(StorageError::from)?;
            row.map(|(row, host)| {
                let host = Client::parse(&host).map_err(|error| invalid("host", error))?;
                transfer(tx, host, row)
            })
            .transpose()
        })
    }

    /// Record `offer`: its new item, if it brings one, the transfer, its lane and the
    /// recipient's first prompt, all or none. The item stays as it is until a recipient takes it.
    ///
    /// # Errors
    ///
    /// [`OfferError::OwnerChanged`] when the item isn't as `offer` read it any more.
    pub fn record_offer(&mut self, offer: &Offer<'_>) -> Result<(), OfferError> {
        self.connection.write(
            |error| OfferError::Storage(error.into()),
            |tx| {
                let item = offer.item;
                let unchanged: i64 = items::table
                    .find(item.key())
                    .filter(items::host.eq(item.client().as_str()))
                    .filter(items::thread.eq(thread_text(item.owner())))
                    .count()
                    .get_result(tx)
                    .map_err(StorageError::from)?;
                if offer.new_item.is_none() && unchanged != 1 {
                    return Err(OfferError::OwnerChanged(item.name().to_owned()));
                }
                Ok(insert_offer(tx, offer)?)
            },
        )
    }

    /// The transfer `id`, its item, lane and first prompt.
    pub fn handoff(&mut self, id: TypedUuid<Transfer>) -> Result<Option<Handoff>, ReadError> {
        let id = id.to_string();
        self.connection.read(ReadError::from, |tx| {
            let Some((transfer_row, item_row)) = transfers::table
                .find(&id)
                .inner_join(items::table)
                .select((transfer_columns(), item_columns()))
                .first::<(TransferRow, ItemRow)>(tx)
                .optional()
                .map_err(StorageError::from)?
            else {
                return Ok(None);
            };
            let item = item(tx, item_row)?;
            let transfer = transfer(tx, item.client(), transfer_row)?;
            let client = recipient(tx, &id)?.unwrap_or(item.client());
            let decided = decision_of(tx, client, &id)?;
            let launch: Option<(String, String, Option<String>)> = recipient_launches::table
                .find(&id)
                .select((
                    recipient_launches::prompt,
                    recipient_launches::directory,
                    recipient_launches::copy_of,
                ))
                .first(tx)
                .optional()
                .map_err(StorageError::from)?;
            let (prompt, directory, copy_of) =
                launch.map_or((None, None, None), |(prompt, directory, copy_of)| {
                    (Some(prompt), Some(PathBuf::from(directory)), copy_of)
                });
            let copy_of = copy_of
                .map(|original| Handle::parse(&original))
                .transpose()
                .map_err(|error| invalid("copy_of", error))?;
            let (decision, input_hash) = decided.map_or((None, None), |(d, h)| (Some(d), Some(h)));
            Ok(Some(Handoff {
                transfer,
                item,
                client,
                decision,
                input_hash,
                prompt,
                directory,
                copy_of,
            }))
        })
    }

    /// Open the recipient of the waiting transfer `id` with `setting` and the first prompt
    /// `prompt`, in place of what its offer recorded.
    pub fn place_offer(
        &mut self,
        id: TypedUuid<Transfer>,
        setting: &Setting,
        prompt: &str,
    ) -> Result<(), StorageError> {
        let id = id.to_string();
        self.connection.write(StorageError::from, |tx| {
            diesel::update(lane_decisions::table.find(&id))
                .set((
                    lane_decisions::model.eq(setting.family().to_string()),
                    lane_decisions::effort.eq(setting.effort().as_str()),
                ))
                .execute(tx)?;
            diesel::update(recipient_launches::table.find(&id))
                .set((
                    recipient_launches::host.eq(setting.family().client().as_str()),
                    recipient_launches::prompt.eq(prompt),
                ))
                .execute(tx)?;
            Ok(())
        })
    }

    /// Every offer still waiting for a recipient, with its item.
    pub fn waiting_offers(&mut self) -> Result<Vec<(Transfer, Work)>, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            let rows: Vec<(TransferRow, ItemRow)> = transfers::table
                .inner_join(items::table)
                .filter(transfers::state.eq(State::Offered.to_string()))
                .select((transfer_columns(), item_columns()))
                .load(tx)
                .map_err(StorageError::from)?;
            rows.into_iter()
                .map(|(offer, work)| {
                    let work = item(tx, work)?;
                    Ok((transfer(tx, work.client(), offer)?, work))
                })
                .collect()
        })
    }

    /// Record that `recipient` has the assignment of the waiting transfer `id`, though it hasn't
    /// accepted it yet.
    pub(crate) fn assign_transfer(
        &mut self,
        id: TypedUuid<Transfer>,
        recipient: Handle,
    ) -> Result<(), StorageError> {
        self.connection.write(StorageError::from, |tx| {
            diesel::replace_into(transfer_assignments::table)
                .values((
                    transfer_assignments::host.eq(recipient.client().as_str()),
                    transfer_assignments::native_id.eq(recipient.native_id().to_string()),
                    transfer_assignments::transfer.eq(id.to_string()),
                ))
                .execute(tx)?;
            Ok(())
        })
    }

    /// The transfer whose assignment `recipient` has though it never accepted it, whoever has the
    /// transfer now.
    pub(crate) fn assigned_to(
        &mut self,
        recipient: Handle,
    ) -> Result<Option<TypedUuid<Transfer>>, ReadError> {
        self.connection.read(ReadError::from, |tx| {
            let id: Option<String> = transfer_assignments::table
                .find((
                    recipient.client().as_str(),
                    recipient.native_id().to_string(),
                ))
                .select(transfer_assignments::transfer)
                .first(tx)
                .optional()
                .map_err(StorageError::from)?;
            id.map(|id| id.parse().map_err(|error| invalid("transfer", error)))
                .transpose()
        })
    }

    /// Let `recipient` go on without the assignment it has.
    pub(crate) fn forget_assignment(&mut self, recipient: Handle) -> Result<(), StorageError> {
        self.connection.write(StorageError::from, |tx| {
            delete_assignment(tx, recipient)?;
            Ok(())
        })
    }

    /// The recipient `receiver` took the transfer `id` at `now`: the item becomes its work, and it
    /// owns each of `tracked`, the tracker items the item names, in one write. Returns those
    /// another session came to own first, which stay its own.
    pub fn accept_transfer(
        &mut self,
        id: TypedUuid<Transfer>,
        receiver: Handle,
        tracked: &[Reference],
        now: DateTime<Utc>,
    ) -> Result<Vec<Reference>, AcceptError> {
        self.connection.write(
            |error| AcceptError::Storage(error.into()),
            |tx| {
                let key = id.to_string();
                let (transfer_row, item_row) = transfers::table
                    .find(&key)
                    .inner_join(items::table)
                    .select((transfer_columns(), item_columns()))
                    .first::<(TransferRow, ItemRow)>(tx)
                    .optional()
                    .map_err(StorageError::from)?
                    .ok_or(AcceptError::Unknown(id))?;
                let item = item(tx, item_row)?;
                let mut transfer = transfer(tx, item.client(), transfer_row)?;
                if transfer.state() == State::Accepted && transfer.receiver() == Some(receiver) {
                    return Ok(Vec::new());
                }
                transfer.accept(receiver)?;
                let moved = diesel::update(
                    items::table
                        .find(item.key())
                        .filter(items::thread.eq(thread_text(item.owner()))),
                )
                .set((
                    items::thread.eq(receiver.native_id().to_string()),
                    items::host.eq(receiver.client().as_str()),
                ))
                .execute(tx)
                .map_err(StorageError::from)?;
                if moved != 1 {
                    return Err(AcceptError::OwnerChanged(item.name().to_owned()));
                }
                diesel::update(transfers::table.find(&key))
                    .set((
                        transfers::state.eq(State::Accepted.to_string()),
                        transfers::receiver.eq(receiver.native_id().to_string()),
                        transfers::detail.eq("The recipient opened with the assignment."),
                    ))
                    .execute(tx)
                    .map_err(StorageError::from)?;
                delete_assignment(tx, receiver).map_err(StorageError::from)?;
                // An app opens a copy itself, so only what it takes tells that it is one.
                let original: Option<Option<String>> = recipient_launches::table
                    .find(&key)
                    .select(recipient_launches::copy_of)
                    .first(tx)
                    .optional()
                    .map_err(StorageError::from)?;
                if let Some(Some(original)) = original {
                    let session = sessions::table
                        .filter(sessions::host.eq(receiver.client().as_str()))
                        .filter(sessions::native_id.eq(receiver.native_id().to_string()))
                        .select(sessions::id);
                    diesel::update(launches::table.filter(launches::session.eq_any(session)))
                        .set(launches::copy_of.eq(original))
                        .execute(tx)
                        .map_err(StorageError::from)?;
                }
                diesel::update(lane_decisions::table.find(&key))
                    .set(lane_decisions::thread.eq(receiver.native_id().to_string()))
                    .execute(tx)
                    .map_err(StorageError::from)?;
                let mut tracked = tracked.to_vec();
                // A session opened for this transfer may have finished an item already, before
                // its client recorded it.
                if transfer.requested().is_none() {
                    let finished: Vec<String> = pr_waits::table
                        .inner_join(pr_decisions::table)
                        .filter(pr_decisions::kind.eq(DecisionKind::Closeout.as_str()))
                        .filter(pr_decisions::thread.eq(receiver.native_id().to_string()))
                        .select(pr_waits::issue)
                        .load(tx)
                        .map_err(StorageError::from)?;
                    tracked.retain(|item| {
                        !finished
                            .iter()
                            .any(|issue| Reference::parse(issue, None).as_ref() == Ok(item))
                    });
                }
                Tables(tx)
                    .own(receiver, &tracked, now)
                    .map_err(AcceptError::Own)
            },
        )
    }

    /// Withdraw the transfer `id` while it still waits.
    pub fn cancel_transfer(&mut self, id: TypedUuid<Transfer>) -> Result<(), CancelError> {
        self.connection.write(
            |error| CancelError::Storage(error.into()),
            |tx| {
                let key = id.to_string();
                let (transfer_row, host): (TransferRow, String) = transfers::table
                    .find(&key)
                    .inner_join(items::table)
                    .select((transfer_columns(), items::host))
                    .first(tx)
                    .optional()
                    .map_err(StorageError::from)?
                    .ok_or(CancelError::Unknown(id))?;
                let mut transfer = transfer(
                    tx,
                    Client::parse(&host).map_err(|error| invalid("host", error))?,
                    transfer_row,
                )?;
                transfer.cancel()?;
                diesel::update(transfers::table.find(&key))
                    .set(transfers::state.eq(State::Cancelled.to_string()))
                    .execute(tx)
                    .map_err(StorageError::from)?;
                Ok(())
            },
        )
    }

    /// What `tj item status` shows of the item `name` in `worktree`.
    pub fn item_status(
        &mut self,
        worktree: &Path,
        name: &str,
    ) -> Result<Option<Status>, ReadError> {
        let worktree = worktree.to_string_lossy().into_owned();
        let name = name.to_owned();
        self.connection.read(ReadError::from, |tx| {
            let Some(row) = items::table
                .filter(items::worktree.eq(&worktree))
                .filter(items::name.eq(&name))
                .select(item_columns())
                .first::<ItemRow>(tx)
                .optional()
                .map_err(StorageError::from)?
            else {
                return Ok(None);
            };
            let item = item(tx, row)?;
            let client = item.client();
            let rows: Vec<TransferRow> = transfers::table
                .filter(transfers::item.eq(item.key()))
                .order_by(diesel::dsl::sql::<diesel::sql_types::BigInt>(
                    "transfers.rowid",
                ))
                .select(transfer_columns())
                .load(tx)
                .map_err(StorageError::from)?;
            let mut transfers = Vec::new();
            for row in rows {
                let transfer = transfer(tx, client, row)?;
                let id = transfer.id().to_string();
                let opens_on = recipient(tx, &id)?.unwrap_or(client);
                let decision = decision_of(tx, opens_on, &id)?.map(|(decision, _)| decision);
                transfers.push((transfer, decision));
            }
            let waits = pr_waits::table
                .filter(pr_waits::item.eq(item.key()))
                .select((
                    pr_waits::pr,
                    pr_waits::condition,
                    pr_waits::state,
                    pr_waits::last_error,
                ))
                .load::<(String, String, String, Option<String>)>(tx)
                .map_err(StorageError::from)?
                .into_iter()
                .map(|(pr, condition, state, last_error)| Wait {
                    pr,
                    condition,
                    state,
                    last_error,
                })
                .collect();
            let notices: Vec<Notice> = match item.owner() {
                Some(owner) => messages::table
                    .left_join(receipts::table.on(receipts::message.eq(messages::id)))
                    .filter(
                        messages::host
                            .eq(owner.client().as_str())
                            .and(messages::native_id.eq(owner.native_id().to_string())),
                    )
                    .order_by(messages::sequence)
                    .select((messages::id, receipts::state.nullable()))
                    .load::<(String, Option<String>)>(tx)
                    .map_err(StorageError::from)?
                    .into_iter()
                    .map(|(id, receipt)| Notice { id, receipt })
                    .collect(),
                None => Vec::new(),
            };
            let reviews = pr_decisions::table
                .filter(pr_decisions::item.eq(item.key()))
                .filter(pr_decisions::kind.eq(DecisionKind::Review.as_str()))
                .order_by(pr_decisions::id)
                .select((pr_decisions::id, pr_decisions::delivery))
                .load::<(Option<i64>, String)>(tx)
                .map_err(StorageError::from)?;
            let notices = notices
                .into_iter()
                .chain(reviews.into_iter().map(|(id, delivery)| Notice {
                    // An `INTEGER PRIMARY KEY` is the row's ID, so it is never null.
                    id: format!("review-{}", id.unwrap_or_default()),
                    receipt: (delivery != delivery::State::Pending.as_str()).then_some(delivery),
                }))
                .collect();
            Ok(Some(Status {
                item,
                transfers,
                waits,
                notices,
            }))
        })
    }
}
