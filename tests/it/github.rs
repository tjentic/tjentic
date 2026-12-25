//! `tj item` against a GitHub CLI stand-in, as TJ's CLI and injected tools run it.

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use tempfile::TempDir;

pub(super) const SELECTION: &str =
    "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n";

/// The repository's parts, which every work item names.
pub(super) const PARTS: &str = "parts = [\"review\", \"ci\", \"items\"]\n";

/// `tj item create` with every field.
const CREATE: [&str; 17] = [
    "create",
    "--title",
    "Fix the login",
    "--type",
    "Bug",
    "--priority",
    "P2",
    "--affects",
    "review",
    "--needs",
    "none",
    "--problem",
    "Steps:\n1. \"Sign in\"",
    "--done-when",
    "It signs in",
    "--owner",
    "none",
];

/// The description [`CREATE`] sends.
const BODY: &str = "## Problem\n\nSteps:\n1. \"Sign in\"\n\n## Done when\n\n- It signs in\n";

/// [`CREATE`] without `option` and its value.
fn without(option: &str) -> Vec<&'static str> {
    let at = CREATE.iter().position(|arg| *arg == option).unwrap();
    let mut args = CREATE.to_vec();
    args.drain(at..at + 2);
    args
}

/// [`CREATE`] with `value` for `option`.
pub(super) fn with<'a>(option: &str, value: &'a str) -> Vec<&'a str> {
    let mut args: Vec<&str> = CREATE.to_vec();
    let at = args.iter().position(|arg| *arg == option).unwrap();
    args[at + 1] = value;
    args
}

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

pub(super) struct Project {
    pub(super) root: TempDir,
}

impl Project {
    pub(super) fn new(selection: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let fixture = root.path().join("bin");
        fs::create_dir(&fixture).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/gh.rs");
        assert!(
            Command::new("rustc")
                .arg("--edition=2024")
                .arg(source)
                .arg("-o")
                .arg(fixture.join(executable("gh")))
                .status()
                .unwrap()
                .success()
        );
        let checkout = root.path().join("checkout");
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .arg(&checkout)
                .status()
                .unwrap()
                .success()
        );
        fs::create_dir(checkout.join(".tjentic")).unwrap();
        fs::write(checkout.join(".tjentic/config.toml"), PARTS).unwrap();
        if let Some(selection) = selection {
            fs::write(checkout.join(".tjentic/tracker.toml"), selection).unwrap();
        }
        Self { root }
    }

    pub(super) fn fixture(&self) -> PathBuf {
        self.root.path().join("bin")
    }

    pub(super) fn checkout(&self) -> PathBuf {
        self.root.path().join("checkout")
    }

    /// `PATH` with the stand-in first.
    pub(super) fn path(&self) -> OsString {
        let mut path = vec![self.fixture()];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        env::join_paths(path).unwrap()
    }

    pub(super) fn command(&self, args: &[&str]) -> Command {
        let mut command = super::tj(self.root.path());
        command
            .arg("item")
            .args(args)
            .env("PATH", self.path())
            .current_dir(self.checkout())
            .stdin(Stdio::null());
        command
    }

    fn create(&self, extra: &[&str]) -> Output {
        let mut args = CREATE.to_vec();
        args.extend_from_slice(extra);
        self.run(&args)
    }

    pub(super) fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// The issue numbered `number`, as the stand-in holds it.
    pub(super) fn issue(&self, number: u64) -> Value {
        let path = self.fixture().join(format!("issues/{number}.json"));
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    /// How many item requests TJ's store records.
    pub(super) fn requests(&self) -> i64 {
        use diesel::{RunQueryDsl, dsl, sql_types::BigInt};
        let state = super::state(self.root.path());
        if !super::store_file(&state).exists() {
            return 0;
        }
        dsl::sql::<BigInt>("SELECT count(*) FROM item_requests")
            .get_result(&mut super::sql(&state))
            .unwrap()
    }

    pub(super) fn calls(&self, prefix: &str) -> usize {
        fs::read_to_string(self.fixture().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(prefix))
            .count()
    }

    pub(super) fn issues(&self) -> usize {
        fs::read_dir(self.fixture().join("issues")).map_or(0, Iterator::count)
    }

    /// An issue that already exists with this number.
    pub(super) fn seed(&self, number: u64) {
        self.seed_at(
            number,
            &format!("https://github.com/paper/widget/issues/{number}"),
        );
    }

    /// An issue this number reaches, at `url`.
    fn seed_at(&self, number: u64, url: &str) {
        let issues = self.fixture().join("issues");
        fs::create_dir_all(&issues).unwrap();
        fs::write(
            issues.join(format!("{number}.json")),
            format!(
                r#"{{"number":{number},"id":{},"html_url":"{url}","title":"Parent","body":null,"created_at":"2026-11-27T12:00:00Z"}}"#,
                1000 + number
            ),
        )
        .unwrap();
    }

    pub(super) fn once(&self, kind: &str, mode: &str) {
        fs::write(self.fixture().join(format!("once-{kind}")), mode).unwrap();
    }
}

pub(super) fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

pub(super) fn failure(output: &Output) -> String {
    assert!(!output.status.success(), "unexpectedly succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn unresolved_request(error: &str) -> &str {
    error
        .split_whitespace()
        .find(|word| uuid::Uuid::parse_str(word).is_ok())
        .expect("the error names the request to resolve")
}

const POST: &str = "POST repos/paper/widget/issues ";

#[test]
fn arguments_are_checked_with_errors_that_name_the_problem() {
    let project = Project::new(Some(SELECTION));
    let id = "d963e766-4cf3-4f22-97c3-a975374935df";
    let padded = format!(" {id}\n");
    let created = json(&project.create(&["--request-id", &padded]));
    assert_eq!(created["request"], id);
    let error = failure(&project.create(&["--request-id", "item-7"]));
    assert!(
        error.contains("`item-7` is not an item request id"),
        "{error}"
    );
    let error = failure(&project.create(&["--field", "a b=c"]));
    assert!(error.contains("`a b` is not a field name"), "{error}");
    assert_eq!(project.calls(POST), 1);
}

#[test]
fn a_github_issue_is_created_once_with_its_scoped_reference_and_url() {
    let project = Project::new(Some(SELECTION));
    let created = json(&project.create(&[]));
    assert_eq!(created["outcome"], "created");
    assert_eq!(created["state"], "complete");
    assert_eq!(created["ref"], "github:github.com/paper/widget:1");
    assert_eq!(created["provider"], "github");
    assert_eq!(created["native_id"], "1");
    assert_eq!(created["tracker"], "issues");
    assert_eq!(created["url"], "https://github.com/paper/widget/issues/1");
    assert_eq!(project.issue(1)["body"], BODY);
    let again = json(&project.create(&[]));
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(again["request"], created["request"]);
    assert_eq!(project.calls(POST), 1);
    assert_eq!(project.issues(), 1);
}

#[test]
fn a_lost_github_reply_can_be_resolved_in_its_original_tracker_scope() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "lose");
    let error = failure(&project.create(&[]));
    let candidate = "github:github.com/paper/widget:1";
    assert!(error.contains(candidate), "{error}");
    let request = unresolved_request(&error);
    let still_pending = failure(&project.create(&[]));
    assert!(still_pending.contains(request), "{still_pending}");
    // A mistyped item is refused before anything is recorded, so the right one still can be.
    let mistyped = failure(
        &project
            .command(&["resolve", request, "--created", "#9"])
            .output()
            .unwrap(),
    );
    assert!(mistyped.contains("can't be recorded"), "{mistyped}");
    let resolved = json(
        &project
            .command(&["resolve", request, "--created", "#1"])
            .output()
            .unwrap(),
    );
    // Reading the item back remains, which repeating the request does.
    assert_eq!(resolved["state"], "created");
    let again = json(&project.create(&[]));
    assert_eq!(again["state"], "complete");
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(again["ref"], candidate);
    assert_eq!(project.calls(POST), 1);
    assert_eq!(project.issues(), 1);
}

#[test]
fn a_request_sent_to_a_named_tracker_is_resolved_by_naming_it() {
    let selection = format!("{SELECTION}\n{}", SELECTION.replace("issues", "triage"));
    let project = Project::new(Some(&selection));
    project.once("create", "lose");
    let error = failure(&project.create(&["--tracker", "triage"]));
    let request = unresolved_request(&error);

    // The project selects several trackers, so TJ needs the one the request was sent to.
    let unnamed = failure(
        &project
            .command(&["resolve", request, "--created", "#1"])
            .output()
            .unwrap(),
    );
    assert!(unnamed.contains("--tracker"), "{unnamed}");
    let resolved = json(
        &project
            .command(&["resolve", request, "--created", "#1", "--tracker", "triage"])
            .output()
            .unwrap(),
    );

    assert_eq!(resolved["state"], "created");
    assert_eq!(project.issues(), 1);
}

#[test]
fn a_denied_write_creates_nothing_and_says_so() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "deny");
    let error = failure(&project.create(&[]));
    assert!(
        error.contains("GitHub denied the write: HTTP 403"),
        "{error}"
    );
    assert!(error.contains("Nothing was created"), "{error}");
    assert_eq!(project.issues(), 0);
    assert_eq!(json(&project.create(&[]))["outcome"], "created");
    assert_eq!(project.issues(), 1);
}

#[test]
fn an_ambiguous_failure_is_returned_unresolved_with_the_request_to_inspect() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "fail");
    let error = failure(&project.create(&[]));
    assert!(error.contains("is unresolved"), "{error}");
    assert!(error.contains("--absent"), "{error}");
    // A retry consults the tracker without sending another create request.
    let retry = failure(&project.create(&[]));
    assert!(retry.contains("is unresolved"), "{retry}");
    assert_eq!(project.calls(POST), 1);
    let request = unresolved_request(&error);
    let resolved = json(
        &project
            .command(&["resolve", request, "--absent"])
            .output()
            .unwrap(),
    );
    assert_eq!(resolved["state"], "requested");
    assert_eq!(json(&project.create(&[]))["outcome"], "created");
    assert_eq!(project.calls(POST), 2);
    assert_eq!(project.issues(), 1);
}

#[test]
fn an_accepted_write_without_an_issue_receipt_stays_pending_on_retry() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "accepted");
    for _ in 0..2 {
        let error = failure(&project.create(&[]));
        assert!(error.contains("unresolved"), "{error}");
    }
    assert_eq!(project.calls(POST), 1);
    assert_eq!(project.issues(), 1);
}

#[test]
fn a_missing_or_ambiguous_selection_is_reported_before_any_tracker_request() {
    let none = Project::new(None);
    let error = failure(&none.create(&[]));
    assert!(error.contains("selects no tracker"), "{error}");
    assert!(error.contains(".tjentic"), "{error}");
    let twice = format!(
        "{SELECTION}[trackers.other]\nprovider = \"github\"\nrepository = \"paper/other\"\ncreate = \"allow\"\n"
    );
    let project = Project::new(Some(&twice));
    let error = failure(&project.create(&[]));
    assert!(error.contains("name one as the tracker"), "{error}");
    assert_eq!(project.calls(""), 0);
    assert_eq!(
        json(&project.create(&["--tracker", "other"]))["ref"],
        "github:github.com/paper/other:1"
    );
    assert_eq!(project.calls("POST repos/paper/other/issues "), 1);
    let denied = Project::new(Some(&SELECTION.replace("allow", "deny")));
    let error = failure(&denied.create(&[]));
    assert!(
        error.contains("does not allow TJ to create items"),
        "{error}"
    );
    let fields = Project::new(Some(SELECTION));
    let error = failure(&fields.create(&["--field", "area=web"]));
    assert!(error.contains("GitHub declares no field area"), "{error}");
    assert_eq!(none.calls(""), 0);
    assert_eq!(denied.calls(""), 0);
    assert_eq!(fields.calls(POST), 0);
}

#[test]
fn concurrent_processes_creating_the_same_item_send_one_request() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "pause");
    let spawn = || {
        project
            .command(&CREATE)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = spawn();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !project.fixture().join("posting").exists() {
        assert!(Instant::now() < deadline, "the first request never started");
        thread::sleep(Duration::from_millis(10));
    }
    let second = spawn();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(project.calls(POST), 1);
    fs::write(project.fixture().join("release"), "").unwrap();
    let first = json(&first.wait_with_output().unwrap());
    let second = json(&second.wait_with_output().unwrap());
    assert_eq!(first["ref"], second["ref"]);
    assert_eq!(first["outcome"], "created");
    assert_eq!(second["outcome"], "recorded");
    assert_eq!(project.calls(POST), 1);
    assert_eq!(project.issues(), 1);
}

#[test]
fn a_failed_parent_link_is_retried_without_creating_again() {
    let project = Project::new(Some(SELECTION));
    project.seed(7);
    project.once("link", "fail");
    let error = failure(&project.create(&["--parent", "#7"]));
    assert!(
        error.contains("created github:github.com/paper/widget:8"),
        "{error}"
    );
    assert!(
        error.contains("retry only reading it back and linking its parent"),
        "{error}"
    );
    let linked = json(&project.create(&["--parent", "#7"]));
    assert_eq!(linked["parent"], "github:github.com/paper/widget:7");
    assert_eq!(linked["state"], "complete");
    assert_eq!(project.calls(POST), 1);
    assert_eq!(
        fs::read_to_string(project.fixture().join("subs-7")).unwrap(),
        "1008\n"
    );
}

#[test]
fn a_missing_parent_is_refused_before_anything_is_recorded_or_created() {
    let project = Project::new(Some(SELECTION));
    let error = failure(&project.create(&["--parent", "#71"]));
    assert!(error.contains("cannot be the parent"), "{error}");
    assert_eq!(project.calls(POST), 0);
    assert_eq!(project.issues(), 0);
    // Correcting the parent is a new request, which creates one issue under it.
    project.seed(17);
    let created = json(&project.create(&["--parent", "github:github.com/PAPER/widget:17"]));
    assert_eq!(created["outcome"], "created");
    assert_eq!(project.calls(POST), 1);
    assert_eq!(
        fs::read_to_string(project.fixture().join("subs-17")).unwrap(),
        "1018\n"
    );
}

#[test]
fn a_signed_out_cli_sends_nothing_and_the_same_request_then_creates_one_issue() {
    let project = Project::new(Some(SELECTION));
    // Larger than any pipe buffer in bytes, so the write fails when the CLI exits without
    // reading it, and within GitHub's 65,536 characters and what the system takes on a
    // command line: each `é` is two bytes.
    let long = "é".repeat(if cfg!(windows) { 30_000 } else { 50_000 });
    let create = || {
        let mut args = with("--title", "Attach the trace");
        args.extend(["--details", &long]);
        project.run(&args)
    };
    // Signed out, TJ finds out while it checks, and records nothing.
    fs::write(project.fixture().join("signed-out"), "").unwrap();
    let error = failure(&create());
    assert!(error.contains("gh auth login"), "{error}");
    assert!(error.contains("Nothing was sent"), "{error}");
    assert_eq!(project.requests(), 0);
    // Signed out between the check and the send, where the label already exists, so the issue
    // is the first request with input.
    fs::write(project.fixture().join("labels"), "affects:review\n").unwrap();
    fs::write(project.fixture().join("signed-out"), "input").unwrap();
    for _ in 0..2 {
        let error = failure(&create());
        assert!(error.contains("gh auth login"), "{error}");
        assert!(error.contains("Nothing was created"), "{error}");
    }
    let error = failure(&project.create(&[]));
    assert!(error.contains("Nothing was created"), "{error}");
    fs::remove_file(project.fixture().join("signed-out")).unwrap();
    assert_eq!(json(&create())["outcome"], "created");
    assert_eq!(json(&project.create(&[]))["outcome"], "created");
    assert_eq!(project.issues(), 2);
}

#[test]
fn a_moved_parent_is_refused_before_anything_is_created() {
    let project = Project::new(Some(SELECTION));
    // GitHub redirects a transferred issue; the CLI follows it to the new repository.
    project.seed_at(5, "https://github.com/elsewhere/archive/issues/40");
    let error = failure(&project.create(&["--parent", "#5"]));
    assert!(
        error.contains("has moved to https://github.com/elsewhere/archive/issues/40"),
        "{error}"
    );
    assert_eq!(project.calls(POST), 0);
}

#[test]
fn a_recorded_item_is_returned_even_after_its_parent_is_gone() {
    let project = Project::new(Some(SELECTION));
    project.seed(3);
    let created = json(&project.create(&["--parent", "#3"]));
    assert_eq!(created["state"], "complete");
    fs::remove_file(project.fixture().join("issues/3.json")).unwrap();
    // The checks guard a send, so a request already sent repeats without them.
    let again = json(&project.create(&["--parent", "#3"]));
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(again["ref"], created["ref"]);
    assert_eq!(project.calls(POST), 1);
}

#[test]
fn a_windows_description_keeps_one_request_through_a_refusal_and_retry() {
    let project = Project::new(Some(SELECTION));
    // CRLF text that a text-mode pipe on Windows translated once more.
    let create = || project.run(&with("--problem", "Steps:\r\r\n1. Sign in\r\r\n"));
    project.once("create", "deny");
    let refused = failure(&create());
    assert!(refused.contains("Nothing was created"), "{refused}");
    let created = json(&create());
    assert_eq!(created["outcome"], "created");
    assert_eq!(json(&create())["outcome"], "recorded");
    assert_eq!(project.calls(POST), 2);
    assert_eq!(project.issues(), 1);
}

#[test]
fn every_field_is_required_and_a_wrong_one_says_what_is_accepted() {
    let project = Project::new(Some(SELECTION));
    let error = failure(&project.run(&without("--priority")));
    assert!(error.contains("--priority"), "{error}");
    for priority in ["urgent", "P4"] {
        let error = failure(&project.run(&with("--priority", priority)));
        assert!(error.contains("give P1, P2 or P3"), "{priority}: {error}");
    }
    let error = failure(&project.run(&with("--affects", "pins")));
    assert!(
        error.contains("`pins` is not one of this repository's parts: ci, items, review"),
        "{error}"
    );
    let error = failure(&project.create(&["--description", "Steps"]));
    assert!(error.contains("--problem"), "{error}");
    assert!(error.contains("--done-when"), "{error}");
    fs::remove_file(project.checkout().join(".tjentic/config.toml")).unwrap();
    let error = failure(&project.create(&[]));
    assert!(error.contains("this repository lists no parts"), "{error}");
    assert_eq!(project.calls(""), 0);
    assert_eq!(project.requests(), 0);
}

/// The names of `issue`'s labels.
fn labels(issue: &Value) -> Vec<&str> {
    issue["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|label| label["name"].as_str().unwrap())
        .collect()
}

#[test]
fn a_new_issue_carries_its_type_priority_parts_and_sections() {
    let project = Project::new(Some(SELECTION));
    fs::create_dir(project.checkout().join("designs")).unwrap();
    fs::write(project.checkout().join("designs/login.md"), "# Login\n").unwrap();
    let mut args = with("--needs", "ci");
    args.extend([
        "--affects",
        "items",
        "--broken",
        "--design",
        "designs/login.md",
        "--details",
        "Seen twice.",
    ]);

    json(&project.run(&args));

    let issue = project.issue(1);
    assert_eq!(issue["type"]["name"], "Bug");
    assert_eq!(
        issue["issue_field_values"],
        serde_json::json!([
            {"issue_field_name": "Priority", "single_select_option": {"name": "P2"}}
        ])
    );
    assert_eq!(
        labels(&issue),
        ["affects:items", "affects:review", "needs:ci", "broken"]
    );
    assert_eq!(
        issue["body"],
        format!("{BODY}\n## Design\n\n`designs/login.md`\n\n## Details\n\nSeen twice.\n")
    );
    // The repository lacked the labels, so TJ created each before sending the issue.
    assert_eq!(project.calls("POST repos/paper/widget/labels "), 4);

    // Once the design has gone, an edit that leaves it alone still goes ahead, and one that
    // names a design not there is refused.
    fs::remove_file(project.checkout().join("designs/login.md")).unwrap();
    json(&project.run(&["edit", "#1", "--priority", "P1"]));
    assert!(
        project.issue(1)["body"]
            .as_str()
            .unwrap()
            .contains("`designs/login.md`")
    );
    let error = failure(&project.run(&["edit", "#1", "--design", "designs/gone.md"]));
    assert!(error.contains("designs/gone.md"), "{error}");
}

#[test]
fn where_priority_is_a_label_the_issue_carries_it_as_one() {
    let project = Project::new(Some(&format!("{SELECTION}priority = \"labels\"\n")));

    json(&project.create(&[]));

    let issue = project.issue(1);
    assert_eq!(labels(&issue), ["affects:review", "P2"]);
    assert_eq!(issue["issue_field_values"], Value::Null);
    assert_eq!(project.calls("GET orgs/"), 0);
    let shown = json(&project.run(&["show", "#1"]));
    assert_eq!(shown["priority"], "P2");
}

#[test]
fn a_priority_field_with_other_options_is_refused_before_anything_is_recorded() {
    let project = Project::new(Some(SELECTION));
    fs::write(
        project.fixture().join("fields.json"),
        r#"[{"id":42,"name":"Priority","options":[{"name":"Urgent"},{"name":"High"},{"name":"Medium"},{"name":"Low"}]}]"#,
    )
    .unwrap();

    let error = failure(&project.create(&[]));

    assert!(error.contains("Urgent, High, Medium, Low"), "{error}");
    assert!(error.contains("renames them to P1, P2 and P3"), "{error}");
    assert!(error.contains("priority = \"labels\""), "{error}");
    assert_eq!(project.requests(), 0);
    assert_eq!(project.calls("POST "), 0);
    assert_eq!(project.issues(), 0);
}

#[test]
fn an_edit_a_priority_field_refuses_changes_nothing() {
    let project = Project::new(Some(SELECTION));
    json(&project.create(&[]));
    fs::write(
        project.fixture().join("fields.json"),
        r#"[{"id":42,"name":"Priority","options":[{"name":"Urgent"},{"name":"High"}]}]"#,
    )
    .unwrap();

    let error = failure(&project.run(&["edit", "#1", "--type", "Task", "--problem", "Other"]));

    assert!(error.contains("Urgent, High"), "{error}");
    assert_eq!(project.calls("PATCH "), 0);
    assert_eq!(project.issue(1)["type"]["name"], "Bug");

    // A title GitHub would refuse is refused before anything is written, the priority too.
    fs::remove_file(project.fixture().join("fields.json")).unwrap();
    let posts = project.calls("POST ");
    let long = "x".repeat(300);
    let error = failure(&project.run(&["edit", "#1", "--priority", "P1", "--title", &long]));
    assert!(error.contains("at most 256 characters"), "{error}");
    assert_eq!(project.calls("POST "), posts);
    assert_eq!(project.calls("PATCH "), 0);
    assert_eq!(
        project.issue(1)["issue_field_values"][0]["single_select_option"]["name"],
        "P2"
    );
    fs::write(
        project.fixture().join("fields.json"),
        r#"[{"id":42,"name":"Priority","options":[{"name":"Urgent"},{"name":"High"}]}]"#,
    )
    .unwrap();

    // GitHub refusing the priority value itself changes nothing either.
    fs::remove_file(project.fixture().join("fields.json")).unwrap();
    fs::write(project.fixture().join("refuse-field-values"), "").unwrap();
    failure(&project.run(&["edit", "#1", "--type", "Task", "--priority", "P1"]));
    assert_eq!(project.calls("PATCH "), 0);
    assert_eq!(project.issue(1)["type"]["name"], "Bug");
}

#[test]
fn what_github_dropped_is_written_again_before_the_request_completes() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "drop");

    let created = json(&project.create(&[]));

    assert_eq!(created["state"], "complete");
    let issue = project.issue(1);
    assert_eq!(issue["type"]["name"], "Bug");
    assert_eq!(labels(&issue), ["affects:review"]);
    assert_eq!(
        issue["issue_field_values"][0]["single_select_option"]["name"],
        "P2"
    );
    assert_eq!(project.calls("PATCH repos/paper/widget/issues/1 "), 1);
    assert_eq!(project.calls(POST), 1);
}

#[test]
fn show_prints_a_complete_work_item_and_what_an_incomplete_one_lacks() {
    let project = Project::new(Some(SELECTION));
    json(&project.create(&[]));
    project.seed(5);

    let complete = json(&project.run(&["show", "#1"]));
    let incomplete = json(&project.run(&["show", "#5"]));

    assert_eq!(
        complete,
        serde_json::json!({
            "ref": "github:github.com/paper/widget:1",
            "url": "https://github.com/paper/widget/issues/1",
            "state": "open",
            "title": "Fix the login",
            "complete": true,
            "broken": false,
            "type": "Bug",
            "priority": "P2",
            "affects": ["review"],
            "needs": [],
            "problem": "Steps:\n1. \"Sign in\"",
            "done_when": ["It signs in"],
        })
    );
    assert_eq!(incomplete["complete"], false);
    assert_eq!(incomplete["title"], "Parent");
    assert_eq!(
        incomplete["missing"],
        serde_json::json!(["type", "priority", "affects", "problem", "done when"])
    );
}

#[test]
fn show_lists_the_parts_an_incomplete_item_still_has() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    // Its `affects:` label is gone, but it still needs `items`, which an edit must keep.
    let body =
        serde_json::to_string("## Problem\n\nIt fails\n\n## Done when\n\n- It signs in\n").unwrap();
    fs::write(
        issues.join("12.json"),
        format!(
            r#"{{"number":12,"id":1012,"html_url":"https://github.com/paper/widget/issues/12","title":"Login fails","body":{body},"created_at":"2026-11-27T12:00:00Z","type":{{"name":"Bug"}},"labels":[{{"name":"needs:items"}}],"issue_field_values":[{{"issue_field_name":"Priority","single_select_option":{{"name":"P2"}}}}]}}"#
        ),
    )
    .unwrap();

    let shown = json(&project.run(&["show", "#12"]));

    assert_eq!(shown["complete"], false);
    assert_eq!(shown["missing"], serde_json::json!(["affects"]));
    assert_eq!(shown["needs"], serde_json::json!(["items"]));
    assert_eq!(shown["type"], "Bug");
    assert_eq!(shown["priority"], "P2");
    assert_eq!(shown["problem"], "It fails");
    assert!(shown.get("affects").is_none(), "{shown}");
}

#[test]
fn edit_completes_an_issue_that_lacked_the_fields_and_keeps_its_text_as_details() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    fs::write(
        issues.join("5.json"),
        r#"{"number":5,"id":1005,"html_url":"https://github.com/paper/widget/issues/5","title":"Login fails","body":"Old report: it fails.","created_at":"2026-11-27T12:00:00Z","labels":[{"name":"good first issue"}]}"#,
    )
    .unwrap();

    let error = failure(&project.run(&["edit", "#5", "--priority", "P2"]));
    assert!(error.contains("lacks type, priority, affects"), "{error}");
    for option in ["--type", "--affects", "--problem", "--done-when"] {
        assert!(error.contains(option), "{option}: {error}");
    }
    // It marks no need, so it needs none.
    assert!(!error.contains("--needs"), "{error}");
    assert_eq!(project.calls("PATCH "), 0);
    // An edit takes the same fields, and no owner.
    let mut args = without("--owner");
    args.drain(1..3);
    args[0] = "edit";
    args.insert(1, "#5");

    let edited = json(&project.run(&args));

    assert_eq!(edited["complete"], true);
    assert_eq!(edited["details"], "Old report: it fails.");
    let issue = project.issue(5);
    assert_eq!(issue["title"], "Login fails");
    assert_eq!(
        issue["body"],
        format!("{BODY}\n## Details\n\nOld report: it fails.\n")
    );
    assert_eq!(labels(&issue), ["good first issue", "affects:review"]);
    assert_eq!(issue["type"]["name"], "Bug");
    assert_eq!(
        issue["issue_field_values"][0]["single_select_option"]["name"],
        "P2"
    );

    // A complete item changes only what is given.
    let raised = json(&project.run(&["edit", "#5", "--priority", "P1"]));

    assert_eq!(raised["priority"], "P1");
    assert_eq!(raised["details"], "Old report: it fails.");
    assert_eq!(json(&project.run(&["show", "#5"])), raised);
}

#[test]
fn edit_keeps_the_sections_that_read_and_never_drops_a_design_unasked() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    // Its problem is gone and its design is a path TJ refuses, but its other sections read.
    let body = serde_json::to_string(
        "## Done when\n\n- It signs in\n\n## Design\n\n`../outside.md`\n\n## Details\n\nSeen twice.\n",
    )
    .unwrap();
    fs::write(
        issues.join("8.json"),
        format!(
            r#"{{"number":8,"id":1008,"html_url":"https://github.com/paper/widget/issues/8","title":"Login fails","body":{body},"created_at":"2026-11-27T12:00:00Z","type":{{"name":"Bug"}},"labels":[{{"name":"affects:review"}}],"issue_field_values":[{{"issue_field_name":"Priority","single_select_option":{{"name":"P2"}}}}]}}"#
        ),
    )
    .unwrap();

    let error = failure(&project.run(&["edit", "#8", "--problem", "It fails"]));
    assert!(error.contains("--design none"), "{error}");
    assert_eq!(project.calls("PATCH "), 0);

    let edited = json(&project.run(&["edit", "#8", "--problem", "It fails", "--design", "none"]));

    // Only what was missing is added: the sections that read appear once, as they were, and
    // the design's text that didn't read is kept under the details.
    assert_eq!(edited["complete"], true);
    assert_eq!(
        project.issue(8)["body"],
        "## Problem\n\nIt fails\n\n## Done when\n\n- It signs in\n\n## Details\n\nSeen twice.\n\n`../outside.md`\n"
    );
}

#[test]
fn edit_keeps_the_text_of_a_design_section_that_does_not_read() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    // A heading TJ doesn't know runs on inside one design section, and text follows the path on
    // the same line in the other, so neither design reads.
    for (number, design) in [
        (10, "`designs/x.md`\n\n## Screenshots\n\nshot.png"),
        (
            11,
            "`designs/x.md`, agreed with Dana except for the retry limit",
        ),
    ] {
        let body = serde_json::to_string(&format!(
            "## Problem\n\nIt fails\n\n## Done when\n\n- It signs in\n\n## Design\n\n{design}\n"
        ))
        .unwrap();
        fs::write(
            issues.join(format!("{number}.json")),
            format!(
                r#"{{"number":{number},"id":10{number},"html_url":"https://github.com/paper/widget/issues/{number}","title":"Login fails","body":{body},"created_at":"2026-11-27T12:00:00Z","type":{{"name":"Bug"}},"labels":[{{"name":"affects:review"}}],"issue_field_values":[{{"issue_field_name":"Priority","single_select_option":{{"name":"P2"}}}}]}}"#
            ),
        )
        .unwrap();
    }

    // The design is given again or removed, never dropped unasked.
    let error = failure(&project.run(&["edit", "#10", "--priority", "P1"]));
    assert!(error.contains("give --design PATH"), "{error}");
    assert_eq!(project.calls("PATCH "), 0);

    for (number, kept) in [(10, "## Screenshots\n\nshot.png"), (11, "agreed with Dana")] {
        let reference = format!("#{number}");
        json(&project.run(&["edit", &reference, "--priority", "P1", "--design", "none"]));
        let body = project.issue(number)["body"].as_str().unwrap().to_owned();
        let details = body.split("## Details").nth(1).unwrap_or_default();
        assert!(details.contains(kept), "{body}");
    }
}

#[test]
fn edit_keeps_the_text_of_a_section_that_does_not_read() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    // A code fence left open swallows the rest, so neither section reads.
    let body = serde_json::to_string("## Problem\n\nIt fails:\n```\nlog\n").unwrap();
    fs::write(
        issues.join("9.json"),
        format!(
            r#"{{"number":9,"id":1009,"html_url":"https://github.com/paper/widget/issues/9","title":"Login fails","body":{body},"created_at":"2026-11-27T12:00:00Z","type":{{"name":"Bug"}},"labels":[{{"name":"affects:review"}}],"issue_field_values":[{{"issue_field_name":"Priority","single_select_option":{{"name":"P2"}}}}]}}"#
        ),
    )
    .unwrap();

    let error = failure(&project.run(&["edit", "#9", "--priority", "P1"]));
    assert!(error.contains("problem (`It fails:"), "{error}");

    json(&project.run(&[
        "edit",
        "#9",
        "--problem",
        "It fails",
        "--done-when",
        "It signs in",
    ]));

    assert_eq!(
        project.issue(9)["body"],
        "## Problem\n\nIt fails\n\n## Done when\n\n- It signs in\n\n## Details\n\nIt fails:\n```\nlog\n"
    );
}

#[test]
fn edit_fixes_one_bad_field_and_keeps_the_rest_and_a_team_s_own_labels() {
    let project = Project::new(Some(SELECTION));
    let issues = project.fixture().join("issues");
    fs::create_dir_all(&issues).unwrap();
    let body = serde_json::to_string(BODY).unwrap();
    fs::write(
        issues.join("6.json"),
        format!(
            r#"{{"number":6,"id":1006,"html_url":"https://github.com/paper/widget/issues/6","title":"Login fails","body":{body},"created_at":"2026-11-27T12:00:00Z","type":{{"name":"Bug"}},"labels":[{{"name":"affects:review"}},{{"name":"needs:triage"}}],"issue_field_values":[{{"issue_field_name":"Priority","single_select_option":{{"name":"Urgent"}}}}]}}"#
        ),
    )
    .unwrap();
    let shown = json(&project.run(&["show", "#6"]));
    // A label naming no listed part is the team's own, not a field TJ reads.
    assert_eq!(shown["missing"], serde_json::json!(["priority (`Urgent`)"]));

    let edited = json(&project.run(&["edit", "#6", "--priority", "P1"]));

    assert_eq!(edited["complete"], true);
    assert_eq!(edited["details"], Value::Null);
    let issue = project.issue(6);
    assert_eq!(issue["body"], BODY);
    assert_eq!(labels(&issue), ["needs:triage", "affects:review"]);
    assert_eq!(
        issue["issue_field_values"][0]["single_select_option"]["name"],
        "P1"
    );
}
