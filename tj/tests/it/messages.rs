use diesel::{RunQueryDsl, sql_query};
use newtype_uuid::{GenericUuid, TypedUuid};
use tj_listener::{
    domain::{
        message::{
            Body, Message,
            ports::{Messages, PendingError, ReceiptError, SendError},
        },
        session::Handle,
    },
    sqlite::Store,
};
use uuid::Uuid;

use super::{NEXT, THREAD, sql};

fn session() -> Handle {
    Handle::parse(&format!("codex:{THREAD}")).unwrap()
}

fn other_session() -> Handle {
    Handle::parse(&format!("claude:{NEXT}")).unwrap()
}

fn id(n: u128) -> TypedUuid<Message> {
    TypedUuid::from_untyped_uuid(Uuid::from_u128(n))
}

fn message(n: u128, recipient: Handle, body: &str) -> Message {
    Message::new(id(n), recipient, Body::new(body.to_owned()).unwrap())
}

/// The IDs and bodies of a session's pending messages, read through a new connection.
fn pending(root: &std::path::Path, session: Handle) -> Vec<(TypedUuid<Message>, String)> {
    Store::open(root)
        .unwrap()
        .pending(session)
        .unwrap()
        .iter()
        .map(|message| {
            assert_eq!(message.recipient(), session);
            (message.id(), message.body().as_str().to_owned())
        })
        .collect()
}

fn count(root: &std::path::Path, table: &str) -> i64 {
    diesel::dsl::sql::<diesel::sql_types::BigInt>(&format!("SELECT count(*) FROM {table}"))
        .get_result(&mut sql(root))
        .unwrap()
}

#[test]
fn a_session_is_given_each_message_until_its_receipt_and_never_after() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    // Sent out of ID order, so the order returned is the order sent.
    store.send(&message(3, session(), "first")).unwrap();
    store
        .send(&message(1, other_session(), "elsewhere"))
        .unwrap();
    store.send(&message(2, session(), "second")).unwrap();

    let both = vec![(id(3), "first".to_owned()), (id(2), "second".to_owned())];
    assert_eq!(pending(root, session()), both);
    // Reading pending messages delivers nothing: a reconnecting session gets them again.
    assert_eq!(pending(root, session()), both);
    assert_eq!(
        pending(root, other_session()),
        vec![(id(1), "elsewhere".to_owned())]
    );

    store.receipt(session(), id(3)).unwrap();
    assert_eq!(pending(root, session()), vec![(id(2), "second".to_owned())]);
    // A receipt recorded again, as after a crash before the driver heard back, changes nothing.
    store.receipt(session(), id(3)).unwrap();
    store.receipt(session(), id(2)).unwrap();
    assert_eq!(pending(root, session()), vec![]);
    assert_eq!(count(root, "receipts"), 2);

    // Sending a delivered message again doesn't make it pending again.
    store.send(&message(3, session(), "first")).unwrap();
    assert_eq!(pending(root, session()), vec![]);
    assert_eq!(
        pending(root, other_session()),
        vec![(id(1), "elsewhere".to_owned())]
    );
}

#[test]
fn a_receipt_names_a_message_sent_to_that_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    store
        .send(&message(1, other_session(), "elsewhere"))
        .unwrap();

    for unknown in [id(1), id(9)] {
        let error = store.receipt(session(), unknown).unwrap_err();
        assert!(
            matches!(error, ReceiptError::UnknownMessage { id } if id == unknown),
            "{error:?}"
        );
    }
    assert_eq!(count(root, "receipts"), 0);
    assert_eq!(pending(root, other_session()).len(), 1);
}

#[test]
fn a_message_sent_twice_is_stored_once_and_other_content_under_its_id_is_a_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let sent = message(1, session(), "Subagent finished.");
    store.send(&sent).unwrap();
    Store::open(root).unwrap().send(&sent).unwrap();
    assert_eq!(count(root, "messages"), 1);

    for other in [
        message(1, session(), "Subagent failed."),
        message(1, other_session(), "Subagent finished."),
    ] {
        let error = store.send(&other).unwrap_err();
        assert!(
            matches!(error, SendError::Conflict { id } if id == sent.id()),
            "{error:?}"
        );
        assert!(
            error.to_string().contains(&sent.id().to_string()),
            "{error}"
        );
    }
    assert_eq!(count(root, "messages"), 1);
    assert_eq!(
        pending(root, session()),
        vec![(id(1), "Subagent finished.".to_owned())]
    );
    assert_eq!(pending(root, other_session()), vec![]);
}

#[test]
fn a_damaged_message_is_an_error_naming_its_column_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    store.send(&message(1, session(), "first")).unwrap();
    for (column, value) in [("id", "not-a-uuid"), ("body", " ")] {
        sql_query(format!("UPDATE messages SET {column}=?"))
            .bind::<diesel::sql_types::Text, _>(value)
            .execute(&mut sql(root))
            .unwrap();

        let PendingError::Unavailable(source) = store.pending(session()).unwrap_err();
        assert!(
            source
                .to_string()
                .starts_with(&format!("invalid stored {column}:")),
            "{source}"
        );
        assert!(source.source().is_some());
        // Only this column is damaged when the next one is.
        sql_query(format!("UPDATE messages SET {column}=?"))
            .bind::<diesel::sql_types::Text, _>(match column {
                "id" => id(1).to_string(),
                _ => "first".to_owned(),
            })
            .execute(&mut sql(root))
            .unwrap();
    }

    // Sending under a damaged row's ID can't tell whether it is the same message.
    sql_query("UPDATE messages SET body=' '")
        .execute(&mut sql(root))
        .unwrap();
    let error = store.send(&message(1, session(), "first")).unwrap_err();
    assert!(matches!(error, SendError::Unavailable(_)), "{error:?}");
}
