use std::cell::Cell;
use tj_listener::processes::Table;

use chrono::{DateTime, TimeDelta, Utc};
use tj_listener::{
    domain::{
        item::{
            Created, Destination, Draft, Progress, Title,
            ports::{CheckError, FindError, LinkError, MarkedError, SendError, Tracker},
            service::{self, CreateError, Resolution, Source, Unresolved},
        },
        tracker::{Reference, Selection},
    },
    sqlite::Store,
};

/// The tracker received the first POST, but its reply never arrived. Its search results
/// may include someone else's item or omit the one it just created.
struct LostReply {
    destination: Destination,
    posts: Cell<usize>,
    candidates: Vec<Created>,
}

impl LostReply {
    fn new(candidates: Vec<Created>) -> Self {
        Self {
            destination: Destination::new(Selection::new("board", "department").unwrap(), ""),
            posts: Cell::new(0),
            candidates,
        }
    }
}

impl Tracker for LostReply {
    fn destination(&self) -> &Destination {
        &self.destination
    }

    fn check(&self, _: &Draft) -> Result<(), CheckError> {
        Ok(())
    }

    fn create(&self, _: &Draft) -> Result<Created, SendError> {
        let posts = self.posts.get();
        self.posts.set(posts + 1);
        if posts == 0 {
            Err(SendError::Unknown {
                tracker: "board",
                source: "connection closed after POST".into(),
            })
        } else {
            Ok(item("second-post"))
        }
    }

    fn find(&self, _: &Draft, _: DateTime<Utc>) -> Result<Vec<Created>, FindError> {
        Ok(self.candidates.clone())
    }

    fn open_marked(&self, _: &str) -> Result<Vec<Created>, MarkedError> {
        Ok(Vec::new())
    }

    fn link_parent(&self, _: &Reference, _: &Reference) -> Result<(), LinkError> {
        unreachable!("these items have no parent")
    }
}

fn item(id: &str) -> Created {
    Created::new(Reference::new("board", "department", id).unwrap(), None)
}

fn draft() -> Draft {
    Draft::new(Title::parse("Repair cable").unwrap(), "", [], None).unwrap()
}

#[test]
fn a_single_identical_issue_remains_a_candidate_until_the_actual_item_is_identified() {
    let state = tempfile::tempdir().unwrap();
    let other = item("another-persons-issue");
    let actual = item("our-issue");
    let tracker = LostReply::new(vec![other.clone()]);
    let mut store = Store::open(state.path(), &Table).unwrap();
    let error = service::create(&mut store, &tracker, draft(), None, Utc::now).unwrap_err();
    let CreateError::Unresolved {
        request,
        unresolved: Unresolved { candidates, .. },
    } = error
    else {
        panic!("expected a request to inspect the tracker, got {error}");
    };
    assert_eq!(candidates, [other]);
    drop(store);

    let mut store = Store::open(state.path(), &Table).unwrap();
    let pending = store.open_requests().unwrap();
    assert_eq!(pending.len(), 1);
    assert!(matches!(pending[0].progress(), Progress::Attempted { .. }));
    service::resolve(&mut store, request, Resolution::Created(actual.clone())).unwrap();
    let outcome = service::create(&mut store, &tracker, draft(), None, Utc::now).unwrap();
    assert_eq!(outcome.source, Source::Recorded);
    assert_eq!(outcome.request.progress().item(), Some(&actual));
    assert_eq!(tracker.posts.get(), 1);
}

#[test]
fn an_absent_search_result_never_authorizes_a_second_post_after_restart() {
    let state = tempfile::tempdir().unwrap();
    let tracker = LostReply::new(vec![]);
    let start = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
    let mut original = Store::open(state.path(), &Table).unwrap();
    assert!(service::create(&mut original, &tracker, draft(), None, || start).is_err());
    drop(original);

    let mut restarted = Store::open(state.path(), &Table).unwrap();
    let later = || start + TimeDelta::days(30);
    let error = service::create(&mut restarted, &tracker, draft(), None, later).unwrap_err();
    let CreateError::Unresolved {
        request,
        unresolved: Unresolved { candidates, .. },
    } = error
    else {
        panic!("expected the first POST to remain unresolved, got {error}");
    };
    assert_eq!(candidates, Vec::new());
    assert_eq!(tracker.posts.get(), 1);

    service::resolve(&mut restarted, request, Resolution::Absent).unwrap();
    let outcome = service::create(&mut restarted, &tracker, draft(), None, later).unwrap();
    assert_eq!(outcome.source, Source::Created);
    assert_eq!(tracker.posts.get(), 2);
}
