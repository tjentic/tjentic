use std::path::Path;

use diesel::{RunQueryDsl, sql_query, sql_types::Text};
use newtype_uuid::{GenericUuid, TypedUuid};
use tj::{
    domain::{
        message::{
            Body, Message,
            ports::{Messages, PendingError, RecordReceiptError, SendError},
        },
        session::Handle,
    },
    sqlite::{Store, worker::Worker},
};
use uuid::Uuid;

use super::{NEXT, THREAD, sql, tokio};

fn session() -> Handle {
    Handle::parse(&format!("codex:{THREAD}")).unwrap()
}

/// Sessions whose handle shares one part with [`session`]'s, so a recipient check that compares
/// only the host or only the native ID lets their messages through.
fn neighbours() -> [Handle; 2] {
    [
        Handle::parse(&format!("claude:{THREAD}")).unwrap(),
        Handle::parse(&format!("codex:{NEXT}")).unwrap(),
    ]
}

fn id(n: u128) -> TypedUuid<Message> {
    TypedUuid::from_untyped_uuid(Uuid::from_u128(n))
}

fn message(n: u128, recipient: Handle, body: &str) -> Message {
    Message::new(id(n), recipient, Body::new(body.to_owned()).unwrap())
}

/// The store's thread, awaited from a synchronous test.
struct Opened {
    worker: Worker,
    tokio: tokio::runtime::Runtime,
}

fn open(root: &Path) -> Opened {
    Opened {
        worker: Worker::spawn(Store::open(root).unwrap()).unwrap(),
        tokio: tokio(),
    }
}

impl Opened {
    fn send(&self, message: &Message) -> Result<(), SendError> {
        self.tokio.block_on(self.worker.send(message))
    }

    fn pending(&self, session: &Handle) -> Result<Vec<Message>, PendingError> {
        self.tokio.block_on(self.worker.pending(session))
    }

    fn record_receipt(
        &self,
        session: &Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), RecordReceiptError> {
        self.tokio.block_on(self.worker.record_receipt(session, id))
    }
}

/// The IDs and bodies of a session's pending messages, read through a new connection.
fn pending(root: &Path, session: &Handle) -> Vec<(TypedUuid<Message>, String)> {
    open(root)
        .pending(session)
        .unwrap()
        .iter()
        .map(|message| {
            assert_eq!(message.recipient(), session);
            (message.id(), message.body().as_str().to_owned())
        })
        .collect()
}

fn messages(root: &Path) -> i64 {
    diesel::dsl::sql::<diesel::sql_types::BigInt>("SELECT count(*) FROM messages")
        .get_result(&mut sql(root))
        .unwrap()
}

fn receipts(root: &Path) -> i64 {
    diesel::dsl::sql::<diesel::sql_types::BigInt>("SELECT count(*) FROM receipts")
        .get_result(&mut sql(root))
        .unwrap()
}

#[test]
fn a_session_is_given_each_message_until_its_receipt_and_never_after() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    let [other_host, other_thread] = neighbours();
    // Sent out of ID order, so the order returned is the order sent.
    store.send(&message(3, session(), "first")).unwrap();
    store
        .send(&message(1, other_host.clone(), "other host"))
        .unwrap();
    store
        .send(&message(4, other_thread.clone(), "other thread"))
        .unwrap();
    store.send(&message(2, session(), "second")).unwrap();

    let both = vec![(id(3), "first".to_owned()), (id(2), "second".to_owned())];
    assert_eq!(pending(root, &session()), both);
    // Reading pending messages delivers nothing: a reconnecting session gets them again.
    assert_eq!(pending(root, &session()), both);
    assert_eq!(
        pending(root, &other_host),
        vec![(id(1), "other host".to_owned())]
    );
    assert_eq!(
        pending(root, &other_thread),
        vec![(id(4), "other thread".to_owned())]
    );

    store.record_receipt(&session(), id(3)).unwrap();
    assert_eq!(
        pending(root, &session()),
        vec![(id(2), "second".to_owned())]
    );
    // A receipt recorded again, as after a crash before the driver heard back, changes nothing.
    store.record_receipt(&session(), id(3)).unwrap();
    store.record_receipt(&session(), id(2)).unwrap();
    assert_eq!(pending(root, &session()), vec![]);
    assert_eq!(receipts(root), 2);

    // Sending a delivered message again doesn't make it pending again.
    store.send(&message(3, session(), "first")).unwrap();
    assert_eq!(pending(root, &session()), vec![]);
    assert_eq!(pending(root, &other_host).len(), 1);
    assert_eq!(pending(root, &other_thread).len(), 1);
}

#[test]
fn a_receipt_names_a_message_sent_to_that_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    let [other_host, other_thread] = neighbours();
    store
        .send(&message(1, other_host.clone(), "other host"))
        .unwrap();
    store
        .send(&message(2, other_thread.clone(), "other thread"))
        .unwrap();

    for unknown in [id(1), id(2), id(9)] {
        let error = store.record_receipt(&session(), unknown).unwrap_err();
        assert!(
            matches!(error, RecordReceiptError::UnknownMessage { id } if id == unknown),
            "{error:?}"
        );
    }
    assert_eq!(receipts(root), 0);
    assert_eq!(pending(root, &other_host).len(), 1);
    assert_eq!(pending(root, &other_thread).len(), 1);
}

#[test]
fn a_message_sent_twice_is_stored_once_and_other_content_under_its_id_is_a_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    let [other_host, other_thread] = neighbours();
    let sent = message(1, session(), "Subagent finished.");
    store.send(&sent).unwrap();
    open(root).send(&sent).unwrap();
    assert_eq!(messages(root), 1);

    for other in [
        message(1, session(), "Subagent failed."),
        message(1, other_host.clone(), "Subagent finished."),
        message(1, other_thread.clone(), "Subagent finished."),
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
    assert_eq!(messages(root), 1);
    assert_eq!(
        pending(root, &session()),
        vec![(id(1), "Subagent finished.".to_owned())]
    );
    assert_eq!(pending(root, &other_host), vec![]);
    assert_eq!(pending(root, &other_thread), vec![]);
}

#[test]
fn the_store_holds_message_and_session_ids_only_as_tj_spells_them() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    store.send(&message(0xbad, session(), "first")).unwrap();
    let canonical = id(0xbad).to_string();
    for spelling in [
        canonical.to_uppercase(),
        canonical.replace('-', ""),
        format!("{{{canonical}}}"),
    ] {
        for statement in [
            "UPDATE messages SET id=?",
            "UPDATE messages SET native_id=?",
        ] {
            let refused = sql_query(statement)
                .bind::<Text, _>(&spelling)
                .execute(&mut sql(root));
            assert!(refused.is_err(), "{statement} with {spelling}");
        }
    }
    // Sending again finds the one row, rather than storing a second spelling beside it.
    store.send(&message(0xbad, session(), "first")).unwrap();
    assert_eq!(messages(root), 1);
}

#[test]
fn a_damaged_message_is_an_error_naming_its_column_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    store.send(&message(0xbad, session(), "first")).unwrap();
    sql_query("UPDATE messages SET id='zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz'")
        .execute(&mut sql(root))
        .unwrap();
    let PendingError::Unavailable(source) = store.pending(&session()).unwrap_err();
    assert!(
        source.to_string().starts_with("invalid stored id:"),
        "{source}"
    );
    assert!(source.source().is_some());

    sql_query("UPDATE messages SET id=?, body=' '")
        .bind::<Text, _>(id(0xbad).to_string())
        .execute(&mut sql(root))
        .unwrap();
    let PendingError::Unavailable(source) = store.pending(&session()).unwrap_err();
    assert!(
        source.to_string().starts_with("invalid stored body:"),
        "{source}"
    );

    // Sending under a damaged row's ID can't tell whether it is the same message.
    let error = store.send(&message(0xbad, session(), "first")).unwrap_err();
    assert!(matches!(error, SendError::Unavailable(_)), "{error:?}");
}
