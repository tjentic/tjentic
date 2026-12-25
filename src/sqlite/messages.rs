use std::str::FromStr;

use diesel::{
    ExpressionMethods, Insertable, QueryDsl, Queryable, RunQueryDsl, Selectable, SelectableHelper,
    delete,
    dsl::{exists, not, select},
    insert_into,
    result::Error as DieselError,
    sqlite::Sqlite,
    update,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{
    ReadError, SqliteConnectionExt, StorageError, Store,
    schema::{messages, pr_decisions, receipts},
    sessions::Tables,
    worker::Worker,
};
use crate::domain::{
    client::Client,
    delivery::{self, Failure, Submission},
    message::{
        Message, Receipt,
        ports::{Messages, PendingError, RecordReceiptError, SendError},
    },
    session::Handle,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = messages, check_for_backend(Sqlite))]
struct MessageRow {
    id: String,
    host: String,
    native_id: String,
    body: String,
}

impl TryFrom<MessageRow> for Message {
    type Error = ReadError;

    fn try_from(row: MessageRow) -> Result<Self, Self::Error> {
        let recipient = Handle::new(
            Client::parse(&row.host).map_err(|e| ReadError::invalid("host", e))?,
            Uuid::parse_str(&row.native_id).map_err(|e| ReadError::invalid("native_id", e))?,
        );
        Message::restore(
            TypedUuid::from_str(&row.id).map_err(|e| ReadError::invalid("id", e))?,
            recipient,
            row.body,
        )
        .map_err(|e| ReadError::invalid("body", e))
    }
}

/// A message's `messages` row as `tj` writes it. `SQLite` numbers its `sequence`.
#[derive(Insertable)]
#[diesel(table_name = messages)]
struct NewMessage<'a> {
    id: String,
    host: &'static str,
    native_id: String,
    body: &'a str,
}

impl<'a> From<&'a Message> for NewMessage<'a> {
    fn from(message: &'a Message) -> Self {
        Self {
            id: message.id().to_string(),
            host: message.recipient().client().as_str(),
            native_id: message.recipient().native_id().to_string(),
            body: message.body().as_str(),
        }
    }
}

impl Tables<'_> {
    /// Store `message` in the transaction the caller holds. The same message again stores nothing
    /// new.
    pub(super) fn send_message(&mut self, message: &Message) -> Result<(), SendError> {
        insert_into(messages::table)
            .values(NewMessage::from(message))
            .on_conflict(messages::id)
            .do_nothing()
            .execute(self.0)
            .map_err(|e| SendError::Unavailable(Box::new(StorageError::from(e))))?;
        let stored = messages::table
            .filter(messages::id.eq(message.id().to_string()))
            .select(MessageRow::as_select())
            .get_result(self.0)
            .map_err(|e| SendError::Unavailable(Box::new(StorageError::from(e))))?;
        let stored = Message::try_from(stored).map_err(|e| SendError::Unavailable(Box::new(e)))?;
        if stored.matches(message) {
            Ok(())
        } else {
            Err(SendError::Conflict { id: message.id() })
        }
    }

    /// Forget the message with `id` unless it was given to its session, or is being given.
    pub(super) fn withdraw(&mut self, id: TypedUuid<Message>) -> Result<(), DieselError> {
        delete(
            messages::table
                .filter(messages::id.eq(id.to_string()))
                .filter(not(exists(
                    receipts::table.filter(receipts::message.eq(messages::id)),
                ))),
        )
        .execute(self.0)
        .map(|_| ())
    }

    /// Forget the message with `id`, and that its session got it, unless it is being given now.
    pub(super) fn forget(&mut self, id: TypedUuid<Message>) -> Result<(), DieselError> {
        delete(
            receipts::table
                .filter(receipts::message.eq(id.to_string()))
                .filter(receipts::state.ne(Receipt::Claimed.as_str())),
        )
        .execute(self.0)?;
        self.withdraw(id)
    }

    /// Store `message` unless one with its ID is stored, whatever that says: another session may
    /// have filed the same item for the same owner. Returns whether it was stored now.
    pub(super) fn tell_once(&mut self, message: &Message) -> Result<bool, SendError> {
        insert_into(messages::table)
            .values(NewMessage::from(message))
            .on_conflict(messages::id)
            .do_nothing()
            .execute(self.0)
            .map(|rows| rows == 1)
            .map_err(|e| SendError::Unavailable(Box::new(StorageError::from(e))))
    }

    /// Claim `message` for one delivery, before anything contacts its session. Returns whether
    /// this caller has it: a message with any receipt is never given to its session again.
    pub(super) fn claim_message(&mut self, message: &Message) -> Result<bool, DieselError> {
        insert_into(receipts::table)
            .values((
                receipts::message.eq(message.id().to_string()),
                receipts::state.eq(Receipt::Claimed.as_str()),
            ))
            .on_conflict(receipts::message)
            .do_nothing()
            .execute(self.0)
            .map(|rows| rows == 1)
    }

    /// Whether a message or a review notice is claimed, so that something is giving it to its
    /// session now, or stopped while it did.
    pub(super) fn has_claims(&mut self) -> Result<bool, DieselError> {
        let message = receipts::table.filter(receipts::state.eq(Receipt::Claimed.as_str()));
        let notice = pr_decisions::table
            .filter(pr_decisions::delivery.eq(delivery::State::Dispatching.as_str()));
        Ok(select(exists(message)).get_result(self.0)?
            || select(exists(notice)).get_result(self.0)?)
    }

    /// Have each claimed message and review notice wait for its session again, but not a message
    /// that tells of an item the session has lost since.
    pub(super) fn release_claims(&mut self) -> Result<(), DieselError> {
        let claimed: Vec<MessageRow> = messages::table
            .filter(exists(
                receipts::table
                    .filter(receipts::message.eq(messages::id))
                    .filter(receipts::state.eq(Receipt::Claimed.as_str())),
            ))
            .select(MessageRow::as_select())
            .load(self.0)?;
        delete(receipts::table.filter(receipts::state.eq(Receipt::Claimed.as_str())))
            .execute(self.0)?;
        // One that can't be read is left to whoever reads it next, as any other is.
        for message in claimed
            .into_iter()
            .filter_map(|row| Message::try_from(row).ok())
        {
            if self.tells_of_a_lost_item(&message)? {
                self.withdraw(message.id())?;
            }
        }
        update(
            pr_decisions::table
                .filter(pr_decisions::delivery.eq(delivery::State::Dispatching.as_str())),
        )
        .set((
            pr_decisions::delivery.eq(delivery::State::Pending.as_str()),
            pr_decisions::dispatch_token.eq(None::<String>),
        ))
        .execute(self.0)
        .map(|_| ())
    }
}

impl Store {
    pub(super) fn send_message(&mut self, message: &Message) -> Result<(), SendError> {
        self.connection.write(
            |e| SendError::Unavailable(Box::new(StorageError::from(e))),
            |tx| Tables(tx).send_message(message),
        )
    }

    /// Claim `message` for one delivery, before anything contacts its session. Returns whether
    /// this caller has it: a message with any receipt is never given to its session again.
    pub fn claim_message(&mut self, message: &Message) -> Result<bool, RecordReceiptError> {
        Tables(&mut self.connection)
            .claim_message(message)
            .map_err(|e| RecordReceiptError::Unavailable(Box::new(StorageError::from(e))))
    }

    /// Record what became of a claimed `message`: delivered, uncertain, or when nothing reached
    /// the session, pending again unless it tells of an item the session has lost since.
    pub fn finish_message<E>(
        &mut self,
        message: &Message,
        submission: &Submission<E>,
    ) -> Result<(), RecordReceiptError> {
        let claim = receipts::table
            .filter(receipts::message.eq(message.id().to_string()))
            .filter(receipts::state.eq(Receipt::Claimed.as_str()));
        match submission {
            Ok(_) => return self.record_receipt(message.recipient(), message.id()),
            Err(Failure::Unsubmitted(_)) => self.connection.write(
                |e| e,
                |tx| {
                    let mut tables = Tables(tx);
                    delete(claim).execute(tables.0)?;
                    if tables.tells_of_a_lost_item(message)? {
                        tables.withdraw(message.id())?;
                    }
                    Ok(1)
                },
            ),
            Err(Failure::Uncertain(_)) => update(claim)
                .set(receipts::state.eq(Receipt::Uncertain.as_str()))
                .execute(&mut self.connection),
        }
        .map(|_| ())
        .map_err(|e| RecordReceiptError::Unavailable(Box::new(StorageError::from(e))))
    }

    /// The messages for `session` without a receipt, in the order they were first sent.
    pub fn pending_messages(&mut self, session: Handle) -> Result<Vec<Message>, PendingError> {
        messages::table
            .filter(messages::host.eq(session.client().as_str()))
            .filter(messages::native_id.eq(session.native_id().to_string()))
            .filter(not(exists(
                receipts::table.filter(receipts::message.eq(messages::id)),
            )))
            .order_by(messages::sequence)
            .select(MessageRow::as_select())
            .load(&mut self.connection)
            .map_err(|e| PendingError::Unavailable(Box::new(StorageError::from(e))))?
            .into_iter()
            .map(|row| Message::try_from(row).map_err(|e| PendingError::Unavailable(Box::new(e))))
            .collect()
    }

    pub(super) fn record_receipt(
        &mut self,
        session: Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), RecordReceiptError> {
        let key = id.to_string();
        self.connection.write(
            |e| RecordReceiptError::Unavailable(Box::new(StorageError::from(e))),
            |tx| {
                let addressed = select(exists(
                    messages::table
                        .filter(messages::id.eq(&key))
                        .filter(messages::host.eq(session.client().as_str()))
                        .filter(messages::native_id.eq(session.native_id().to_string())),
                ))
                .get_result::<bool>(tx)
                .map_err(|e| RecordReceiptError::Unavailable(Box::new(StorageError::from(e))))?;
                if !addressed {
                    return Err(RecordReceiptError::UnknownMessage { id });
                }
                // A delivery confirms a claim, or an outcome that was uncertain.
                insert_into(receipts::table)
                    .values((
                        receipts::message.eq(&key),
                        receipts::state.eq(Receipt::Delivered.as_str()),
                    ))
                    .on_conflict(receipts::message)
                    .do_update()
                    .set(receipts::state.eq(Receipt::Delivered.as_str()))
                    .execute(tx)
                    .map_err(|e| {
                        RecordReceiptError::Unavailable(Box::new(StorageError::from(e)))
                    })?;
                Ok(())
            },
        )
    }
}

impl Messages for Worker {
    async fn send(&self, message: &Message) -> Result<(), SendError> {
        let message = message.clone();
        self.run(move |store| store.send_message(&message))
            .await
            .map_err(|e| SendError::Unavailable(Box::new(e)))?
    }

    async fn pending(&self, session: Handle) -> Result<Vec<Message>, PendingError> {
        self.run(move |store| store.pending_messages(session))
            .await
            .map_err(|e| PendingError::Unavailable(Box::new(e)))?
    }

    async fn record_receipt(
        &self,
        session: Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), RecordReceiptError> {
        self.run(move |store| store.record_receipt(session, id))
            .await
            .map_err(|e| RecordReceiptError::Unavailable(Box::new(e)))?
    }
}
