use diesel::{
    RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{BigInt, Nullable, Text},
};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use std::{path::Path, process::Command, sync::Barrier, thread};
use tj::{
    domain::{
        client::Client,
        delivery::Receipt,
        forge::{IssueRef, Links, Oid, Pull, PullRef, State},
        item::handoff::Work,
        owner::Owner,
        session::{Handle, Role},
        tracker::Reference,
        wait::{Candidate, ItemName, Wait},
    },
    sqlite::{
        Store,
        waits::{BindError, Binding, SaveOutcome},
    },
    worktree::Worktree,
};
use uuid::Uuid;

use super::{ISSUE, MERGE, NEXT, PR, SHA, THREAD, sql};

pub(super) fn owner(host: Client, profile: &Path, thread: &str) -> Owner {
    Owner::new(
        host,
        profile.to_path_buf(),
        Uuid::parse_str(thread).unwrap(),
    )
    .unwrap()
}

fn checkout(root: &Path) -> Worktree {
    if !root.join(".git").is_dir() {
        assert!(
            Command::new("git")
                .args(["init", "--quiet"])
                .arg(root)
                .status()
                .unwrap()
                .success()
        );
    }
    Worktree::discover(root).expect("discover the temporary Git checkout")
}

fn bind(store: &mut Store, root: &Path, owner: &Owner) -> Wait {
    bind_revision(store, root, owner, SHA)
}

fn bind_revision(store: &mut Store, root: &Path, owner: &Owner, revision: &str) -> Wait {
    register(store, root, owner, ISSUE, PR, revision).unwrap()
}

pub(super) fn register(
    store: &mut Store,
    root: &Path,
    owner: &Owner,
    issue: &str,
    pr: &str,
    revision: &str,
) -> Result<Wait, BindError> {
    register_passed(store, root, owner, issue, pr, revision, &[])
}

/// As [`register`], where `owner` goes on with the conversation that has `passed`.
fn register_passed(
    store: &mut Store,
    root: &Path,
    owner: &Owner,
    issue: &str,
    pr: &str,
    revision: &str,
    passed: &[Work],
) -> Result<Wait, BindError> {
    store.bind(&Binding {
        item: &ItemName::parse("widget").unwrap(),
        issue: &IssueRef::parse(issue).unwrap(),
        candidate: &Candidate::accept(
            &pull(pr, State::Open, revision),
            &Oid::parse(revision).unwrap(),
        )
        .unwrap(),
        owner,
        worktree: &checkout(root),
        passed,
    })
}

pub(super) fn links(state: State, revision: &str) -> Links {
    pull(PR, state, revision)
}

fn pull(pr: &str, state: State, revision: &str) -> Links {
    Links::Single(Pull::new(
        PullRef::parse(pr).unwrap(),
        Oid::parse(revision).unwrap(),
        state,
    ))
}

pub(super) fn merged() -> State {
    State::Merged(Oid::parse(MERGE).unwrap())
}

#[test]
fn a_wait_passes_to_a_tab_s_next_conversation_whole_or_not_at_all() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let mut db = sql(root);
    bind(&mut store, root, &owner(Client::Claude, root, THREAD));
    let next = Uuid::new_v4().to_string();
    let to = owner(Client::Claude, root, &next);
    let had = store.handoff_item(checkout(root).root(), "widget").unwrap();
    let passed = [had.unwrap()];
    let wait = || -> (String, String) {
        dsl::sql::<(Text, Text)>("SELECT thread, state FROM pr_waits")
            .get_result(&mut sql(root))
            .unwrap()
    };
    offer(&mut db, "first");

    let refused = register_passed(&mut store, root, &to, ISSUE, PR, SHA, &passed);

    assert!(matches!(refused, Err(BindError::Offered(_))), "{refused:?}");
    assert_eq!(wait(), (THREAD.to_owned(), "pending".to_owned()));
    sql_query("UPDATE transfers SET state='cancelled'")
        .execute(&mut db)
        .unwrap();

    register_passed(&mut store, root, &to, ISSUE, PR, SHA, &passed).unwrap();

    assert_eq!(wait(), (next, "pending".to_owned()));
}

#[test]
fn simultaneous_recovery_after_offline_merge_records_one_closeout_for_each_host() {
    for host in [Client::Codex, Client::Claude] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let tree = checkout(root);
        let mut store = Store::open(root).unwrap();
        let mut db = sql(root);
        {
            sql_query("INSERT INTO items(id,name,thread,worktree,git_dir,host) VALUES('widget','widget',?1,?2,?3,?4)")
                .bind::<Text, _>(THREAD)
                .bind::<Text, _>(tree.root().to_str().unwrap())
                .bind::<Text, _>(tree.git_dir().to_str().unwrap())
                .bind::<Text, _>(host.as_str())
                .execute(&mut db)
                .unwrap();
            let mut wait = bind(&mut store, root, &owner(host, root, THREAD));
            for _minute in 1..=10 {
                wait.observe(&links(State::Open, SHA)).unwrap();
                store.save(&mut wait).unwrap();
            }
            assert_eq!(
                dsl::sql::<BigInt>("SELECT count(*) FROM pr_decisions")
                    .get_result::<i64>(&mut db)
                    .unwrap(),
                0
            );
        }
        let barrier = Barrier::new(2);
        thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let mut store = Store::open(root).unwrap();
                    let mut wait = store.waits().unwrap().remove(0);
                    barrier.wait();
                    for _ in 0..2 {
                        wait.observe(&links(merged(), SHA)).unwrap();
                        store.save(&mut wait).unwrap();
                    }
                    assert!(store.waits().unwrap().is_empty());
                });
            }
        });
        let receipt: (String, String, String, String, String) =
            dsl::sql::<(Text, Text, Text, Text, Text)>(
                "SELECT host,thread,revision,merge_oid,delivery FROM pr_decisions",
            )
            .get_result(&mut db)
            .unwrap();
        assert_eq!(
            receipt,
            (
                host.as_str().into(),
                THREAD.into(),
                SHA.into(),
                MERGE.into(),
                "recorded".into()
            )
        );
        assert_eq!(
            dsl::sql::<BigInt>("SELECT COUNT(*) FROM pr_decisions")
                .get_result::<i64>(&mut db)
                .unwrap(),
            1
        );
        assert_eq!(
            dsl::sql::<Text>("SELECT state FROM items")
                .get_result::<String>(&mut db)
                .unwrap(),
            "closed"
        );
    }
}

/// Offer the one item to another session, which holds its wait back until the offer ends.
fn offer(db: &mut diesel::sqlite::SqliteConnection, id: &str) {
    sql_query(
        "INSERT INTO transfers(id,item,sender,next_action) SELECT ?1,id,thread,'work' FROM items",
    )
    .bind::<Text, _>(id)
    .execute(db)
    .unwrap();
}

#[test]
fn offered_transferred_or_changed_candidates_never_consume_the_original_wait() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let original = owner(Client::Codex, root, THREAD);
    bind(&mut store, root, &original);
    let mut while_held = store.waits().unwrap().remove(0);
    let mut before_transfer = store.waits().unwrap().remove(0);
    let mut db = sql(root);
    offer(&mut db, "first");
    while_held.observe(&links(merged(), SHA)).unwrap();
    store.save(&mut while_held).unwrap();
    db.batch_execute("UPDATE transfers SET state='cancelled'")
        .unwrap();
    sql_query("UPDATE items SET host='claude',thread=?")
        .bind::<Text, _>(NEXT)
        .execute(&mut db)
        .unwrap();
    before_transfer.observe(&links(merged(), SHA)).unwrap();
    store.save(&mut before_transfer).unwrap();
    assert_eq!(
        dsl::sql::<BigInt>("SELECT count(*) FROM pr_decisions")
            .get_result::<i64>(&mut db)
            .unwrap(),
        0
    );

    let recipient = owner(Client::Claude, root, NEXT);
    let mut current = bind(&mut store, root, &recipient);
    assert_eq!(current.generation(), 2);
    for observation in [
        links(merged(), MERGE),
        Links::NotSingle,
        links(State::Closed, SHA),
    ] {
        current.observe(&observation).unwrap();
        store.save(&mut current).unwrap();
    }
    assert!(store.notices(Client::Codex, None).unwrap().is_empty());
    for other in [
        owner(Client::Claude, &root.join("other"), NEXT),
        owner(Client::Claude, root, THREAD),
    ] {
        assert!(
            store
                .notices(Client::Claude, Some(&other))
                .unwrap()
                .is_empty()
        );
    }
    let event = store
        .notices(Client::Claude, Some(&recipient))
        .unwrap()
        .remove(0);
    assert_eq!(event.owner(), &recipient);
    offer(&mut db, "second");
    assert!(store.begin_submission(&event).unwrap().is_none());
    db.batch_execute("UPDATE transfers SET state='cancelled'")
        .unwrap();
    let claim = store.begin_submission(&event).unwrap().unwrap();
    store
        .finish(
            &claim,
            &Ok::<_, tj::domain::delivery::Failure<()>>(Receipt::Emitted),
        )
        .unwrap();
    assert!(
        store
            .notices(Client::Claude, Some(&recipient))
            .unwrap()
            .is_empty()
    );
    drop(store);
    let mut reopened = Store::open(root).unwrap();
    let mut pending = reopened.waits().unwrap().remove(0);
    pending.observe(&links(State::Closed, SHA)).unwrap();
    assert_eq!(pending.events(), []);
}

#[test]
fn already_merged_on_first_observation_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let session = owner(Client::Codex, root, THREAD);
    let mut wait = bind(&mut store, root, &session);
    wait.observe(&links(merged(), SHA)).unwrap();
    store.save(&mut wait).unwrap();
    drop(store);
    let mut reopened = Store::open(root).unwrap();
    let mut completed = bind(&mut reopened, root, &session);
    assert!(completed.observe(&links(State::Open, SHA)).is_err());
    assert!(reopened.waits().unwrap().is_empty());
    assert_eq!(
        dsl::sql::<BigInt>(
            "SELECT count(*) FROM pr_decisions WHERE kind='closeout' AND generation=1"
        )
        .get_result::<i64>(&mut sql(root))
        .unwrap(),
        1
    );
}

#[test]
fn a_forge_outage_preserves_the_wait_and_a_successful_read_clears_the_error() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let mut wait = bind(&mut store, root, &owner(Client::Codex, root, THREAD));
    store.record_error(&wait, "GitHub unavailable").unwrap();
    assert_eq!(store.waits().unwrap().len(), 1);
    assert!(!store.has_closeout(&wait).unwrap());
    wait.observe(&links(merged(), SHA)).unwrap();
    store.save(&mut wait).unwrap();
    assert!(store.has_closeout(&wait).unwrap());
    let error: Option<String> = dsl::sql::<Nullable<Text>>("SELECT last_error FROM pr_waits")
        .get_result(&mut sql(root))
        .unwrap();
    assert_eq!(error, None);
}

#[test]
fn a_finished_item_is_no_session_s_any_more() {
    // The second is a spelling that a tracker's own reference doesn't take.
    for issue in [ISSUE, "https://github.com/paper/widget/issues/+7"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut store = Store::open(root).unwrap();
        let owner = owner(Client::Codex, root, THREAD);
        let mut wait = register(&mut store, root, &owner, issue, PR, SHA).unwrap();
        let session = Handle::new(Client::Codex, Uuid::parse_str(THREAD).unwrap());
        let item = Reference::parse(ISSUE, None).unwrap();
        let now = chrono::Utc::now();
        store.register_discovered(session, root, now).unwrap();
        super::link(&mut store, session, item.clone(), Role::owner());
        assert_eq!(store.item_owner(&item).unwrap(), Some(session));

        wait.observe(&links(merged(), SHA)).unwrap();
        store.save(&mut wait).unwrap();

        assert_eq!(store.item_owner(&item).unwrap(), None);
        let session = store.session(session).unwrap().unwrap();
        assert_eq!(*session.links()[0].role(), Role::former_owner());
    }
}

#[test]
fn a_recipient_owns_the_items_no_other_session_has_and_it_has_not_finished() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let now = chrono::Utc::now();
    let [recipient, other] =
        [THREAD, NEXT].map(|thread| Handle::new(Client::Codex, thread.parse().unwrap()));
    for session in [recipient, other] {
        store.register_discovered(session, root, now).unwrap();
    }
    let item = |number| {
        let issue = format!("https://github.com/paper/widget/issues/{number}");
        Reference::parse(&issue, None).unwrap()
    };
    let (finished, taken, free) = (Reference::parse(ISSUE, None).unwrap(), item(901), item(902));
    // The recipient finishes one item while its offer still waits, under another name.
    let mut wait = bind(&mut store, root, &owner(Client::Codex, root, THREAD));
    wait.observe(&links(merged(), SHA)).unwrap();
    store.save(&mut wait).unwrap();
    super::link(&mut store, other, taken.clone(), Role::owner());
    let id = Uuid::new_v4();
    let mut db = sql(root);
    sql_query(
        "INSERT INTO items(id,name,host,thread,worktree,git_dir) \
         SELECT 'task','task',host,?1,worktree,git_dir FROM items",
    )
    .bind::<Text, _>(NEXT)
    .execute(&mut db)
    .unwrap();
    sql_query("INSERT INTO transfers(id,item,sender,next_action) VALUES(?1,'task',?2,'work')")
        .bind::<Text, _>(id.to_string())
        .bind::<Text, _>(NEXT)
        .execute(&mut db)
        .unwrap();

    let items = [finished.clone(), taken.clone(), free.clone()];
    let kept = store
        .accept_transfer(TypedUuid::from_untyped_uuid(id), recipient, &items, now)
        .unwrap();

    assert_eq!(kept, std::slice::from_ref(&taken));
    assert_eq!(store.item_owner(&finished).unwrap(), None);
    assert_eq!(store.item_owner(&taken).unwrap(), Some(other));
    assert_eq!(store.item_owner(&free).unwrap(), Some(recipient));
}

#[test]
fn a_failed_closeout_rolls_back_its_receipt_and_retains_the_event_for_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let mut wait = bind(&mut store, root, &owner(Client::Codex, root, THREAD));
    wait.observe(&links(merged(), SHA)).unwrap();
    let mut db = sql(root);
    // A handoff under way holds the wait back.
    sql_query("INSERT INTO transfers(id,item,sender,next_action) VALUES('offer',?1,?2,'work')")
        .bind::<Text, _>(wait.item().as_str())
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
    assert!(matches!(
        store.save(&mut wait).unwrap(),
        SaveOutcome::Ineligible
    ));
    assert_eq!(wait.events().len(), 1);
    db.batch_execute("UPDATE transfers SET state='cancelled'")
        .unwrap();
    db.batch_execute("CREATE TRIGGER refuse_closeout BEFORE UPDATE OF state ON items BEGIN SELECT RAISE(ABORT,'fixture refused closeout'); END;").unwrap();
    assert!(store.save(&mut wait).is_err());
    assert!(!store.has_closeout(&wait).unwrap());
    assert_eq!(store.waits().unwrap().len(), 1);
    assert_eq!(wait.events().len(), 1);
    db.batch_execute("DROP TRIGGER refuse_closeout").unwrap();
    store.save(&mut wait).unwrap();
    assert!(store.has_closeout(&wait).unwrap());
    assert_eq!(wait.events(), []);
}

#[test]
fn a_return_to_an_earlier_revision_does_not_revive_its_superseded_notice() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let session = owner(Client::Codex, root, THREAD);
    let mut first = bind(&mut store, root, &session);
    first.observe(&links(State::Closed, SHA)).unwrap();
    store.save(&mut first).unwrap();
    assert_eq!(store.notices(Client::Codex, None).unwrap().len(), 1);
    let second = bind_revision(&mut store, root, &session, MERGE);
    let mut third = bind_revision(&mut store, root, &session, SHA);
    assert_eq!(
        [first.generation(), second.generation(), third.generation()],
        [1, 2, 3]
    );
    assert!(store.notices(Client::Codex, None).unwrap().is_empty());
    third.observe(&links(State::Closed, SHA)).unwrap();
    store.save(&mut third).unwrap();
    assert_eq!(store.notices(Client::Codex, None).unwrap().len(), 1);
}

/// The recipient's next action, a message.
const WORK: &str = "019a0000-0000-7000-8000-0000000000f1";

#[test]
fn accepted_transfers_allow_closeout_after_all_recipient_work_is_finished() {
    for delegated_action in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut store = Store::open(root).unwrap();
        let mut wait = bind(&mut store, root, &owner(Client::Codex, root, NEXT));
        let mut db = sql(root);
        sql_query("INSERT INTO messages(id,host,native_id,body) VALUES(?1,'codex',?2,'recipient assignment')")
            .bind::<Text, _>(WORK)
            .bind::<Text, _>(NEXT)
            .execute(&mut db)
            .unwrap();
        sql_query("INSERT INTO transfers(id,item,sender,receiver,next_action,state,action_message) VALUES('transfer',?1,?2,?3,'work','accepted',?4)")
            .bind::<Text, _>(wait.item().as_str())
            .bind::<Text, _>(THREAD)
            .bind::<Text, _>(NEXT)
            .bind::<Nullable<Text>, _>(delegated_action.then_some(WORK))
            .execute(&mut db)
            .unwrap();
        wait.observe(&links(merged(), SHA)).unwrap();
        store.save(&mut wait).unwrap();
        if delegated_action {
            assert!(!store.has_closeout(&wait).unwrap());
            // A claim alone still holds the wait back; only a delivery releases it.
            sql_query("INSERT INTO receipts(message,state) VALUES(?1,'claimed')")
                .bind::<Text, _>(WORK)
                .execute(&mut db)
                .unwrap();
            let mut claimed = store.waits().unwrap().remove(0);
            claimed.observe(&links(merged(), SHA)).unwrap();
            store.save(&mut claimed).unwrap();
            assert!(!store.has_closeout(&wait).unwrap());
            db.batch_execute("UPDATE receipts SET state='delivered'")
                .unwrap();
            let mut eligible = store.waits().unwrap().remove(0);
            eligible.observe(&links(merged(), SHA)).unwrap();
            store.save(&mut eligible).unwrap();
        }
        assert!(store.has_closeout(&wait).unwrap());
    }
}

#[test]
fn only_explicit_registration_accepts_a_replacement_pr_and_fences_stale_replays() {
    const REPLACEMENT: &str = "https://github.com/paper/widget/pull/18";
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let session = owner(Client::Claude, root, THREAD);
    let mut first = bind(&mut store, root, &session);
    first.observe(&pull(REPLACEMENT, State::Open, SHA)).unwrap();
    store.save(&mut first).unwrap();
    assert_eq!(store.waits().unwrap()[0].pr().as_str(), PR);
    let notice = store
        .notices(Client::Claude, Some(&session))
        .unwrap()
        .remove(0);

    let mut second = register(&mut store, root, &session, ISSUE, REPLACEMENT, SHA).unwrap();
    assert!(store.begin_submission(&notice).unwrap().is_none());
    let mut third = bind(&mut store, root, &session);
    assert_eq!(
        [first.generation(), second.generation(), third.generation()],
        [1, 2, 3]
    );
    assert!(store.begin_submission(&notice).unwrap().is_none());
    first.observe(&links(merged(), SHA)).unwrap();
    assert!(matches!(
        store.save(&mut first).unwrap(),
        SaveOutcome::Ineligible
    ));

    third.observe(&pull(REPLACEMENT, State::Open, SHA)).unwrap();
    store.save(&mut third).unwrap();
    let mut current = register(&mut store, root, &session, ISSUE, REPLACEMENT, SHA).unwrap();
    assert_eq!(current.generation(), 4);
    assert_eq!(
        register(&mut store, root, &session, ISSUE, REPLACEMENT, SHA)
            .unwrap()
            .generation(),
        4
    );
    second.observe(&pull(REPLACEMENT, merged(), SHA)).unwrap();
    assert!(matches!(
        store.save(&mut second).unwrap(),
        SaveOutcome::Ineligible
    ));
    current.observe(&pull(REPLACEMENT, merged(), SHA)).unwrap();
    store.save(&mut current).unwrap();
    assert!(store.has_closeout(&current).unwrap());
    assert!(register(&mut store, root, &session, ISSUE, PR, SHA).is_err());
    let mut db = sql(root);
    assert_eq!(
        dsl::sql::<BigInt>("SELECT count(*) FROM pr_decisions WHERE kind='review' AND pr=")
            .bind::<Text, _>(PR)
            .sql(" AND generation IN (1,3)")
            .get_result::<i64>(&mut db)
            .unwrap(),
        2
    );
    assert_eq!(
        dsl::sql::<BigInt>("SELECT count(*) FROM pr_decisions WHERE kind='closeout' AND pr=")
            .bind::<Text, _>(REPLACEMENT)
            .sql(" AND generation=4")
            .get_result::<i64>(&mut db)
            .unwrap(),
        1
    );
}

#[test]
fn a_replacement_requires_the_existing_issue_and_authorised_owner() {
    const REPLACEMENT: &str = "https://github.com/paper/widget/pull/18";
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut store = Store::open(root).unwrap();
    let session = owner(Client::Claude, root, THREAD);
    bind(&mut store, root, &session);
    for other in [
        owner(Client::Claude, root, NEXT),
        owner(Client::Codex, root, THREAD),
        owner(Client::Claude, &root.join("other"), THREAD),
    ] {
        assert!(register(&mut store, root, &other, ISSUE, REPLACEMENT, SHA).is_err());
    }
    assert!(
        register(
            &mut store,
            root,
            &session,
            "https://github.com/paper/widget/issues/8",
            REPLACEMENT,
            SHA
        )
        .is_err()
    );
    let mut db = sql(root);
    db.batch_execute("UPDATE items SET state='closed'").unwrap();
    assert!(register(&mut store, root, &session, ISSUE, REPLACEMENT, SHA).is_err());
    let unchanged = store.waits().unwrap().remove(0);
    assert_eq!(unchanged.generation(), 1);
    assert_eq!(unchanged.pr().as_str(), PR);

    sql_query("UPDATE items SET state='open', host='codex', thread=?")
        .bind::<Text, _>(NEXT)
        .execute(&mut db)
        .unwrap();
    assert!(register(&mut store, root, &session, ISSUE, REPLACEMENT, SHA).is_err());
    let recipient = owner(Client::Codex, root, NEXT);
    assert_eq!(bind(&mut store, root, &recipient).generation(), 2);
    let replaced = register(&mut store, root, &recipient, ISSUE, REPLACEMENT, SHA).unwrap();
    assert_eq!(replaced.generation(), 3);
    assert_eq!(replaced.pr().as_str(), REPLACEMENT);
}
