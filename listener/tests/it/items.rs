//! Creating an item once across lost replies, restarts and concurrent callers, against an
//! in-memory tracker and the real workflow database.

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
use tj_listener::{
    domain::{
        item::{
            Created, Destination, Draft, FieldName, Progress, Request, Title,
            ports::{Candidate, CheckError, FindError, LinkError, Requests, SendError, Tracker},
            service::{self, CreateError, Resolution, SETTLE, SKEW, Source, Unresolved},
        },
        tracker::{Reference, Selection},
    },
    sqlite::Store,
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
}

struct Remote {
    title: String,
    description: String,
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
}

impl Board {
    fn remote_count(&self) -> usize {
        self.items.lock().unwrap().len()
    }

    fn add(&self, title: &str, description: &str, created_at: DateTime<Utc>) -> Reference {
        let mut items = self.items.lock().unwrap();
        items.push(Remote {
            title: title.to_owned(),
            description: description.to_owned(),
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

    fn check(&self, draft: &Draft) -> Result<(), CheckError> {
        if draft.fields().is_empty() {
            Ok(())
        } else {
            Err(CheckError::Undeclared {
                tracker: "Fake",
                names: vec!["any".to_owned()],
            })
        }
    }

    fn create(&self, draft: &Draft) -> Result<Created, SendError> {
        if let Some((started, release)) = &*self.board.gate.lock().unwrap() {
            started.send(()).unwrap();
            release.recv().unwrap();
        }
        self.board.creates.fetch_add(1, Ordering::SeqCst);
        let reply = self.board.replies.lock().unwrap().pop_front();
        let now = self.board.now.lock().unwrap().unwrap_or_else(|| at(0));
        let lost = |message: &str| SendError::Unknown {
            tracker: "Fake",
            message: message.to_owned(),
        };
        match reply {
            Some(Reply::Deny) => Err(SendError::Denied {
                tracker: "Fake",
                message: "HTTP 403: Resource not accessible".to_owned(),
            }),
            Some(Reply::LoseWithoutCreating) => Err(lost("HTTP 502")),
            Some(Reply::LoseAfterCreating) => {
                self.board
                    .add(draft.title().as_str(), draft.description(), now);
                Err(lost("connection reset"))
            }
            None => {
                let reference = self
                    .board
                    .add(draft.title().as_str(), draft.description(), now);
                Ok(Self::created(
                    reference.native_id().as_str().parse().unwrap(),
                ))
            }
        }
    }

    fn find(
        &self,
        draft: &Draft,
        from: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<Candidate>, FindError> {
        Ok(self
            .board
            .items
            .lock()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                (from..=until).contains(&item.created_at)
                    && item.title.eq_ignore_ascii_case(draft.title().as_str())
            })
            .map(|(index, item)| Candidate {
                item: Self::created(index + 1),
                exact: item.title == draft.title().as_str()
                    && item.description == draft.description(),
            })
            .collect())
    }

    fn link_parent(&self, item: &Reference, parent: &Reference) -> Result<(), LinkError> {
        self.board.link_requests.fetch_add(1, Ordering::SeqCst);
        let mut failing = self.board.failing_links.lock().unwrap();
        if *failing > 0 {
            *failing -= 1;
            return Err(LinkError {
                tracker: "Fake",
                message: "HTTP 502".to_owned(),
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

fn draft(title: &str, parent: Option<&str>) -> Draft {
    Draft::new(
        Title::parse(title).unwrap(),
        "Steps to reproduce",
        [],
        parent.map(|text| Reference::parse(text, None).unwrap()),
    )
    .unwrap()
}

fn open(state: &Path) -> Store {
    Store::open(state).unwrap()
}

#[test]
fn an_item_is_created_once_and_repeating_the_request_returns_it() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fake = Fake::new(&board);
    let first = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0)
    })
    .unwrap();
    assert_eq!(first.source, Source::Created);
    let again = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(9)
    })
    .unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!(again.request.id(), first.request.id());
    assert_eq!(again.request.progress(), first.request.progress());
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn a_draft_the_destination_rejects_records_nothing() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    let fields = Draft::new(
        Title::parse("Fix").unwrap(),
        "",
        [(FieldName::parse("area").unwrap(), "web".to_owned())],
        None,
    )
    .unwrap();
    let mut store = open(state.path());
    assert!(matches!(
        service::create(&mut store, &Fake::new(&board), fields, &|| at(0)),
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
    let error = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0)
    })
    .unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::NotCreated {
                source: SendError::Denied { .. },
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
    let created = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(1)
    })
    .unwrap();
    assert_eq!(created.source, Source::Created);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn a_lost_reply_is_recovered_from_the_trackers_records_without_a_second_create() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board
        .replies
        .lock()
        .unwrap()
        .push_back(Reply::LoseAfterCreating);
    let fake = Fake::new(&board);
    let outcome = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0)
    })
    .unwrap();
    assert_eq!(outcome.source, Source::Recovered);
    assert_eq!(
        outcome
            .request
            .progress()
            .item()
            .unwrap()
            .reference()
            .to_string(),
        format!("github:{SCOPE}:1")
    );
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn an_unknown_outcome_waits_until_the_attempt_settles_before_sending_again() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    board
        .replies
        .lock()
        .unwrap()
        .push_back(Reply::LoseWithoutCreating);
    let fake = Fake::new(&board);
    let error = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0)
    })
    .unwrap_err();
    let CreateError::Unresolved {
        reason: Unresolved::Settling { retry_after, .. },
        ..
    } = &error
    else {
        panic!("expected an unresolved attempt, got {error}");
    };
    assert_eq!(*retry_after, at(0) + SETTLE);
    // A retry before the attempt settles still sends nothing.
    assert!(matches!(
        service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| at(
            2
        )),
        Err(CreateError::Unresolved { .. })
    ));
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
    let created = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0) + SETTLE
    })
    .unwrap();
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
    let mut request = Request::new(fake.destination().clone(), draft(title, parent), at(0));
    if step != "recorded" {
        request.attempt(at(0)).unwrap();
    }
    if matches!(step, "sent" | "created" | "linked") {
        let reference = board.add(title, "Steps to reproduce", at(0));
        if matches!(step, "created" | "linked") {
            request
                .created(Created::new(reference.clone(), None))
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
        stopped_at(state.path(), "Fix", Some(PARENT), step, &board);
        let fake = Fake::new(&board);
        // After a stop before sending, only the settled attempt may send again.
        let outcome = service::create(
            &mut open(state.path()),
            &fake,
            draft("Fix", Some(PARENT)),
            &|| at(0) + SETTLE,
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
    let error = service::create(
        &mut open(state.path()),
        &fake,
        draft("Fix", Some(PARENT)),
        &|| at(0),
    )
    .unwrap_err();
    assert!(matches!(error, CreateError::Link { .. }), "{error}");
    assert!(error.to_string().contains(&format!("github:{SCOPE}:1")));
    let outcome = service::create(
        &mut open(state.path()),
        &fake,
        draft("Fix", Some(PARENT)),
        &|| at(1),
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
            service::create(
                &mut Store::open(&state).unwrap(),
                &Fake::new(&board),
                draft("Fix", None),
                &|| at(0),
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
    board.add("Fix", "Steps to reproduce", at(0));
    let chosen = board.add("Fix", "Steps to reproduce", at(0));
    let fake = Fake::new(&board);
    let error = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(1)
    })
    .unwrap_err();
    let CreateError::Unresolved {
        request: id,
        reason: Unresolved::Ambiguous { candidates },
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
    let outcome = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(2)
    })
    .unwrap();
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
        service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| at(
            1
        )),
        Err(CreateError::Unresolved { .. })
    ));
    service::resolve(&mut open(state.path()), request.id(), Resolution::Absent).unwrap();
    let outcome = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(1)
    })
    .unwrap();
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
    let other = Draft::new(
        Title::parse("Fix").unwrap(),
        "Steps to reproduce",
        [],
        Some(Reference::parse("github:github.com/paper/widget:5", None).unwrap()),
    )
    .unwrap();
    service::create(&mut open(state.path()), &fake, other, &|| at(0)).unwrap();
    let request = stopped_at(state.path(), "Fix", None, "attempted", &board);
    let error = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(1)
    })
    .unwrap_err();
    assert!(
        matches!(
            error,
            CreateError::Unresolved {
                reason: Unresolved::Settling { .. },
                ..
            }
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
fn an_item_from_the_attempt_that_differs_is_returned_for_inspection_and_never_sent_again() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    stopped_at(state.path(), "Fix", None, "attempted", &board);
    // The attempt's issue was edited before the retry, or another caller's differs.
    board.add("fix", "Steps to reproduce, edited", at(1));
    let fake = Fake::new(&board);
    let error = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0) + SETTLE
    })
    .unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::Unresolved {
                reason: Unresolved::Ambiguous { candidates },
                ..
            } if candidates.len() == 1
        ),
        "{error}"
    );
    assert_eq!(board.creates.load(Ordering::SeqCst), 0);
    assert_eq!(board.remote_count(), 1);
}

#[test]
fn only_items_created_in_the_attempts_window_are_evidence() {
    let state = tempfile::tempdir().unwrap();
    let board = Arc::new(Board::default());
    stopped_at(state.path(), "Fix", None, "attempted", &board);
    // Identical items filed by someone well before and well after the attempt.
    board.add(
        "Fix",
        "Steps to reproduce",
        at(0) - SKEW - TimeDelta::minutes(1),
    );
    board.add(
        "Fix",
        "Steps to reproduce",
        at(0) + SETTLE + SKEW + TimeDelta::minutes(1),
    );
    let fake = Fake::new(&board);
    let outcome = service::create(&mut open(state.path()), &fake, draft("Fix", None), &|| {
        at(0) + SETTLE
    })
    .unwrap();
    assert_eq!(outcome.source, Source::Created);
    assert_eq!(board.creates.load(Ordering::SeqCst), 1);
}

#[test]
fn windows_line_endings_do_not_change_a_requests_identity() {
    let crlf = Draft::new(Title::parse("Fix").unwrap(), "Line one\r\nLine two", [], None).unwrap();
    let lf = Draft::new(Title::parse("Fix").unwrap(), "Line one\nLine two", [], None).unwrap();
    let destination = Fake::new(&Arc::new(Board::default())).destination().clone();
    assert_eq!(
        tj_listener::domain::item::RequestId::of(&destination, &crlf),
        tj_listener::domain::item::RequestId::of(&destination, &lf)
    );
    assert_eq!(crlf.description(), "Line one\nLine two");
}
