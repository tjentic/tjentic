//! The Azure Boards adapter against a fake Azure DevOps server that keeps its work items in memory.

use std::{
    cell::Cell,
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use serde_json::{Value, json};
use tempfile::TempDir;
use tj_listener::{
    azure::{Boards, Credential, Field, Settings},
    domain::{
        item::{
            Draft, FieldName, Progress, Title,
            ports::{CheckError, SendError, Tracker},
            service::{self, CreateError, Outcome, SETTLE, SKEW, Source, Unresolved},
        },
        tracker::Reference,
    },
    sqlite::Store,
};

const PAT: &str = "fake-personal-access-token";
const PARENT: &str = "azure-devops:dev.azure.com/contoso:99";
const ITEM: &str = "azure-devops:dev.azure.com/contoso:100";
const CREATE_PATH: &str = "/contoso/Web%20App/_apis/wit/workitems/$Task?api-version=7.1";
const WIQL_PATH: &str = "/contoso/Web%20App/_apis/wit/wiql?api-version=7.1&timePrecision=true";

/// What the fake does with the next request of one kind, instead of applying it.
enum Plan {
    /// Reply with this status and body, changing nothing.
    Reply(u16, &'static str),
    /// Create the item, then close the connection without replying.
    CreateThenDrop,
}

struct Work {
    id: u64,
    fields: serde_json::Map<String, Value>,
    rev: u64,
    parent: Option<u64>,
}

impl Work {
    fn title(&self) -> &str {
        self.fields["System.Title"].as_str().unwrap()
    }
}

#[derive(Clone)]
struct Seen {
    method: String,
    target: String,
    authorization: Option<String>,
    body: String,
}

type Op = (String, String, Value);

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("the body is JSON")
    }

    /// `(op, path, value)` of each JSON Patch operation.
    fn ops(&self) -> Vec<Op> {
        self.json()
            .as_array()
            .expect("a JSON Patch")
            .iter()
            .map(|op| {
                (
                    op["op"].as_str().unwrap().to_owned(),
                    op["path"].as_str().unwrap().to_owned(),
                    op["value"].clone(),
                )
            })
            .collect()
    }
}

#[derive(Default)]
struct State {
    items: Vec<Work>,
    /// Work items that existed before the test, such as parents.
    existing: Vec<u64>,
    seen: Vec<Seen>,
    creates: VecDeque<Plan>,
    patches: VecDeque<Plan>,
}

struct Fake {
    port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the fake server");
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, stop) = (Arc::clone(&state), Arc::clone(&stop));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Ok(stream) = stream {
                        serve(&stream, &state, port);
                    }
                }
            })
        };
        Self {
            port,
            state,
            stop,
            thread: Some(thread),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn requests(&self) -> Vec<Seen> {
        self.state().seen.clone()
    }

    fn count(&self, method: &str, target_prefix: &str) -> usize {
        self.requests()
            .iter()
            .filter(|seen| seen.method == method && seen.target.starts_with(target_prefix))
            .count()
    }

    fn creates(&self) -> usize {
        self.count("POST", "/contoso/Web%20App/_apis/wit/workitems/")
    }

    fn patches(&self) -> usize {
        self.count("PATCH", "/contoso/_apis/wit/workitems/")
    }

    fn items(&self) -> usize {
        self.state().items.len()
    }

    /// A work item that already exists, such as a parent.
    fn existing(&self, id: u64) {
        self.state().existing.push(id);
    }

    fn plan_create(&self, plan: Plan) {
        self.state().creates.push_back(plan);
    }

    fn plan_patch(&self, plan: Plan) {
        self.state().patches.push_back(plan);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so it sees the flag.
        drop(TcpStream::connect(("127.0.0.1", self.port)));
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the fake server stopped cleanly");
        }
    }
}

fn read_request(stream: &TcpStream) -> Option<Seen> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let (mut length, mut authorization) = (0, None);
    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok()?,
            "authorization" => authorization = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Seen {
        method,
        target,
        authorization,
        body: String::from_utf8(body).ok()?,
    })
}

fn reply(mut stream: &TcpStream, status: u16, body: &str) {
    let content_type = if body.starts_with('<') {
        "text/html"
    } else {
        "application/json"
    };
    let text = format!(
        "HTTP/1.1 {status} Fake\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The client may already have given up; nothing more to do then.
    drop(stream.write_all(text.as_bytes()));
    drop(stream.flush());
}

fn json_reply(stream: &TcpStream, status: u16, body: &Value) {
    reply(stream, status, &body.to_string());
}

fn work_json(work: &Work, port: u16) -> Value {
    let mut value = json!({
        "id": work.id,
        "rev": work.rev,
        "fields": work.fields,
        "_links": { "html": { "href": format!("http://127.0.0.1:{port}/contoso/Web%20App/_workitems/edit/{}", work.id) } },
    });
    if let Some(parent) = work.parent {
        value["relations"] = json!([{
            "rel": "System.LinkTypes.Hierarchy-Reverse",
            "url": format!("http://127.0.0.1:{port}/contoso/_apis/wit/workItems/{parent}"),
        }]);
    }
    value
}

/// The text of the WIQL string literal after `marker`, with doubled quotes undone.
fn literal(query: &str, marker: &str) -> String {
    let start = query.find(marker).expect("the query has the clause") + marker.len();
    let mut out = String::new();
    let mut chars = query[start..].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' && chars.next_if_eq(&'\'').is_none() {
            break;
        }
        out.push(c);
    }
    out
}

fn serve(stream: &TcpStream, state: &Mutex<State>, port: u16) {
    let Some(seen) = read_request(stream) else {
        return;
    };
    let mut state = state.lock().unwrap();
    state.seen.push(seen.clone());
    let path = seen.target.split('?').next().unwrap().to_owned();
    let tail = path.strip_prefix("/contoso").unwrap_or("").to_owned();
    let segments: Vec<&str> = tail.split('/').filter(|s| !s.is_empty()).collect();
    match (seen.method.as_str(), segments.as_slice()) {
        ("POST", [_, "_apis", "wit", "workitems", _]) => {
            let plan = state.creates.pop_front();
            if let Some(Plan::Reply(status, body)) = plan {
                return reply(stream, status, body);
            }
            let fields: serde_json::Map<String, Value> = seen
                .ops()
                .into_iter()
                .filter_map(|(_, path, value)| {
                    path.strip_prefix("/fields/")
                        .map(|name| (name.to_owned(), value))
                })
                .collect();
            let id = 100 + state.items.len() as u64;
            let work = Work {
                id,
                fields,
                rev: 1,
                parent: None,
            };
            let made = work_json(&work, port);
            state.items.push(work);
            if !matches!(plan, Some(Plan::CreateThenDrop)) {
                json_reply(stream, 200, &made);
            }
        }
        ("POST", [_, "_apis", "wit", "wiql"]) => {
            let query = seen.json()["query"].as_str().unwrap().to_owned();
            let title = literal(&query, "[System.Title] = '");
            let found: Vec<Value> = state
                .items
                .iter()
                // WIQL compares text without regard to letter case.
                .filter(|work| work.title().eq_ignore_ascii_case(&title))
                .map(|work| json!({ "id": work.id }))
                .collect();
            json_reply(stream, 200, &json!({ "workItems": found }));
        }
        ("GET", ["_apis", "wit", "workitems"]) => {
            let ids = seen
                .target
                .split(['?', '&'])
                .find_map(|part| part.strip_prefix("ids="))
                .unwrap_or("");
            // As with errorPolicy=omit, a missing work item is a null entry.
            let value: Vec<Value> = ids
                .split(',')
                .filter_map(|id| id.parse::<u64>().ok())
                .map(|id| {
                    state
                        .items
                        .iter()
                        .find(|work| work.id == id)
                        .map_or(Value::Null, |work| work_json(work, port))
                })
                .collect();
            json_reply(
                stream,
                200,
                &json!({ "count": value.len(), "value": value }),
            );
        }
        ("GET", ["_apis", "wit", "workitems", id]) => {
            match state.items.iter().find(|work| work.id.to_string() == *id) {
                Some(work) => json_reply(stream, 200, &work_json(work, port)),
                None if state.existing.iter().any(|known| known.to_string() == *id) => {
                    json_reply(
                        stream,
                        200,
                        &json!({ "id": id.parse::<u64>().unwrap(), "rev": 3 }),
                    );
                }
                None => json_reply(stream, 404, &json!({ "message": "no such work item" })),
            }
        }
        ("PATCH", ["_apis", "wit", "workitems", id]) => {
            if let Some(Plan::Reply(status, body)) = state.patches.pop_front() {
                return reply(stream, status, body);
            }
            let ops = seen.ops();
            let rev = ops[0].2.as_u64().unwrap();
            let parent: u64 = ops[1].2["url"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let Some(work) = state
                .items
                .iter_mut()
                .find(|work| work.id.to_string() == *id)
            else {
                return json_reply(stream, 404, &json!({ "message": "no such work item" }));
            };
            if work.rev != rev {
                return json_reply(stream, 412, &json!({ "message": "the work item changed" }));
            }
            work.parent = Some(parent);
            work.rev += 1;
            json_reply(stream, 200, &work_json(work, port));
        }
        _ => json_reply(stream, 404, &json!({ "message": "unknown route" })),
    }
}

struct Harness {
    fake: Fake,
    boards: Boards,
    store: Store,
    now: Cell<DateTime<Utc>>,
    _state: TempDir,
}

fn draft(fields: &[(&str, &str)], parent: Option<&str>) -> Draft {
    Draft::new(
        Title::parse("Rotate the signing key").unwrap(),
        "line one\nline <two>",
        fields
            .iter()
            .map(|(name, value)| (FieldName::parse(name).unwrap(), (*value).to_owned())),
        parent.map(|text| Reference::parse(text, None).unwrap()),
    )
    .unwrap()
}

fn good(parent: Option<&str>) -> Draft {
    draft(&[("attribution", "TechOps")], parent)
}

impl Harness {
    fn new() -> Self {
        let fake = Fake::start();
        let boards = Boards::new(
            Settings {
                organization: "contoso".to_owned(),
                project: "Web App".to_owned(),
                work_item_type: "Task".to_owned(),
                area_path: Some("Web App\\Ops".to_owned()),
                url: Some(format!("http://127.0.0.1:{}/contoso", fake.port)),
                fields: vec![Field {
                    name: FieldName::parse("attribution").unwrap(),
                    path: "Custom.Attribution".to_owned(),
                    values: vec!["TechOps".to_owned(), "Platform".to_owned()],
                }],
            },
            Credential::Pat(PAT.to_owned()),
        )
        .unwrap();
        let state = tempfile::tempdir().unwrap();
        let store = Store::open(state.path()).unwrap();
        Self {
            fake,
            boards,
            store,
            now: Cell::new(Utc.with_ymd_and_hms(2030, 1, 1, 12, 0, 0).unwrap()),
            _state: state,
        }
    }

    fn create(&mut self, draft: Draft) -> Result<Outcome, CreateError> {
        let now = &self.now;
        service::create(&mut self.store, &self.boards, draft, &|| now.get())
    }
}

fn item(outcome: &Outcome) -> (String, Option<String>) {
    let item = outcome.request.progress().item().expect("a recorded item");
    (item.reference().to_string(), item.url().map(str::to_owned))
}

/// Every request carries a Basic credential and none names the tool that sent it.
fn assert_clean(fake: &Fake) {
    let expected = format!("Basic {}", STANDARD.encode(format!(":{PAT}")));
    for seen in fake.requests() {
        assert_eq!(
            seen.authorization.as_deref(),
            Some(expected.as_str()),
            "{}",
            seen.target
        );
        let lower = seen.body.to_lowercase();
        assert!(
            !lower.contains("tj"),
            "tool identity in {}: {}",
            seen.target,
            seen.body
        );
        assert!(!seen.body.contains(PAT));
    }
}

#[test]
fn creates_once_and_a_repeat_returns_the_recorded_item() {
    let mut h = Harness::new();
    let first = h.create(good(None)).unwrap();
    assert_eq!(first.source, Source::Created);
    assert_eq!(
        item(&first),
        (
            ITEM.to_owned(),
            Some(format!(
                "http://127.0.0.1:{}/contoso/Web%20App/_workitems/edit/100",
                h.fake.port
            ))
        )
    );
    assert!(matches!(
        first.request.progress(),
        Progress::Complete { .. }
    ));

    let sent = h.fake.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].method.as_str(), sent[0].target.as_str()),
        ("POST", CREATE_PATH)
    );
    let add = |path: &str, value: &str| {
        (
            "add".to_owned(),
            path.to_owned(),
            Value::String(value.to_owned()),
        )
    };
    assert_eq!(
        sent[0].ops(),
        [
            add("/fields/System.Title", "Rotate the signing key"),
            add("/fields/System.Description", "line one<br>line &lt;two&gt;"),
            add("/fields/System.AreaPath", "Web App\\Ops"),
            add("/fields/Custom.Attribution", "TechOps"),
        ]
    );

    let again = h.create(good(None)).unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!(item(&again), item(&first));
    assert_eq!(h.fake.creates(), 1);
    assert_eq!(h.fake.items(), 1);
    assert_clean(&h.fake);
}

#[test]
fn a_missing_required_field_is_refused_before_any_request() {
    let mut h = Harness::new();
    for fields in [&[][..], &[("attribution", "Marketing")]] {
        let error = h.create(draft(fields, None)).unwrap_err();
        let CreateError::Check(CheckError::Missing { usage, .. }) = error else {
            panic!("expected a missing field, got {error}");
        };
        assert_eq!(usage, ["--field attribution=<TechOps|Platform>"]);
    }
    assert!(matches!(
        h.create(draft(&[("attribution", "TechOps"), ("area", "x")], None)),
        Err(CreateError::Check(CheckError::Undeclared { .. }))
    ));
    assert!(h.fake.requests().is_empty());
}

#[test]
fn a_rejected_credential_creates_nothing_and_a_retry_succeeds() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::Reply(
        401,
        r#"{"message":"TF400813: not authorized"}"#,
    ));
    h.fake
        .plan_create(Plan::Reply(203, "<html>Sign in to your account</html>"));
    for _ in 0..2 {
        let error = h.create(good(None)).unwrap_err();
        let CreateError::NotCreated {
            source: SendError::Denied { message, .. },
            ..
        } = error
        else {
            panic!("expected a denied write, got {error}");
        };
        assert!(
            message.contains("401") || message.contains("sign-in"),
            "{message}"
        );
        assert_eq!(h.fake.items(), 0);
    }
    let created = h.create(good(None)).unwrap();
    assert_eq!(created.source, Source::Created);
    assert_eq!((h.fake.creates(), h.fake.items()), (3, 1));
    assert_clean(&h.fake);
}

#[test]
fn a_rule_error_is_refused_with_the_trackers_words() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::Reply(
        400,
        r#"{"message":"TF401320: Rule Error for field Custom.Attribution. Error code: Required, InvalidEmpty."}"#,
    ));
    let error = h.create(good(None)).unwrap_err();
    let CreateError::NotCreated {
        source: SendError::Refused { message, .. },
        ..
    } = error
    else {
        panic!("expected a refusal, got {error}");
    };
    assert!(
        message.contains("TF401320") && message.contains("Custom.Attribution"),
        "{message}"
    );
    assert_eq!(h.fake.items(), 0);
    // Nothing was created, so the same request is tried again.
    assert_eq!(h.create(good(None)).unwrap().source, Source::Created);
    assert_eq!(h.fake.items(), 1);
}

#[test]
fn a_lost_reply_is_reconciled_through_the_trackers_records() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::CreateThenDrop);
    let outcome = h.create(good(None)).unwrap();
    assert_eq!(outcome.source, Source::Recovered);
    assert_eq!(item(&outcome).0, ITEM);
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 1));

    let seen = h.fake.requests();
    let wiql = seen
        .iter()
        .find(|seen| seen.method == "POST" && seen.target == WIQL_PATH)
        .expect("a WIQL search");
    let from = (h.now.get() - SKEW).format("%Y-%m-%dT%H:%M:%SZ");
    let until = (h.now.get() + SETTLE + SKEW).format("%Y-%m-%dT%H:%M:%SZ");
    assert_eq!(
        wiql.json()["query"],
        format!(
            "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
             AND [System.WorkItemType] = 'Task' AND [System.Title] = 'Rotate the signing key' \
             AND [System.CreatedDate] >= '{from}' AND [System.CreatedDate] <= '{until}' \
             AND [System.CreatedBy] = @Me"
        )
    );
    assert!(seen.iter().any(|seen| seen.method == "GET"
        && seen.target
            == "/contoso/_apis/wit/workitems?ids=100&$expand=relations&errorPolicy=omit&api-version=7.1"));

    let again = h.create(good(None)).unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 1));
    assert_clean(&h.fake);
}

#[test]
fn a_server_error_stays_unresolved_until_the_attempt_can_no_longer_create() {
    let mut h = Harness::new();
    h.fake
        .plan_create(Plan::Reply(500, r#"{"message":"something broke"}"#));
    let started = h.now.get();
    let error = h.create(good(None)).unwrap_err();
    let CreateError::Unresolved {
        reason: Unresolved::Settling { retry_after, .. },
        ..
    } = error
    else {
        panic!("expected a settling attempt, got {error}");
    };
    assert_eq!(retry_after, started + SETTLE);
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 0));

    h.now.set(started + SETTLE - TimeDelta::seconds(1));
    assert!(matches!(
        h.create(good(None)),
        Err(CreateError::Unresolved { .. })
    ));
    assert_eq!(h.fake.creates(), 1);

    h.now.set(started + SETTLE);
    let outcome = h.create(good(None)).unwrap();
    assert_eq!(outcome.source, Source::Created);
    assert_eq!((h.fake.creates(), h.fake.items()), (2, 1));
    assert_clean(&h.fake);
}

#[test]
fn a_failed_parent_link_is_retried_without_creating_again() {
    let mut h = Harness::new();
    h.fake.existing(99);
    h.fake
        .plan_patch(Plan::Reply(500, r#"{"message":"try later"}"#));
    let error = h.create(good(Some(PARENT))).unwrap_err();
    assert!(matches!(error, CreateError::Link { .. }), "{error}");
    assert_eq!(
        (h.fake.creates(), h.fake.items(), h.fake.patches()),
        (1, 1, 1)
    );

    let outcome = h.create(good(Some(PARENT))).unwrap();
    assert!(matches!(
        outcome.request.progress(),
        Progress::Complete { .. }
    ));
    assert_eq!(
        (h.fake.creates(), h.fake.items(), h.fake.patches()),
        (1, 1, 2)
    );
    assert_eq!(h.fake.state().items[0].parent, Some(99));

    let patch = h
        .fake
        .requests()
        .into_iter()
        .rfind(|seen| seen.method == "PATCH")
        .unwrap();
    assert_eq!(
        patch.target,
        "/contoso/_apis/wit/workitems/100?api-version=7.1"
    );
    let relation_url = format!(
        "http://127.0.0.1:{}/contoso/_apis/wit/workItems/99",
        h.fake.port
    );
    assert_eq!(
        patch.ops(),
        [
            ("test".to_owned(), "/rev".to_owned(), json!(1)),
            (
                "add".to_owned(),
                "/relations/-".to_owned(),
                json!({ "rel": "System.LinkTypes.Hierarchy-Reverse", "url": relation_url })
            ),
        ]
    );

    // The relation exists now: linking again sends no PATCH, and a different parent is refused.
    let child = Reference::parse(ITEM, None).unwrap();
    h.boards
        .link_parent(&child, &Reference::parse(PARENT, None).unwrap())
        .unwrap();
    assert_eq!(h.fake.patches(), 2);
    let error = h
        .boards
        .link_parent(
            &child,
            &Reference::parse("azure-devops:dev.azure.com/contoso:98", None).unwrap(),
        )
        .unwrap_err();
    assert!(error.message.contains("different parent"), "{error}");
    assert_eq!(h.fake.patches(), 2);

    // Repeating the whole request neither creates nor links.
    assert_eq!(
        h.create(good(Some(PARENT))).unwrap().source,
        Source::Recorded
    );
    assert_eq!((h.fake.creates(), h.fake.patches()), (1, 2));
    assert_clean(&h.fake);
}

#[test]
fn a_parent_outside_the_organization_is_refused_before_any_request() {
    let mut h = Harness::new();
    let error = h
        .create(good(Some("azure-devops:dev.azure.com/fabrikam:99")))
        .unwrap_err();
    assert!(
        matches!(error, CreateError::Check(CheckError::Parent { .. })),
        "{error}"
    );
    assert!(h.fake.requests().is_empty());
}

#[test]
fn a_missing_parent_is_refused_before_anything_is_created() {
    let mut h = Harness::new();
    let error = h
        .create(good(Some("azure-devops:dev.azure.com/contoso:98")))
        .unwrap_err();
    assert!(
        matches!(error, CreateError::Check(CheckError::Parent { .. })),
        "{error}"
    );
    assert_eq!(h.fake.creates(), 0);
    assert_clean(&h.fake);
}

#[test]
fn a_same_title_item_with_other_content_is_never_adopted_or_duplicated() {
    let mut h = Harness::new();
    // Another request's work item reached Azure but its reply was lost: same title, other
    // description and attribution.
    h.fake.state().items.push(Work {
        id: 100,
        fields: serde_json::from_value(json!({
            "System.Title": "rotate the signing key",
            "System.Description": "something else",
            "Custom.Attribution": "Platform",
        }))
        .unwrap(),
        rev: 1,
        parent: None,
    });
    h.fake
        .plan_create(Plan::Reply(502, r#"{"message":"bad gateway"}"#));
    let started = h.now.get();
    let error = h.create(good(None)).unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::Unresolved {
                reason: Unresolved::Ambiguous { .. },
                ..
            }
        ),
        "{error}"
    );
    // Even after the attempt settles, nothing is sent while that item may be this request's.
    h.now.set(started + SETTLE);
    assert!(matches!(
        h.create(good(None)),
        Err(CreateError::Unresolved {
            reason: Unresolved::Ambiguous { .. },
            ..
        })
    ));
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 1));
}

#[test]
fn a_recovered_item_must_match_the_description_and_fields_as_stored() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::CreateThenDrop);
    let outcome = h.create(good(None)).unwrap();
    // The fake stores the HTML description and the field, as Azure does.
    assert_eq!(outcome.source, Source::Recovered);
    let state = h.fake.state();
    assert_eq!(
        state.items[0].fields["System.Description"],
        "line one<br>line &lt;two&gt;"
    );
    assert_eq!(state.items[0].fields["Custom.Attribution"], "TechOps");
}
