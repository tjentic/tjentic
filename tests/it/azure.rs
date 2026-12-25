//! The Azure Boards adapter against a fake Azure DevOps server that keeps its work items in memory.

use std::{
    cell::Cell,
    collections::{BTreeMap, VecDeque},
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
use diesel::{Connection, RunQueryDsl, dsl, sql_types::BigInt, sqlite::SqliteConnection};
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tj::{
    azure::{Boards, Credential, Field, Place, Settings, servers::Server},
    domain::{
        item::{
            FieldName, Item, Kind, Placement, PriorityPlace, Progress,
            description::{Description, Details},
            ports::{CheckError, NotCreated, Tracker},
            service::{
                self, CreateError, FinishError, Outcome, Resolution, SKEW, Source, Unresolved,
            },
        },
        tracker::Reference,
    },
    sqlite::Store,
};

const PAT: &str = "fake-personal-access-token";
const CREATE_PATH: &str = "/contoso/Web%20App/_apis/wit/workitems/$Task?api-version=7.1";
const WIQL_PATH: &str = "/contoso/Web%20App/_apis/wit/wiql?api-version=7.1&timePrecision=true";

/// What the fake does with the next request of one kind, instead of applying it.
enum Plan {
    /// Reply with this status and body, changing nothing.
    Reply(u16, &'static str),
    /// Create the item, then close the connection without replying.
    CreateThenDrop,
    /// Redirect to this path, changing nothing.
    Redirect(&'static str),
}

struct Work {
    id: u64,
    /// The work item's fields, by their reference names.
    fields: Map<String, Value>,
    state: &'static str,
    rev: u64,
    parent: Option<u64>,
}

impl Work {
    /// A field that holds text, empty when the item has none.
    fn text(&self, field: &str) -> &str {
        self.fields.get(field).and_then(Value::as_str).unwrap_or("")
    }

    /// Set each field the JSON Patch `ops` adds or replaces. As in Azure DevOps, an `add` to
    /// `System.Tags` adds its tags to those the item has, and only `replace` removes any.
    fn apply(&mut self, ops: Vec<Op>) {
        for (op, path, value) in ops {
            let Some(field) = path.strip_prefix("/fields/") else {
                continue;
            };
            let value = if op == "add" && field == "System.Tags" {
                let mut tags: Vec<String> = self
                    .text(field)
                    .split(';')
                    .map(str::trim)
                    .filter(|tag| !tag.is_empty())
                    .map(str::to_owned)
                    .collect();
                for tag in value.as_str().unwrap().split(';').map(str::trim) {
                    if !tag.is_empty() && !tags.iter().any(|had| had.eq_ignore_ascii_case(tag)) {
                        tags.push(tag.to_owned());
                    }
                }
                tags.join("; ").into()
            } else {
                value
            };
            self.fields.insert(field.to_owned(), value);
        }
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
    /// The end of the next path to answer without its list.
    unlisted: Option<&'static str>,
    /// Someone else changes the next work item read, just after it is read.
    meddle: bool,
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
    let mut fields = work.fields.clone();
    fields.insert("System.State".to_owned(), work.state.into());
    fields
        .entry("System.TeamProject")
        .or_insert_with(|| "Web App".into());
    let mut value = json!({
        "id": work.id,
        "rev": work.rev,
        "fields": fields,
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
    if state.unlisted.is_some_and(|end| path.ends_with(end)) {
        state.unlisted = None;
        return reply(stream, 200, r#"{ "count": 0 }"#);
    }
    let tail = path.strip_prefix("/contoso").unwrap_or("").to_owned();
    let segments: Vec<&str> = tail.split('/').filter(|s| !s.is_empty()).collect();
    match (seen.method.as_str(), segments.as_slice()) {
        ("POST", [_, "_apis", "wit", "workitems", work_item_type]) => {
            let plan = state.creates.pop_front();
            if let Some(Plan::Reply(status, body)) = plan {
                return reply(stream, status, body);
            }
            if let Some(Plan::Redirect(path)) = plan {
                let text = format!(
                    "HTTP/1.1 307 Fake\r\nLocation: {path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                drop((&*stream).write_all(text.as_bytes()));
                return;
            }
            let id = 100 + state.items.len() as u64;
            let mut work = Work {
                id,
                fields: Map::new(),
                state: "New",
                rev: 1,
                parent: None,
            };
            work.apply(seen.ops());
            let work_item_type = work_item_type.trim_start_matches('$');
            work.fields
                .insert("System.WorkItemType".to_owned(), work_item_type.into());
            let made = work_json(&work, port);
            state.items.push(work);
            if !matches!(plan, Some(Plan::CreateThenDrop)) {
                json_reply(stream, 200, &made);
            }
        }
        ("GET", [_, "_apis", "wit", "workitemtypes", _, "states"]) => json_reply(
            stream,
            200,
            &json!({ "count": 3, "value": [
                { "name": "New", "category": "Proposed" },
                { "name": "Shipped", "category": "Completed" },
                { "name": "Cut", "category": "Removed" },
            ] }),
        ),
        ("POST", [_, "_apis", "wit", "wiql"])
            if seen.json()["query"]
                .as_str()
                .unwrap()
                .contains("CONTAINS WORDS") =>
        {
            let query = seen.json()["query"].as_str().unwrap().to_owned();
            let word = literal(&query, "[System.Description] CONTAINS WORDS '");
            let closed = query
                .split_once("NOT IN (")
                .map_or_default(|(_, rest)| rest.split(')').next().unwrap().to_owned());
            let found: Vec<Value> = state
                .items
                .iter()
                .filter(|work| {
                    work.text("System.Description")
                        .split_whitespace()
                        .any(|part| part == word)
                })
                .filter(|work| !closed.contains(&format!("'{}'", work.state)))
                .map(|work| json!({ "id": work.id }))
                .collect();
            json_reply(stream, 200, &json!({ "workItems": found }));
        }
        ("POST", [_, "_apis", "wit", "wiql"])
            if !seen.json()["query"]
                .as_str()
                .unwrap()
                .contains("[System.Title]") =>
        {
            let query = seen.json()["query"].as_str().unwrap().to_owned();
            let closed = !query.contains("NOT IN (");
            let found: Vec<Value> = state
                .items
                .iter()
                .filter(|work| query.contains(&format!("'{}'", work.state)) == closed)
                .map(|work| json!({ "id": work.id }))
                .collect();
            json_reply(stream, 200, &json!({ "workItems": found }));
        }
        ("POST", [_, "_apis", "wit", "wiql"]) => {
            let query = seen.json()["query"].as_str().unwrap().to_owned();
            let title = literal(&query, "[System.Title] = '");
            let found: Vec<Value> = state
                .items
                .iter()
                .filter(|work| work.text("System.Title") == title)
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
            let value: Vec<Value> = ids
                .split(',')
                .filter_map(|id| id.parse::<u64>().ok())
                .filter_map(|id| state.items.iter().find(|work| work.id == id))
                .map(|work| work_json(work, port))
                .collect();
            json_reply(
                stream,
                200,
                &json!({ "count": value.len(), "value": value }),
            );
        }
        ("GET", ["_apis", "wit", "workitems", id]) => {
            let meddle = std::mem::take(&mut state.meddle);
            let existing = state.existing.iter().any(|known| known.to_string() == *id);
            match state
                .items
                .iter_mut()
                .find(|work| work.id.to_string() == *id)
            {
                Some(work) => {
                    json_reply(stream, 200, &work_json(work, port));
                    if meddle {
                        work.rev += 1;
                    }
                }
                None if existing => {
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
            let mut ops = seen.ops();
            let tested = (ops[0].1 == "/rev").then(|| ops.remove(0).2.as_u64().unwrap());
            let Some(work) = state
                .items
                .iter_mut()
                .find(|work| work.id.to_string() == *id)
            else {
                return json_reply(stream, 404, &json!({ "message": "no such work item" }));
            };
            if tested.is_some_and(|rev| rev != work.rev) {
                return json_reply(stream, 412, &json!({ "message": "the work item changed" }));
            }
            if ops[0].1 != "/relations/-" {
                work.apply(ops);
                work.rev += 1;
                return json_reply(stream, 200, &work_json(work, port));
            }
            let parent: u64 = ops[0].2["url"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .parse()
                .unwrap();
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

/// The work item every test creates.
fn key() -> Item {
    super::work("Rotate the signing key", Kind::Task)
}

fn placement(fields: &[(&str, &str)], parent: Option<&str>) -> Placement {
    Placement::new(
        fields
            .iter()
            .map(|(name, value)| (FieldName::parse(name).unwrap(), (*value).to_owned())),
        parent.map(|text| Reference::parse(text, None).unwrap()),
    )
    .unwrap()
}

/// A placement with every declared field.
fn good(parent: Option<&str>) -> Placement {
    placement(&[("attribution", "TechOps")], parent)
}

/// The work item type of each kind.
fn types() -> BTreeMap<Kind, String> {
    Kind::ALL
        .into_iter()
        .map(|kind| (kind, kind.as_str().to_owned()))
        .collect()
}

impl Harness {
    fn new() -> Self {
        let fake = Fake::start();
        let organization_url = format!("http://127.0.0.1:{}/contoso", fake.port);
        let boards = Boards::new(
            Settings::new(
                Place {
                    organization: "contoso".to_owned(),
                    project: "Web App".to_owned(),
                    area_path: Some("Web App\\Ops".to_owned()),
                    url: Some(organization_url.clone()),
                },
                types(),
                PriorityPlace::Field,
                vec![
                    Field::new(
                        FieldName::parse("attribution").unwrap(),
                        "Custom.Attribution".to_owned(),
                        vec!["TechOps".to_owned(), "Platform".to_owned()],
                    )
                    .unwrap(),
                ],
            )
            .unwrap(),
            Credential::Pat(PAT.to_owned()),
            || Ok(vec![Server::parse(&organization_url).unwrap()]),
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

    fn reference(&self, id: u64) -> String {
        format!(
            "azure-devops:http://127.0.0.1:{}/contoso:{id}",
            self.fake.port
        )
    }

    fn create(&mut self, placement: Placement) -> Result<Outcome, CreateError> {
        self.submit(key(), placement)
    }

    fn submit(&mut self, item: Item, placement: Placement) -> Result<Outcome, CreateError> {
        let now = &self.now;
        item.submit(
            &mut self.store,
            &self.boards,
            &super::parts(),
            placement,
            None,
            || now.get(),
        )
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
            h.reference(100),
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
    assert_eq!(sent.len(), 3, "the create, then the read back");
    assert_eq!(
        (sent[0].method.as_str(), sent[0].target.as_str()),
        ("POST", CREATE_PATH)
    );
    assert!(
        sent[1].target.starts_with(
            "/contoso/_apis/wit/workitems/100?fields=System.TeamProject,System.Title,"
        ),
        "{}",
        sent[1].target
    );
    assert_eq!(
        sent[2].target,
        "/contoso/Web%20App/_apis/wit/workitemtypes/Task/states?api-version=7.1"
    );
    let add = |path: &str, value: Value| ("add".to_owned(), path.to_owned(), value);
    assert_eq!(
        sent[0].ops(),
        [
            add("/fields/System.Title", "Rotate the signing key".into()),
            add(
                "/fields/System.Description",
                "## Problem\n\nline one\nline <two>\n\n## Done when\n\n- It works\n".into()
            ),
            add(
                "/multilineFieldsFormat/System.Description",
                "Markdown".into()
            ),
            add("/fields/Microsoft.VSTS.Common.Priority", 2.into()),
            add("/fields/System.Tags", "affects:review; needs:ci".into()),
            add("/fields/System.AreaPath", "Web App\\Ops".into()),
            add("/fields/Custom.Attribution", "TechOps".into()),
        ]
    );

    let again = h.create(good(None)).unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!(item(&again), item(&first));
    assert_eq!(h.fake.creates(), 1);
    assert_eq!(h.fake.items(), 1);
    assert_clean(&h.fake);
}

/// [`key`] with `marker` in its details.
fn marked(marker: &str) -> Item {
    let plain = key();
    Item::new(
        plain.title().clone(),
        plain.kind(),
        plain.priority(),
        plain.affects().clone(),
        plain.needs().clone(),
        Description::new(
            plain.description().problem().clone(),
            plain.description().done_when().clone(),
            None,
            Details::new(&format!("Found by a review.\n\nMarker: {marker}")),
        ),
    )
}

#[test]
fn an_open_item_is_found_by_its_marker_and_a_finished_one_is_not() {
    let mut h = Harness::new();
    h.submit(marked("tjreview0a1b"), good(None)).unwrap();
    h.create(good(None)).unwrap();

    let found = h.boards.open_marked("tjreview0a1b").unwrap();

    let found: Vec<String> = found
        .iter()
        .map(|item| item.reference().to_string())
        .collect();
    assert_eq!(found, [h.reference(100)]);
    let query = h
        .fake
        .requests()
        .into_iter()
        .rev()
        .find(|seen| seen.target.contains("/wiql"))
        .unwrap()
        .json()["query"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        query.contains("[System.State] NOT IN ('Cut', 'Shipped')"),
        "{query}"
    );
    h.fake.state().items[0].state = "Shipped";
    assert_eq!(h.boards.open_marked("tjreview0a1b").unwrap().len(), 0);
}

#[test]
fn every_open_item_is_listed_with_its_title_and_a_finished_one_is_not() {
    let mut h = Harness::new();
    h.create(good(None)).unwrap();
    h.submit(marked("tjreview0a1b"), good(None)).unwrap();
    let titles = |h: &Harness| -> Vec<(String, String)> {
        let listed = h.boards.open().unwrap().into_iter();
        listed
            .map(|listed| (listed.item.reference().to_string(), listed.title))
            .collect()
    };
    let title = || "Rotate the signing key".to_owned();

    assert_eq!(
        titles(&h),
        [(h.reference(100), title()), (h.reference(101), title())]
    );

    h.fake.state().items[0].state = "Shipped";
    assert_eq!(titles(&h), [(h.reference(101), title())]);

    let since = DateTime::parse_from_rfc3339("2026-12-11T09:30:00Z").unwrap();
    let closed = h.boards.closed_since(since.to_utc()).unwrap();
    let closed: Vec<String> = closed
        .iter()
        .map(|listed| listed.item.reference().to_string())
        .collect();
    assert_eq!(closed, [h.reference(100)]);
    let asked = h.fake.requests().into_iter().rev();
    let query = asked.filter(|seen| seen.target.contains("/wiql")).next();
    let query = query.unwrap().json()["query"].to_string();
    assert!(
        query.contains(
            "[System.State] IN ('Cut', 'Shipped'))) AND [System.ChangedDate] >= \
             '2026-12-11T09:30:00Z'"
        ),
        "{query}"
    );
}

#[test]
fn a_reply_without_its_list_is_not_read_as_no_matches() {
    let mut h = Harness::new();
    h.create(good(None)).unwrap();
    for reply in ["/states", "/wiql", "/workitems"] {
        h.fake.state().unlisted = Some(reply);
        let found = if reply == "/workitems" {
            h.boards
                .find(&key(), h.now.get())
                .map_err(|error| error.to_string())
        } else {
            h.boards
                .open_marked("tjreview0a1b")
                .map_err(|error| error.to_string())
        };
        assert!(
            found.is_err(),
            "the {reply} reply had no list, and the search gave {found:?}"
        );
    }
}

#[test]
fn a_missing_required_field_is_refused_before_any_request() {
    let mut h = Harness::new();
    for fields in [&[][..], &[("attribution", "Marketing")]] {
        let error = h.create(placement(fields, None)).unwrap_err();
        let CreateError::Check(CheckError::Missing { usage, .. }) = error else {
            panic!("expected a missing field, got {error}");
        };
        assert_eq!(usage, ["attribution=<TechOps|Platform>"]);
    }
    assert!(matches!(
        h.create(placement(
            &[("attribution", "TechOps"), ("area", "x")],
            None
        )),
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
            source: NotCreated::Denied { source, .. },
            ..
        } = error
        else {
            panic!("expected a denied write, got {error}");
        };
        let message = source.to_string();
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
        source: NotCreated::Refused { source, .. },
        ..
    } = error
    else {
        panic!("expected a refusal, got {error}");
    };
    let message = source.to_string();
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
fn a_lost_reply_reports_the_azure_item_for_explicit_resolution() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::CreateThenDrop);
    let error = h.create(good(None)).unwrap_err();
    let CreateError::Unresolved {
        request,
        unresolved: Unresolved { candidates, .. },
    } = error
    else {
        panic!("expected the Azure item as a candidate, got {error}");
    };
    let [candidate] = candidates.as_slice() else {
        panic!("expected one Azure item, got {candidates:?}");
    };
    assert_eq!(candidate.reference().to_string(), h.reference(100));
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 1));

    let seen = h.fake.requests();
    let wiql = seen
        .iter()
        .find(|seen| seen.method == "POST" && seen.target == WIQL_PATH)
        .expect("a WIQL search");
    let since = (h.now.get() - SKEW).format("%Y-%m-%dT%H:%M:%SZ");
    assert_eq!(
        wiql.json()["query"],
        format!(
            "SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project \
             AND [System.WorkItemType] IN ('Bug', 'Task', 'Feature') \
             AND [System.Title] = 'Rotate the signing key' \
             AND [System.CreatedDate] >= '{since}' AND [System.CreatedBy] = @Me"
        )
    );
    assert!(seen.iter().any(|seen| seen.method == "GET"
        && seen.target
            == "/contoso/_apis/wit/workitems?ids=100&fields=System.Title&api-version=7.1"));

    service::resolve(
        &mut h.store,
        request,
        Resolution::Created(candidate.clone()),
    )
    .unwrap();
    let again = h.create(good(None)).unwrap();
    assert_eq!(again.source, Source::Recorded);
    assert_eq!(item(&again).0, h.reference(100));
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 1));
    assert_clean(&h.fake);
}

#[test]
fn an_azure_accepted_operation_id_does_not_identify_a_created_work_item() {
    let mut h = Harness::new();
    h.fake.plan_create(Plan::Reply(202, r#"{"id":777}"#));
    for _ in 0..2 {
        assert!(matches!(
            h.create(good(None)),
            Err(CreateError::Unresolved { .. })
        ));
    }
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 0));
}

#[test]
fn an_azure_server_error_stays_unresolved_until_absence_is_confirmed() {
    let mut h = Harness::new();
    h.fake
        .plan_create(Plan::Reply(500, r#"{"message":"something broke"}"#));
    let started = h.now.get();
    let error = h.create(good(None)).unwrap_err();
    let CreateError::Unresolved {
        request,
        unresolved:
            Unresolved {
                attempted,
                candidates,
                ..
            },
    } = error
    else {
        panic!("expected an unresolved attempt, got {error}");
    };
    assert_eq!(attempted, started);
    assert_eq!(candidates, Vec::new());
    assert_eq!((h.fake.creates(), h.fake.items()), (1, 0));

    h.now.set(started + TimeDelta::days(7));
    assert!(matches!(
        h.create(good(None)),
        Err(CreateError::Unresolved { .. })
    ));
    assert_eq!(h.fake.creates(), 1);

    service::resolve(&mut h.store, request, Resolution::Absent).unwrap();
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
    let error = h.create(good(Some(&h.reference(99)))).unwrap_err();
    assert!(
        matches!(
            &error,
            CreateError::Finish { source, .. } if matches!(**source, FinishError::Link(_))
        ),
        "{error}"
    );
    assert_eq!(
        (h.fake.creates(), h.fake.items(), h.fake.patches()),
        (1, 1, 1)
    );

    let outcome = h.create(good(Some(&h.reference(99)))).unwrap();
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
    let child = Reference::parse(&h.reference(100), None).unwrap();
    h.boards
        .link_parent(&child, &Reference::parse(&h.reference(99), None).unwrap())
        .unwrap();
    assert_eq!(h.fake.patches(), 2);
    let error = h
        .boards
        .link_parent(&child, &Reference::parse(&h.reference(98), None).unwrap())
        .unwrap_err();
    assert!(
        error.source.to_string().contains("different parent"),
        "{error}"
    );
    assert_eq!(h.fake.patches(), 2);

    // Repeating the whole request neither creates nor links.
    assert_eq!(
        h.create(good(Some(&h.reference(99)))).unwrap().source,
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
fn a_missing_parent_is_refused_before_anything_is_recorded_or_created() {
    let mut h = Harness::new();
    let error = h.create(good(Some(&h.reference(98)))).unwrap_err();
    assert!(
        matches!(error, CreateError::Check(CheckError::Parent { .. })),
        "{error}"
    );
    assert_eq!(h.fake.creates(), 0);
    let seen = h.fake.requests();
    assert_eq!(seen.len(), 1, "only the parent was read");
    assert_eq!(
        seen[0].target,
        "/contoso/_apis/wit/workitems/98?fields=System.Id&api-version=7.1"
    );
    assert_clean(&h.fake);
}

#[test]
fn an_unreachable_parent_check_records_and_sends_nothing() {
    let mut h = Harness::new();
    let parent = h.reference(99);
    // The organization stops answering before the parent can be read.
    drop(std::mem::replace(&mut h.fake, Fake::start()));
    let error = h.create(good(Some(&parent))).unwrap_err();
    assert!(
        matches!(error, CreateError::Check(CheckError::Unconfirmed { .. })),
        "{error}"
    );
    assert_eq!(h.store.open_requests().unwrap().len(), 0);
}

#[test]
fn an_edit_replaces_tjs_tags_and_refuses_an_item_changed_meanwhile_or_in_another_project() {
    let mut h = Harness::new();
    h.create(good(None)).unwrap();
    let reference = Reference::parse(&h.reference(100), None).unwrap();
    let parts = super::parts();
    let set = |h: &Harness, field: &str, value: &str| {
        h.fake.state().items[0]
            .fields
            .insert(field.to_owned(), value.into());
    };
    set(&h, "System.Tags", "affects:ci; needs:review; broken; team");
    let rev = h.fake.state().items[0].rev;

    h.boards.edit(&reference, &key(), &parts, None).unwrap();

    // TJ's old tags go, the team's own stays, and the write was conditional on what was read.
    assert_eq!(
        h.fake.state().items[0].text("System.Tags"),
        "team; affects:review; needs:ci"
    );
    let patch = h
        .fake
        .requests()
        .into_iter()
        .rfind(|seen| seen.method == "PATCH")
        .unwrap();
    assert_eq!(
        patch.ops()[0],
        ("test".to_owned(), "/rev".to_owned(), json!(rev))
    );

    // Someone changes the item after TJ read what it composed the edit from, so the write is
    // refused and their change stays, whether before the edit's own read or after it.
    let read = h.boards.read(&reference).unwrap().revision;
    assert!(read.is_some());
    set(&h, "System.Title", "Theirs");
    h.fake.state().items[0].rev += 1;
    assert!(h.boards.edit(&reference, &key(), &parts, read).is_err());
    assert_eq!(h.fake.state().items[0].text("System.Title"), "Theirs");
    h.fake.state().meddle = true;
    assert!(h.boards.edit(&reference, &key(), &parts, None).is_err());
    assert_eq!(h.fake.state().items[0].text("System.Title"), "Theirs");

    // An ID that names a work item of another project in the organization is neither shown
    // nor edited.
    set(&h, "System.TeamProject", "Other");
    let patches = h.fake.patches();
    assert!(matches!(
        h.boards.read(&reference),
        Err(tj::domain::item::ports::ReadError::NotFound { .. })
    ));
    let error = h.boards.edit(&reference, &key(), &parts, None).unwrap_err();
    assert!(error.source.to_string().contains("`Other`"), "{error:?}");
    assert_eq!(h.fake.patches(), patches);
}

/// The repository's parts, which every work item names.
const PARTS: &str = "parts = [\"review\", \"ci\"]\n";

/// A tracker selection of the Azure Boards project at `url`.
fn selection(url: &str) -> String {
    format!(
        "[trackers.boards]\nprovider = \"azure-devops\"\norganization = \"contoso\"\n\
         project = \"Web App\"\nurl = \"{url}\"\ncreate = \"allow\"\n\n\
         [trackers.boards.types]\nBug = \"Bug\"\nTask = \"Task\"\nFeature = \"Feature\"\n"
    )
}

#[test]
fn an_azure_priority_of_4_reads_back_as_incomplete_and_an_unmapped_type_is_never_converted() {
    let mut h = Harness::new();
    h.create(good(None)).unwrap();
    let url = format!("http://127.0.0.1:{}/contoso", h.fake.port);
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&checkout)
            .status()
            .unwrap()
            .success()
    );
    std::fs::create_dir(checkout.join(".tjentic")).unwrap();
    std::fs::write(checkout.join(".tjentic/tracker.toml"), selection(&url)).unwrap();
    std::fs::write(checkout.join(".tjentic/config.toml"), PARTS).unwrap();
    let run = |args: &[&str]| {
        super::tj(root.path())
            .arg("item")
            .args(args)
            .current_dir(&checkout)
            .env("AZURE_DEVOPS_EXT_PAT", PAT)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let tj = |args: &[&str]| -> Value {
        let output = run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    tj(&["allow", &url]);

    let complete = tj(&["show", "100"]);
    assert_eq!(complete["complete"], true, "{complete}");
    assert_eq!(complete["ref"], h.reference(100));
    assert_eq!(complete["type"], "Task");
    assert_eq!(complete["priority"], "P2");

    h.fake.state().items[0]
        .fields
        .insert("Microsoft.VSTS.Common.Priority".to_owned(), 4.into());

    let incomplete = tj(&["show", "100"]);

    assert_eq!(incomplete["complete"], false, "{incomplete}");
    assert_eq!(incomplete["missing"], json!(["priority (`4`)"]));

    // Fixing the priority keeps the rest, and leaves the type alone.
    assert_eq!(tj(&["edit", "100", "--priority", "P1"])["complete"], true);
    let patch = h
        .fake
        .requests()
        .into_iter()
        .rfind(|seen| seen.method == "PATCH")
        .unwrap();
    assert!(
        patch
            .ops()
            .iter()
            .all(|(_, path, _)| path != "/fields/System.WorkItemType"),
        "{:?}",
        patch.ops()
    );

    // Someone changes the item right after the command's own read: the edit is refused on the
    // revision it read, and their change stays.
    h.fake.state().meddle = true;
    let raced = run(&["edit", "100", "--priority", "P3"]);
    assert!(
        !raced.status.success(),
        "{}",
        String::from_utf8_lossy(&raced.stdout)
    );
    assert_eq!(
        h.fake.state().items[0].fields["Microsoft.VSTS.Common.Priority"],
        1
    );

    // A project that maps Task to another type reads Azure's own Task as none of TJ's kinds,
    // and an edit that doesn't name the type is refused rather than converting it.
    std::fs::write(
        checkout.join(".tjentic/tracker.toml"),
        selection(&url).replace("Task = \"Task\"", "Task = \"Product Backlog Item\""),
    )
    .unwrap();
    let unmapped = tj(&["show", "100"]);
    assert_eq!(unmapped["missing"], json!(["type (`Task`)"]), "{unmapped}");
    let refused = run(&["edit", "100", "--priority", "P2"]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("--type"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert_eq!(
        h.fake.state().items[0].fields["System.WorkItemType"],
        "Task"
    );
}

/// An Azure CLI stand-in that cannot issue a token, as when nobody has run `az login`.
const SIGNED_OUT_AZ: &str = r#"
fn main() {
    eprintln!("ERROR: Please run 'az login' to setup account.");
    std::process::exit(1);
}
"#;

#[test]
fn an_unapproved_server_is_refused_and_an_approved_one_still_needs_a_credential() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let source = root.path().join("az.rs");
    std::fs::write(&source, SIGNED_OUT_AZ).unwrap();
    assert!(
        std::process::Command::new("rustc")
            .arg("--edition=2024")
            .arg(&source)
            .arg("-o")
            .arg(bin.join(format!("az{}", std::env::consts::EXE_SUFFIX)))
            .status()
            .unwrap()
            .success()
    );
    let checkout = root.path().join("checkout");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&checkout)
            .status()
            .unwrap()
            .success()
    );
    // A closed loopback port: if the credential check regressed, nothing leaves this machine.
    let url = "http://127.0.0.1:9/contoso";
    std::fs::create_dir(checkout.join(".tjentic")).unwrap();
    std::fs::write(checkout.join(".tjentic/tracker.toml"), selection(url)).unwrap();
    std::fs::write(checkout.join(".tjentic/config.toml"), PARTS).unwrap();
    let state = super::state(root.path());
    let config = super::settings(root.path());
    let tj = |args: &[&str]| {
        super::tj(root.path())
            .arg("item")
            .args(args)
            .current_dir(&checkout)
            .env("PATH", {
                let mut path = vec![bin.clone()];
                path.extend(std::env::split_paths(
                    &std::env::var_os("PATH").unwrap_or_default(),
                ));
                std::env::join_paths(path).unwrap()
            })
            .env_remove("AZURE_DEVOPS_EXT_PAT")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let create = [
        "create",
        "--title",
        "Rotate the key",
        "--type",
        "Task",
        "--priority",
        "P2",
        "--affects",
        "review",
        "--needs",
        "none",
        "--problem",
        "The key is old.",
        "--done-when",
        "It is rotated",
        "--owner",
        "none",
    ];
    // The project names a server the user has not approved: refused before anything else.
    let refused = tj(&create);
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success(), "{error}");
    assert!(
        error.contains(&format!("run `tj item allow \"{url}\"` once")),
        "{error}"
    );
    assert!(!super::store_file(&state).exists());
    let allowed = tj(&["allow", &format!("{url}/")]);
    assert!(
        allowed.status.success(),
        "{}",
        String::from_utf8_lossy(&allowed.stderr)
    );
    let approval: serde_json::Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert_eq!(approval["approved"], url);
    assert!(
        std::fs::read_to_string(config.join("azure.toml"))
            .unwrap()
            .contains(&format!("\"{url}\"")),
    );
    // Approved, the request goes on to need a credential.
    let output = tj(&create);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(
        error.contains("no Azure Boards credential is available"),
        "{error}"
    );
    assert!(error.contains("az login"), "{error}");
    assert!(error.contains("Nothing was sent"), "{error}");
    let mut db = SqliteConnection::establish(super::store_file(&state).to_str().unwrap()).unwrap();
    let recorded: i64 = dsl::sql::<BigInt>("SELECT count(*) FROM item_requests")
        .get_result(&mut db)
        .unwrap();
    assert_eq!(recorded, 0);
}

#[test]
fn a_redirect_is_not_followed_with_the_credential() {
    let mut h = Harness::new();
    h.fake
        .plan_create(Plan::Redirect("/moved/_apis/wit/workitems"));
    let error = h.create(good(None)).unwrap_err();
    let CreateError::Unresolved { unresolved, .. } = &error else {
        panic!("expected an unresolved request, got {error}");
    };
    // A redirected create may have been acted on, so the request waits for resolution.
    let detail = unresolved.detail.as_deref().unwrap_or_default();
    assert!(detail.contains("redirected away from the API"), "{detail}");
    assert!(matches!(unresolved.candidates.as_slice(), []));
    assert_eq!(h.fake.creates(), 1);
    assert!(
        h.fake
            .requests()
            .iter()
            .all(|seen| !seen.target.starts_with("/moved")),
        "the redirect was followed"
    );
    assert_clean(&h.fake);
}
