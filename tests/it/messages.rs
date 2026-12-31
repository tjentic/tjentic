//! Checks that sessions receive their own messages until acknowledged and that retries preserve
//! message identity.

use std::path::Path;

use chrono::DateTime;
use diesel::{RunQueryDsl, sql_query, sql_types::Text};
use newtype_uuid::{GenericUuid, TypedUuid};
use tj::{
    domain::{
        client::Client,
        message::{
            Body, Message,
            ports::{Messages, PendingError, RecordReceiptError, SendError},
        },
        session::{Handle, Launch, Placement, Title, Wrapper},
    },
    processes::{
        Table,
        asker::{Agent, Kept, Refusal},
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

    fn pending(&self, session: Handle) -> Result<Vec<Message>, PendingError> {
        self.tokio.block_on(self.worker.pending(session))
    }

    fn record_receipt(
        &self,
        session: Handle,
        id: TypedUuid<Message>,
    ) -> Result<(), RecordReceiptError> {
        self.tokio.block_on(self.worker.record_receipt(session, id))
    }
}

/// The IDs and bodies of a session's pending messages, read through a new connection.
fn pending(root: &Path, session: Handle) -> Vec<(TypedUuid<Message>, String)> {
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
    store.send(&message(1, other_host, "other host")).unwrap();
    store
        .send(&message(4, other_thread, "other thread"))
        .unwrap();
    store.send(&message(2, session(), "second")).unwrap();

    let both = vec![(id(3), "first".to_owned()), (id(2), "second".to_owned())];
    assert_eq!(pending(root, session()), both);
    // Reading pending messages delivers nothing: a reconnecting session gets them again.
    assert_eq!(pending(root, session()), both);
    assert_eq!(
        pending(root, other_host),
        vec![(id(1), "other host".to_owned())]
    );
    assert_eq!(
        pending(root, other_thread),
        vec![(id(4), "other thread".to_owned())]
    );

    store.record_receipt(session(), id(3)).unwrap();
    assert_eq!(pending(root, session()), vec![(id(2), "second".to_owned())]);
    // A receipt recorded again, as after a crash before the driver heard back, changes nothing.
    store.record_receipt(session(), id(3)).unwrap();
    store.record_receipt(session(), id(2)).unwrap();
    assert_eq!(pending(root, session()), vec![]);
    assert_eq!(receipts(root), 2);

    // Sending a delivered message again doesn't make it pending again.
    store.send(&message(3, session(), "first")).unwrap();
    assert_eq!(pending(root, session()), vec![]);
    assert_eq!(pending(root, other_host).len(), 1);
    assert_eq!(pending(root, other_thread).len(), 1);
}

#[test]
fn a_receipt_names_a_message_sent_to_that_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = open(root);
    let [other_host, other_thread] = neighbours();
    store.send(&message(1, other_host, "other host")).unwrap();
    store
        .send(&message(2, other_thread, "other thread"))
        .unwrap();

    for unknown in [id(1), id(2), id(9)] {
        let error = store.record_receipt(session(), unknown).unwrap_err();
        assert!(
            matches!(error, RecordReceiptError::UnknownMessage { id } if id == unknown),
            "{error:?}"
        );
    }
    assert_eq!(receipts(root), 0);
    assert_eq!(pending(root, other_host).len(), 1);
    assert_eq!(pending(root, other_thread).len(), 1);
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
        message(1, other_host, "Subagent finished."),
        message(1, other_thread, "Subagent finished."),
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
        pending(root, session()),
        vec![(id(1), "Subagent finished.".to_owned())]
    );
    assert_eq!(pending(root, other_host), vec![]);
    assert_eq!(pending(root, other_thread), vec![]);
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
    let PendingError::Unavailable(source) = store.pending(session()).unwrap_err();
    assert!(
        source.to_string().starts_with("invalid stored id:"),
        "{source}"
    );
    assert!(source.source().is_some());

    sql_query("UPDATE messages SET id=?, body=' '")
        .bind::<Text, _>(id(0xbad).to_string())
        .execute(&mut sql(root))
        .unwrap();
    let PendingError::Unavailable(source) = store.pending(session()).unwrap_err();
    assert!(
        source.to_string().starts_with("invalid stored body:"),
        "{source}"
    );

    // Sending under a damaged row's ID can't tell whether it is the same message.
    let error = store.send(&message(0xbad, session(), "first")).unwrap_err();
    assert!(matches!(error, SendError::Unavailable(_)), "{error:?}");
}

#[test]
fn an_agent_is_told_once_a_minute_which_session_it_may_not_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let [other, unopened] = neighbours();
    let at = |second: i64| DateTime::from_timestamp(1_800_000_000 + second, 0).unwrap();
    // The `tj` 10 runs `session`, 20 another, "Fix it", and 30 a Codex thread not known yet.
    for (tj, conversation, title) in [
        (10, Some(session()), None),
        (20, Some(other), Some("Fix it")),
        (30, None, Some("New")),
    ] {
        let placement = Placement {
            client: conversation.map_or(Client::Codex, Handle::client),
            cwd: tmp.path().to_path_buf(),
            worktree: None,
            host: None,
            title: title.map(|title| Title::parse(title).unwrap()),
            item: None,
            parent: None,
            copy_of: None,
        };
        let wrapper = Wrapper::new(tj, at(0));
        let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, at(0));
        store
            .open_launch(launch, conversation, &Table, at(0))
            .unwrap();
    }
    let by_tj = |tj| Agent {
        session: None,
        tj: Some(tj),
    };
    let of = |agent| Kept::Session {
        agent,
        starter: None,
    };
    let mut refuse = |asker, kept, second| {
        let refusal = Refusal { asker, kept };
        store.refuse(refusal, at(second)).unwrap()
    };

    // Known only by the `tj` that runs its client.
    assert!(!refuse(by_tj(10), of(by_tj(20)), 0));
    assert!(!refuse(by_tj(10), of(by_tj(20)), 1));
    assert!(!refuse(by_tj(10), of(by_tj(30)), 2));
    assert!(!refuse(by_tj(10), Kept::Runtime, 3));
    // Its own session's, and one whose conversation nothing names.
    let own = Agent {
        session: Some(session()),
        tj: None,
    };
    assert!(refuse(by_tj(10), of(own), 4));
    assert!(!refuse(by_tj(30), of(own), 5));
    assert!(!refuse(by_tj(99), Kept::Command, 6));
    // A `tj` that its command started and that runs another client.
    let nested = Kept::Session {
        agent: by_tj(20),
        starter: Some(own),
    };
    assert!(refuse(by_tj(10), nested, 7));
    // After `/clear`, which gave its commands another ID: what it started before is its own, and
    // it is told where its `tj watch` listens.
    let cleared = Agent {
        session: Some(unopened),
        tj: Some(10),
    };
    assert!(refuse(cleared, of(own), 8));
    assert!(!refuse(cleared, Kept::Command, 9));
    // Not again while the first still waits, however long that is.
    assert!(!refuse(by_tj(10), of(by_tj(20)), 600));

    let told: Vec<_> = pending(tmp.path(), session())
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    let named = [
        format!("session {other} (\"Fix it\")"),
        "the session \"New\"".to_owned(),
        "its background runtime, which every session uses,".to_owned(),
        "a command the user runs outside any session".to_owned(),
    ];
    assert_eq!(told.len(), named.len(), "{told:#?}");
    for (text, name) in told.iter().zip(named) {
        assert!(
            text.starts_with(&format!("TJ kept {name} running.")),
            "{text}"
        );
    }
    assert_eq!(pending(tmp.path(), unopened), []);

    // Once another tab has had that one, its watch serves the one it was cleared to instead.
    for (tj, conversation, second) in [(10, unopened, 700), (20, session(), 701)] {
        let tab = Wrapper::new(tj, at(0));
        store.note_caller(tab, conversation, at(second)).unwrap();
    }
    let refusal = Refusal {
        asker: by_tj(10),
        kept: Kept::Runtime,
    };
    assert!(!store.refuse(refusal, at(800)).unwrap());
    assert_eq!(pending(tmp.path(), session()).len(), told.len());
    assert_eq!(pending(tmp.path(), unopened).len(), 1);
}
