//! Creating an item once across lost replies, restarts and concurrent callers, against an
//! in-memory tracker and the real store.

use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use chrono::{DateTime, TimeDelta, Utc};
use diesel::{RunQueryDsl, sql_query};
use newtype_uuid::TypedUuid;
use tj::{
    domain::{
        item::{
            Created, Destination, FieldName, Item, Kind, Placement, Progress, Request, Revision,
            Saved, Step, Title,
            ports::{
                CheckError, EditError, FindError, LinkError, ListError, Listed, MarkedError,
                NotCreated, ReadError as ItemReadError, Requests, SendError, Tracker,
            },
            service::{self, CreateError, FinishError, Outcome, Resolution, Source, Unresolved},
        },
        part::Parts,
        priority::Priority,
        tracker::{Reference, Selection},
    },
    sqlite::{ReadError, Store},
};

const SCOPE: &str = "github.com/paper/widget";

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-28T12:00:00Z")
        .unwrap()
        .to_utc()
        + TimeDelta::minutes(minutes)
}

/// What the next create request does.
#[derive(Clone, Copy)]
enum Reply {
    Deny,
    /// The tracker creates the item but the reply never arrives.
    LoseAfterCreating,
    /// The request fails in a way that could have created the item, but did not.
    LoseWithoutCreating,
    /// The tracker reports an item in another repository.
    Elsewhere,
}

struct Remote {
    item: Item,
    created_at: DateTime<Utc>,
}

/// An in-memory tracker shared by every caller in a test.
#[derive(Default)]
struct Board {
    items: Mutex<Vec<Remote>>,
    links: Mutex<Vec<(String, String)>>,
    creates: AtomicUsize,
    link_requests: AtomicUsize,
    replies: Mutex<VecDeque<Reply>>,
    failing_links: Mutex<usize>,
    /// When set, each create reports that it started and waits to be released.
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    now: Mutex<Option<DateTime<Utc>>>,
    /// When set, the tracker cannot be asked to confirm a work item.
    unreachable: std::sync::atomic::AtomicBool,
    /// When set, the tracker drops a new item's labels, until they are written again.
    drops: std::sync::atomic::AtomicBool,
    /// When set, someone has removed each item's `needs:` labels.
    unneeded: std::sync::atomic::AtomicBool,
    /// When set, someone has given each item a type that is none of TJ's.
    retyped: std::sync::atomic::AtomicBool,
    edits: AtomicUsize,
}

impl Board {
    fn remote_count(&self) -> usize {
        self.items.lock().unwrap().len()
    }

    fn add(&self, item: &Item, created_at: DateTime<Utc>) -> Reference {
        let mut items = self.items.lock().unwrap();
        items.push(Remote {
            item: item.clone(),
            created_at,
        });
        Reference::new("github", SCOPE, &items.len().to_string()).unwrap()
    }
}

struct Fake {
    board: Arc<Board>,
    destination: Destination,
}

impl Fake {
    fn new(board: &Arc<Board>) -> Self {
        Self {
            board: Arc::clone(board),
            destination: Destination::new(Selection::new("github", SCOPE).unwrap(), "paper/widget"),
        }
    }

    fn created(id: usize) -> Created {
        Created::new(
            Reference::new("github", SCOPE, &id.to_string()).unwrap(),
            Some(format!("https://github.com/paper/widget/issues/{id}")),
        )
    }
}

impl Tracker for Fake {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, _: &Item, placement: &Placement) -> Result<(), CheckError> {
        if self.board.unreachable.load(Ordering::SeqCst) {
            return Err(CheckError::Unconfirmed {
                tracker: "Fake",
                source: "unreachable".into(),
            });
        }
        if placement.fields().is_empty() {
            Ok(())
        } else {
            Err(CheckError::Undeclared {
                tracker: "Fake",
                names: vec!["any".to_owned()],
            })
        }
    }

    fn create(&self, item: &Item, _: &Placement) -> Result<Created, SendError> {
        if let Some((started, release)) = &*self.board.gate.lock().unwrap() {
            started.send(()).unwrap();
            release.recv().unwrap();
        }
        self.board.creates.fetch_add(1, Ordering::SeqCst);
        let reply = self.board.replies.lock().unwrap().pop_front();
        let now = self.board.now.lock().unwrap().unwrap_or_else(|| at(0));
        let lost = |message: &str| SendError::Unknown {
            tracker: "Fake",
            source: message.into(),
        };
        match reply {
            Some(Reply::Deny) => Err(SendError::NotCreated(NotCreated::Denied {
                tracker: "Fake",
                source: "HTTP 403: Resource not accessible".into(),
            })),
            Some(Reply::LoseWithoutCreating) => Err(lost("HTTP 502")),
            Some(Reply::Elsewhere) => Ok(Created::new(
                Reference::new("github", "github.com/paper/other", "1").unwrap(),
                None,
            )),
            Some(Reply::LoseAfterCreating) => {
                self.board.add(item, now);
                Err(lost("connection reset"))
            }
            None => {
                let reference = self.board.add(item, now);
                Ok(Self::created(
                    reference.native_id().as_str().parse().unwrap(),
                ))
            }
        }
    }

    fn find(&self, wanted: &Item, since: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        Ok(self
            .board
            .items
            .lock()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, remote)| {
                remote.created_at >= since
                    && remote.item.title() == wanted.title()
                    && remote.item.description() == wanted.description()
            })
            .map(|(index, _)| Self::created(index + 1))
            .collect())
    }

    fn open_marked(&self, _: &str) -> Result<Vec<Created>, MarkedError> {
        Ok(Vec::new())
    }

    fn read(&self, item: &Reference) -> Result<Saved, ItemReadError> {
        let number: usize = item.native_id().as_str().parse().unwrap();
        let items = self.board.items.lock().unwrap();
        let remote = items
            .get(number - 1)
            .ok_or_else(|| ItemReadError::NotFound {
                tracker: "Fake",
                item: item.clone(),
            })?;
        let mut saved = super::holding(&remote.item, Self::created(number));
        if self.board.drops.load(Ordering::SeqCst) {
            saved.labels.clear();
        }
        if self.board.unneeded.load(Ordering::SeqCst) {
            saved.labels.retain(|label| !label.starts_with("needs:"));
        }
        if self.board.retyped.load(Ordering::SeqCst) {
            saved.kind = Some(Err("Epic".to_owned()));
        }
        Ok(saved)
    }

    fn edit(
        &self,
        item: &Reference,
        to: &Item,
        _: &Parts,
        _: Option<Revision>,
    ) -> Result<(), EditError> {
        let number: usize = item.native_id().as_str().parse().unwrap();
        self.board.items.lock().unwrap()[number - 1].item = to.clone();
        self.board.drops.store(false, Ordering::SeqCst);
        self.board.edits.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn open(&self) -> Result<Vec<Listed>, ListError> {
        unreachable!("no case here lists open items")
    }

    fn closed_since(&self, _: DateTime<Utc>) -> Result<Vec<Listed>, ListError> {
        unreachable!("no case here lists closed items")
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        self.board.link_requests.fetch_add(1, Ordering::SeqCst);
        let mut failing = self.board.failing_links.lock().unwrap();
        if *failing > 0 {
            *failing -= 1;
            return Err(LinkError {
                tracker: "Fake",
                source: "HTTP 502".into(),
            });
        }
        let link = (item.to_string(), parent.to_string());
        let mut links = self.board.links.lock().unwrap();
        if !links.contains(&link) {
            links.push(link);
        }
        Ok(())
    }
}

fn work(title: &str) -> Item {
    super::work(title, Kind::Bug)
}

/// A placement under `parent`, with no declared fields.
fn under(parent: Option<&str>) -> Placement {
    Placement::new([], parent.map(|text| Reference::parse(text, None).unwrap())).unwrap()
}

/// Submit the work item called `title` under `parent`.
fn submit<T: Tracker>(
    store: &mut Store,
    tracker: &T,
    title: &str,
    parent: Option<&str>,
    key: Option<TypedUuid<Request>>,
    clock: impl Fn() -> DateTime<Utc>,
) -> Result<Outcome, CreateError> {
    work(title).submit(store, tracker, &super::parts(), under(parent), key, clock)
}

fn open(state: &Path) -> Store {
    Store::open(state).unwrap()
}

#[test]
fn an_item_is_created_once_and_repeating_the_request_returns_it() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fake = Fake::new(&board);
    let first = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap();
    assert_eq!(first.source, Source::Created);
    let again = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(9)).unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!(again.request.id(), first.request.id());
    assert_eq!(again.request.progress(), first.request.progress());
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn separate_request_ids_can_create_identical_items_and_retry_each_independently() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fake = Fake::new(&board);
    let keys = [
        "bdad00c3-2cb6-45da-ad44-9995fdf85de1"
            .parse::<TypedUuid<Request>>()
            .unwrap(),
        "39c30633-4202-42d6-bf8b-be37ba07c377"
            .parse::<TypedUuid<Request>>()
            .unwrap(),
    ];
    for (expected, time) in [(Source::Created, 0), (Source::Recorded, 1)] {
        for (index, key) in keys.into_iter().enumerate() {
            let outcome = submit(
                &mut open(state.path()),
                &fake,
                "Fix",
                None,
                Some(key),
                || at(time),
            )
            .unwrap();
            assert_eq!(outcome.source, expected);
            assert_eq!(outcome.request.id(), key);
            assert_eq!(
                outcome.request.progress().item(),
                Some(&Fake::created(index + 1))
            );
        }
    }
    assert_eq!(board.creates.load(Ordering::SeqCst), 2);
    assert_eq!(board.remote_count(), 2);
}

#[test]
fn a_request_id_cannot_be_reused_for_a_changed_item_or_another_tracker_scope() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let original = Fake::new(&board);
    let key = "c90c449c-5005-485d-877b-b2afdace5335"
        .parse::<TypedUuid<Request>>()
        .unwrap();
    submit(
        &mut open(state.path()),
        &original,
        "Fix",
        None,
        Some(key),
        || at(0),
    )
    .unwrap();

    let other_board = Arc::new(Board::default());
    let other = Fake {
        board: Arc::clone(&other_board),
        destination: Destination::new(
            Selection::new("github", "github.com/paper/other").unwrap(),
            "paper/other",
        ),
    };
    for (tracker, title) in [(&original, "Different title"), (&other, "Fix")] {
        let error = submit(
            &mut open(state.path()),
            tracker,
            title,
            None,
            Some(key),
            || at(1),
        )
        .unwrap_err();
        assert!(
            matches!(error, CreateError::ConflictingRequest(id) if id == key),
            "{error}"
        );
    }
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(other_board.creates.load(Ordering::SeqCst), 0);
    let stored = open(state.path()).request(key).unwrap().unwrap();
    assert_eq!(stored.item(), &work("Fix"));
    assert_eq!(stored.placement(), &under(None));
    assert_eq!(stored.destination(), original.destination());
}

#[test]
fn an_item_the_destination_rejects_records_nothing() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fields = Placement::new(
        [(FieldName::parse("area").unwrap(), "web".to_owned())],
        None,
    )
    .unwrap();
    let mut store = open(state.path());
    assert!(matches!(
        work("Fix").submit(
            &mut store,
            &Fake::new(&board),
            &super::parts(),
            fields,
            None,
            || at(0)
        ),
        Err(CreateError::Check(_))
    ));
    assert_eq!(store.open_requests().unwrap().len(), 0);
    assert_eq!(board.creates.load(Ordering::SeqCst), 0);
}

#[test]
fn a_denied_write_creates_nothing_and_a_later_retry_creates_one() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board.replies.lock().unwrap().push_back(Reply::Deny);
    let fake = Fake::new(&board);
    let error = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::NotCreated {
                source: NotCreated::Denied { .. },
                ..
            }
        ),
        "{error}"
    );
    let pending = open(state.path()).open_requests().unwrap();
    assert!(matches!(
        pending[0].progress(),
        Progress::Requested { refusal: Some(_) }
    ));
    assert_eq!(board.remote_count(), 0);
    let created = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(1)).unwrap();
    assert_eq!(created.source, Source::Created);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn a_lost_reply_with_one_candidate_waits_for_explicit_resolution() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board
        .replies
        .lock()
        .unwrap()
        .push_back(Reply::LoseAfterCreating);
    let fake = Fake::new(&board);
    let mut store = open(state.path());
    let error = submit(&mut store, &fake, "Fix", None, None, || at(0)).unwrap_err();
    let CreateError::Unresolved {
        request,
        unresolved: Unresolved { candidates, .. },
    } = error
    else {
        panic!("expected a candidate for inspection, got {error}");
    };
    assert_eq!(candidates, [Fake::created(1)]);
    assert_eq!(store.open_requests().unwrap().len(), 1);
    service::resolve(&mut store, request, Resolution::Created(Fake::created(1))).unwrap();
    let outcome = submit(&mut store, &fake, "Fix", None, None, || at(1)).unwrap();
    assert_eq!(outcome.source, Source::Recorded);
    assert_eq!(outcome.request.progress().item(), Some(&Fake::created(1)));
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn an_unknown_outcome_stays_pending_until_an_operator_confirms_absence() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board
        .replies
        .lock()
        .unwrap()
        .push_back(Reply::LoseWithoutCreating);
    let fake = Fake::new(&board);
    for minutes in [0, 2, 60] {
        let error = submit(&mut open(state.path()), &fake, "Fix", None, None, || {
            at(minutes)
        })
        .unwrap_err();
        assert!(
            matches!(error, CreateError::Unresolved {unresolved: Unresolved { attempted, ref candidates, .. }, ..} if attempted == at(0) && candidates.is_empty()),
            "{error}"
        );
        assert_eq!(board.creates.load(Ordering::SeqCst), 1);
        assert_eq!(board.remote_count(), 0);
    }
    let mut store = open(state.path());
    let request = store.open_requests().unwrap().pop().unwrap();
    service::resolve(&mut store, request.id(), Resolution::Absent).unwrap();
    let created = submit(&mut store, &fake, "Fix", None, None, || at(61)).unwrap();
    assert_eq!(created.source, Source::Created);
    assert_eq!(board.creates.load(Ordering::SeqCst), 2);
    assert_eq!(board.remote_count(), 1);
}

/// Record a request as a stopped process left it at one boundary.
fn stopped_at(
    state: &Path,
    title: &str,
    parent: Option<&str>,
    step: &str,
    board: &Board,
) -> Request {
    let fake = Fake::new(&Arc::new(Board::default()));
    let (item, placement) = (work(title), under(parent));
    let id = Request::id_for(fake.destination(), &item, &placement);
    let mut request = Request::new(id, fake.destination().clone(), item, placement, at(0));
    if step != "recorded" {
        let Step::Send(_) = request.step(at(0)) else {
            panic!("a new request starts an attempt");
        };
    }
    if matches!(step, "sent" | "created" | "linked") {
        let reference = board.add(&work(title), at(0));
        if matches!(step, "created" | "linked") {
            request
                .created_item(Created::new(reference.clone(), None))
                .unwrap();
        }
        if step == "linked" {
            board
                .links
                .lock()
                .unwrap()
                .push((reference.to_string(), parent.unwrap().to_owned()));
        }
    }
    open(state).record(&request).unwrap();
    request
}

#[test]
fn a_restart_after_each_boundary_ends_with_one_item_and_one_link() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    for step in ["recorded", "attempted", "sent", "created", "linked"] {
        let state = tempfile::tempdir().unwrap();
        let board = Arc::new(Board::default());
        let stopped = stopped_at(state.path(), "Fix", Some(PARENT), step, &board);
        let fake = Fake::new(&board);
        // Only the operator knows whether the interrupted attempt reached the tracker.
        if matches!(step, "attempted" | "sent") {
            let error = submit(
                &mut open(state.path()),
                &fake,
                "Fix",
                Some(PARENT),
                None,
                || at(30),
            )
            .unwrap_err();
            assert!(
                matches!(error, CreateError::Unresolved { .. }),
                "{step}: {error}"
            );
            assert_eq!(board.creates.load(Ordering::SeqCst), 0, "{step}");
            let resolution = if step == "sent" {
                Resolution::Created(Fake::created(1))
            } else {
                Resolution::Absent
            };
            service::resolve(&mut open(state.path()), stopped.id(), resolution).unwrap();
        }
        let outcome = submit(
            &mut open(state.path()),
            &fake,
            "Fix",
            Some(PARENT),
            None,
            || at(31),
        )
        .unwrap_or_else(|error| panic!("{step}: {error}"));
        assert_eq!(board.remote_count(), 1, "{step}");
        assert_eq!(board.links.lock().unwrap().len(), 1, "{step}");
        let expected_creates = usize::from(matches!(step, "recorded" | "attempted"));
        assert_eq!(
            board.creates.load(Ordering::SeqCst),
            expected_creates,
            "{step}"
        );
        assert!(
            matches!(outcome.request.progress(), Progress::Complete { .. }),
            "{step}"
        );
        assert_eq!(
            open(state.path()).open_requests().unwrap().len(),
            0,
            "{step}"
        );
    }
}

#[test]
fn a_failed_parent_link_keeps_the_item_and_the_retry_only_links() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    *board.failing_links.lock().unwrap() = 1;
    let fake = Fake::new(&board);
    let error = submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(0),
    )
    .unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::Finish { source, .. } if matches!(**source, FinishError::Link(_))
        ),
        "{error}"
    );
    assert!(error.to_string().contains(&format!("github:{SCOPE}:1")));
    let outcome = submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(1),
    )
    .unwrap();
    assert_eq!(outcome.source, Source::Recorded);
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.link_requests.load(Ordering::SeqCst), 2);
    assert_eq!(board.links.lock().unwrap().len(), 1);
}

#[test]
fn concurrent_callers_of_the_same_request_create_one_item() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    *board.gate.lock().unwrap() = Some((started_tx, release_rx));
    let caller = |board: Arc<Board>| {
        let state = state.path().to_path_buf();
        thread::spawn(move || {
            submit(
                &mut Store::open(&state).unwrap(),
                &Fake::new(&board),
                "Fix",
                None,
                None,
                || at(0),
            )
        })
    };
    let first = caller(Arc::clone(&board));
    started_rx.recv().unwrap();
    // The first caller is now inside the tracker request; the second must wait for it.
    let second = caller(Arc::clone(&board));
    thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(board.creates.load(Ordering::SeqCst), 0);
    assert!(started_rx.try_recv().is_err());
    release_tx.send(()).unwrap();
    let first = first.join().unwrap().unwrap();
    let second = second.join().unwrap().unwrap();
    assert_eq!(first.source, Source::Created);
    assert_eq!(second.source, Source::Recorded);
    assert_eq!(first.request.progress(), second.request.progress());
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn several_matching_items_are_returned_for_inspection_and_resolved_explicitly() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let request = stopped_at(state.path(), "Fix", None, "attempted", &board);
    board.add(&work("Fix"), at(0));
    let chosen = board.add(&work("Fix"), at(0));
    let fake = Fake::new(&board);
    let error = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(1)).unwrap_err();
    let CreateError::Unresolved {
        request: id,
        unresolved: Unresolved { candidates, .. },
    } = &error
    else {
        panic!("expected ambiguous candidates, got {error}");
    };
    assert_eq!(*id, request.id());
    assert_eq!(candidates.len(), 2);
    assert!(
        error
            .to_string()
            .contains("https://github.com/paper/widget/issues/2")
    );
    let resolved = service::resolve(
        &mut open(state.path()),
        request.id(),
        Resolution::Created(Created::new(chosen.clone(), None)),
    )
    .unwrap();
    assert_eq!(resolved.progress().item().unwrap().reference(), &chosen);
    let outcome = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(2)).unwrap();
    assert_eq!(outcome.source, Source::Recorded);
    assert_eq!(board.creates.load(Ordering::SeqCst), 0);
    // The chosen item belongs to this request alone.
    let other = stopped_at(state.path(), "Other", None, "attempted", &board);
    assert!(matches!(
        service::resolve(
            &mut open(state.path()),
            other.id(),
            Resolution::Created(Created::new(chosen, None))
        ),
        Err(service::ResolveError::Owned { .. })
    ));
}

#[test]
fn an_inspected_absence_allows_the_request_to_be_sent_again() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let request = stopped_at(state.path(), "Fix", None, "attempted", &board);
    let fake = Fake::new(&board);
    assert!(matches!(
        submit(&mut open(state.path()), &fake, "Fix", None, None, || at(1)),
        Err(CreateError::Unresolved { .. })
    ));
    service::resolve(&mut open(state.path()), request.id(), Resolution::Absent).unwrap();
    let outcome = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(1)).unwrap();
    assert_eq!(outcome.source, Source::Created);
    assert_eq!(board.remote_count(), 1);
    // Only an attempt with an unknown outcome can be declared absent.
    assert!(service::resolve(&mut open(state.path()), request.id(), Resolution::Absent).is_err());
}

#[test]
fn an_item_recorded_by_another_request_is_never_adopted() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fake = Fake::new(&board);
    // A different request created an identical-looking item.
    let parent = Some("github:github.com/paper/widget:5");
    submit(&mut open(state.path()), &fake, "Fix", parent, None, || {
        at(0)
    })
    .unwrap();
    let request = stopped_at(state.path(), "Fix", None, "attempted", &board);
    let error = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(1)).unwrap_err();
    assert!(
        matches!(
            error,
            CreateError::Unresolved {
                unresolved: Unresolved { ref candidates, .. },
                ..
            } if candidates.is_empty()
        ),
        "{error}"
    );
    assert_eq!(
        open(state.path())
            .request(request.id())
            .unwrap()
            .unwrap()
            .progress()
            .as_str(),
        "attempted"
    );
}

#[test]
fn checks_guard_a_send_so_a_sent_request_repeats_without_the_tracker() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board.replies.lock().unwrap().push_back(Reply::Deny);
    let fake = Fake::new(&board);
    let create = |title: &str| submit(&mut open(state.path()), &fake, title, None, None, || at(0));
    assert!(matches!(
        create("Refused"),
        Err(CreateError::NotCreated { .. })
    ));
    assert_eq!(create("Done").unwrap().source, Source::Created);
    board.unreachable.store(true, Ordering::SeqCst);
    // A refused request will be sent again, so it is checked again.
    assert!(matches!(
        create("Refused"),
        Err(CreateError::Check(CheckError::Unconfirmed { .. }))
    ));
    // A completed one returns its recorded result without asking the tracker.
    assert_eq!(create("Done").unwrap().source, Source::Recorded);
    assert_eq!(board.creates.load(Ordering::SeqCst), 2);
}

#[test]
fn a_field_the_tracker_dropped_is_written_again_before_the_request_completes() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board.drops.store(true, Ordering::SeqCst);
    let fake = Fake::new(&board);
    let outcome = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap();
    assert!(matches!(
        outcome.request.progress(),
        Progress::Complete { .. }
    ));
    assert_eq!(board.edits.load(Ordering::SeqCst), 1);
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
}

#[test]
fn a_field_someone_removed_before_a_retry_is_not_put_back() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    *board.failing_links.lock().unwrap() = 1;
    let fake = Fake::new(&board);
    submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(0),
    )
    .unwrap_err();
    // A teammate removes its labels before the retry, which reads as the tracker dropping them.
    board.drops.store(true, Ordering::SeqCst);

    let outcome = submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(1),
    )
    .unwrap();

    assert!(matches!(
        outcome.request.progress(),
        Progress::Complete { .. }
    ));
    assert_eq!(board.edits.load(Ordering::SeqCst), 0);
    assert_eq!(board.links.lock().unwrap().len(), 1);
    // It names each mark it lacks, for `tj item edit` to add, its needs included, though no
    // `needs:` mark reads as needing nothing.
    let lacks: Vec<String> = outcome.lacks.iter().map(ToString::to_string).collect();
    assert_eq!(lacks, ["affects:review", "needs:ci"]);
}

#[test]
fn a_retry_names_a_needed_part_someone_removed_though_the_item_reads_complete() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    *board.failing_links.lock().unwrap() = 1;
    let fake = Fake::new(&board);
    submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(0),
    )
    .unwrap_err();
    // Without its `needs:ci` label, the item reads as needing nothing, which is complete.
    board.unneeded.store(true, Ordering::SeqCst);

    let outcome = submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(1),
    )
    .unwrap();

    assert_eq!(board.edits.load(Ordering::SeqCst), 0);
    let lacks: Vec<String> = outcome.lacks.iter().map(ToString::to_string).collect();
    assert_eq!(lacks, ["needs:ci"]);
}

#[test]
fn an_item_someone_changed_before_a_retry_is_left_as_it_is_and_still_linked() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    *board.failing_links.lock().unwrap() = 1;
    board.drops.store(true, Ordering::SeqCst);
    let fake = Fake::new(&board);
    // The tracker drops its labels, the edit restores them, and then the link fails.
    submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(0),
    )
    .unwrap_err();
    // Someone retitles it and the tracker drops its labels again before the retry.
    {
        let mut items = board.items.lock().unwrap();
        let changed = &mut items[0].item;
        *changed = Item::new(
            Title::parse("Fix the login").unwrap(),
            changed.kind(),
            changed.priority(),
            changed.affects().clone(),
            changed.needs().clone(),
            changed.description().clone(),
        );
    }
    board.drops.store(true, Ordering::SeqCst);

    let outcome = submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(1),
    )
    .unwrap();

    assert!(matches!(
        outcome.request.progress(),
        Progress::Complete { .. }
    ));
    // Only the first attempt's edit: TJ never writes over what someone changed.
    assert_eq!(board.edits.load(Ordering::SeqCst), 1);
    // A changed title alone still leaves the same work item, so the marks it lost are named.
    let lacks: Vec<String> = outcome.lacks.iter().map(ToString::to_string).collect();
    assert_eq!(lacks, ["affects:review", "needs:ci"]);
    assert_eq!(
        board.items.lock().unwrap()[0].item.title().as_str(),
        "Fix the login"
    );
    assert_eq!(board.links.lock().unwrap().len(), 1);
}

#[test]
fn a_priority_someone_changed_before_a_retry_is_kept() {
    const PARENT: &str = "github:github.com/paper/widget:100";
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    *board.failing_links.lock().unwrap() = 1;
    let fake = Fake::new(&board);
    submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(0),
    )
    .unwrap_err();
    // A teammate raises it to P1, and the tracker drops its labels before the retry.
    {
        let mut items = board.items.lock().unwrap();
        let triaged = &mut items[0].item;
        *triaged = Item::new(
            triaged.title().clone(),
            triaged.kind(),
            Priority::P1,
            triaged.affects().clone(),
            triaged.needs().clone(),
            triaged.description().clone(),
        );
    }
    board.drops.store(true, Ordering::SeqCst);

    submit(
        &mut open(state.path()),
        &fake,
        "Fix",
        Some(PARENT),
        None,
        || at(1),
    )
    .unwrap();

    assert_eq!(board.edits.load(Ordering::SeqCst), 0);
    assert_eq!(board.items.lock().unwrap()[0].item.priority(), Priority::P1);
    assert_eq!(board.links.lock().unwrap().len(), 1);
}

#[test]
fn a_type_someone_set_that_is_none_of_tj_s_is_left_as_it_is() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board.drops.store(true, Ordering::SeqCst);
    board.retyped.store(true, Ordering::SeqCst);
    let fake = Fake::new(&board);

    let outcome = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap();

    assert!(matches!(
        outcome.request.progress(),
        Progress::Complete { .. }
    ));
    assert_eq!(board.edits.load(Ordering::SeqCst), 0);
}

#[test]
fn an_item_reported_outside_the_scope_leaves_the_request_to_be_resolved() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board.replies.lock().unwrap().push_back(Reply::Elsewhere);
    let fake = Fake::new(&board);
    let error = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap_err();
    let CreateError::Scope { request, source } = &error else {
        panic!("expected an item outside the scope, got {error}");
    };
    assert_eq!(source.item.scope().as_str(), "github.com/paper/other");
    // The attempt was sent, so the tracker may hold an item the request has not recorded.
    let stored = open(state.path()).request(*request).unwrap().unwrap();
    assert!(
        matches!(stored.progress(), Progress::Attempted { .. }),
        "{:?}",
        stored.progress()
    );
}

#[test]
fn a_stored_request_whose_item_is_outside_its_scope_is_unreadable() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fake = Fake::new(&board);
    let created = submit(&mut open(state.path()), &fake, "Fix", None, None, || at(0)).unwrap();
    sql_query(
        "UPDATE tracker_references SET scope = 'github.com/paper/other' \
         WHERE id = (SELECT reference FROM item_requests)",
    )
    .execute(&mut super::sql(state.path()))
    .unwrap();
    let error = open(state.path())
        .request(created.request.id())
        .unwrap_err();
    let read = error.0.downcast_ref::<ReadError>().unwrap();
    assert!(
        matches!(
            read,
            ReadError::Invalid {
                field: "item state",
                ..
            }
        ),
        "{read}"
    );
    assert!(read.to_string().contains("is not an item in"), "{read}");
}
