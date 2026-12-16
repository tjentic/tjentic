use std::str::FromStr;

use diesel::{
    ExpressionMethods, Insertable, QueryDsl, Queryable, RunQueryDsl, Selectable, SelectableHelper,
    dsl::{exists, not, select},
    insert_into,
    sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use uuid::Uuid;

use super::{
    ReadError, SqliteConnectionExt, Store,
    schema::{messages, receipts},
    worker::Worker,
};
use crate::domain::{
    client::Client,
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

impl Store {
    pub(super) fn send_message(&mut self, message: &Message) -> Result<(), SendError> {
        let id = message.id().to_string();
        self.connection.write(
            |e| SendError::Unavailable(Box::new(e)),
            |tx| {
                insert_into(messages::table)
                    .values(NewMessage::from(message))
                    .on_conflict(messages::id)
                    .do_nothing()
                    .execute(tx)
                    .map_err(|e| SendError::Unavailable(Box::new(e)))?;
                let stored = messages::table
                    .filter(messages::id.eq(&id))
                    .select(MessageRow::as_select())
                    .get_result(tx)
                    .map_err(|e| SendError::Unavailable(Box::new(e)))?;
                let stored =
                    Message::try_from(stored).map_err(|e| SendError::Unavailable(Box::new(e)))?;
                if stored.matches(message) {
                    Ok(())
                } else {
                    Err(SendError::Conflict { id: message.id() })
                }
            },
        )
    }

    pub(super) fn pending_messages(
        &mut self,
        session: Handle,
    ) -> Result<Vec<Message>, PendingError> {
        messages::table
            .filter(messages::host.eq(session.client().as_str()))
            .filter(messages::native_id.eq(session.native_id().to_string()))
            .filter(not(exists(
                receipts::table.filter(receipts::message.eq(messages::id)),
            )))
            .order_by(messages::sequence)
            .select(MessageRow::as_select())
            .load(&mut self.connection)
            .map_err(|e| PendingError::Unavailable(Box::new(e)))?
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
            |e| RecordReceiptError::Unavailable(Box::new(e)),
            |tx| {
                let addressed = select(exists(
                    messages::table
                        .filter(messages::id.eq(&key))
                        .filter(messages::host.eq(session.client().as_str()))
                        .filter(messages::native_id.eq(session.native_id().to_string())),
                ))
                .get_result::<bool>(tx)
                .map_err(|e| RecordReceiptError::Unavailable(Box::new(e)))?;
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
                    .map_err(|e| RecordReceiptError::Unavailable(Box::new(e)))?;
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
