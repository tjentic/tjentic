use std::str::FromStr;

use diesel::{
    ExpressionMethods, Insertable, QueryDsl, Queryable, RunQueryDsl, Selectable, SelectableHelper,
    dsl::{exists, not, select},
    insert_into,
    sqlite::Sqlite,
};
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{
    ReadError, SqliteConnectionExt, Store,
    schema::{messages, receipts},
    stored::Stored,
};
use crate::domain::{
    message::{
        Message,
        ports::{Messages, PendingError, ReceiptError, SendError},
    },
    owner::Host,
    session::Handle,
};

/// A stored message ID that isn't the hyphenated lowercase spelling `tj` writes.
#[derive(Debug, Error)]
#[error("`{0}` is not spelled as tj writes a message ID")]
struct NotCanonical(String);

/// A row of `messages`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = messages, check_for_backend(Sqlite))]
struct MessageRow {
    id: Stored<String>,
    host: Stored<String>,
    native_id: Stored<String>,
    body: Stored<String>,
}

impl TryFrom<MessageRow> for Message {
    type Error = ReadError;

    fn try_from(row: MessageRow) -> Result<Self, Self::Error> {
        let recipient = Handle::new(
            Host::parse(&row.host.read("host")?).map_err(|e| ReadError::invalid("host", e))?,
            Uuid::parse_str(&row.native_id.read("native_id")?)
                .map_err(|e| ReadError::invalid("native_id", e))?,
        );
        let text = row.id.read("id")?;
        let id = TypedUuid::from_str(&text).map_err(|e| ReadError::invalid("id", e))?;
        // Sending and receipts find a row by the ID's hyphenated lowercase text, so a row
        // spelled otherwise could be read but never found again.
        if id.to_string() != text {
            return Err(ReadError::invalid("id", NotCanonical(text)));
        }
        Message::restore(id, recipient, row.body.read("body")?)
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
            host: message.recipient().host().as_str(),
            native_id: message.recipient().native_id().to_string(),
            body: message.body().as_str(),
        }
    }
}

impl Messages for Store {
    fn send(&mut self, message: &Message) -> Result<(), SendError> {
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

    fn pending(&mut self, session: Handle) -> Result<Vec<Message>, PendingError> {
        messages::table
            .filter(messages::host.eq(session.host().as_str()))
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

    fn record_receipt(
        &mut self,
        session: Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), ReceiptError> {
        let key = id.to_string();
        self.connection.write(
            |e| ReceiptError::Unavailable(Box::new(e)),
            |tx| {
                let addressed = select(exists(
                    messages::table
                        .filter(messages::id.eq(&key))
                        .filter(messages::host.eq(session.host().as_str()))
                        .filter(messages::native_id.eq(session.native_id().to_string())),
                ))
                .get_result::<bool>(tx)
                .map_err(|e| ReceiptError::Unavailable(Box::new(e)))?;
                if !addressed {
                    return Err(ReceiptError::UnknownMessage { id });
                }
                insert_into(receipts::table)
                    .values(receipts::message.eq(&key))
                    .on_conflict_do_nothing()
                    .execute(tx)
                    .map_err(|e| ReceiptError::Unavailable(Box::new(e)))?;
                Ok(())
            },
        )
    }
}
