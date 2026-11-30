//! `tj-listener items` against a GitHub CLI stand-in, as TJ's CLI and injected tools run it.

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

const SELECTION: &str =
    "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n";

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

struct Project {
    root: TempDir,
}

impl Project {
    fn new(selection: Option<&str>) -> Self {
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
        if let Some(selection) = selection {
            fs::create_dir(checkout.join(".tjentic")).unwrap();
            fs::write(checkout.join(".tjentic/tracker.toml"), selection).unwrap();
        }
        Self { root }
    }

    fn fixture(&self) -> PathBuf {
        self.root.path().join("bin")
    }

    fn checkout(&self) -> PathBuf {
        self.root.path().join("checkout")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut path = vec![self.fixture()];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj-listener"));
        command
            .arg("--state")
            .arg(self.root.path().join("state"))
            .arg("items")
            .arg("--config")
            .arg(self.root.path().join("config"))
            .args(args)
            .env("PATH", env::join_paths(path).unwrap())
            .stdin(Stdio::null());
        command
    }

    fn create(&self, extra: &[&str]) -> Output {
        let directory: OsString = self.checkout().into();
        let mut args = vec![
            "create",
            "--directory",
            directory.to_str().unwrap(),
            "--title",
            "Fix the login",
            "--description",
            "Steps:\n1. \"Sign in\"",
        ];
        args.extend_from_slice(extra);
        self.command(&args).output().unwrap()
    }

    fn calls(&self, prefix: &str) -> usize {
        fs::read_to_string(self.fixture().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(prefix))
            .count()
    }

    fn issues(&self) -> usize {
        fs::read_dir(self.fixture().join("issues")).map_or(0, Iterator::count)
    }

    /// An issue that already exists with this number.
    fn seed(&self, number: u64) {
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

    fn once(&self, kind: &str, mode: &str) {
        fs::write(self.fixture().join(format!("once-{kind}")), mode).unwrap();
    }
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: &Output) -> String {
    assert!(!output.status.success(), "unexpectedly succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn unresolved_request(error: &str) -> &str {
    error
        .split_whitespace()
        .find(|word| tj_listener::Uuid::parse_str(word).is_ok())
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
    let stored = fs::read_to_string(project.fixture().join("issues/1.json")).unwrap();
    assert!(
        stored.contains(r#""body":"Steps:\n1. \"Sign in\"""#),
        "{stored}"
    );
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
    let resolved = json(
        &project
            .command(&["resolve", request, "--created", "#1"])
            .output()
            .unwrap(),
    );
    assert_eq!(resolved["state"], "complete");
    let again = json(&project.create(&[]));
    assert_eq!(again["outcome"], "recorded");
    assert_eq!(again["ref"], candidate);
    assert_eq!(project.calls(POST), 1);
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
    assert!(error.contains("--tracker"), "{error}");
    assert_eq!(
        json(&project.create(&["--tracker", "other"]))["ref"],
        "github:github.com/paper/other:1"
    );
    let denied = Project::new(Some(&SELECTION.replace("allow", "deny")));
    let error = failure(&denied.create(&[]));
    assert!(
        error.contains("does not allow TJ to create items"),
        "{error}"
    );
    let fields = Project::new(Some(SELECTION));
    let error = failure(&fields.create(&["--field", "area=web"]));
    assert!(error.contains("GitHub declares no field area"), "{error}");
    assert_eq!(project.calls(""), 1);
    assert_eq!(none.calls(""), 0);
    assert_eq!(denied.calls(""), 0);
    assert_eq!(fields.calls(""), 0);
}

#[test]
fn concurrent_processes_creating_the_same_item_send_one_request() {
    let project = Project::new(Some(SELECTION));
    project.once("create", "pause");
    let directory = project.checkout();
    let spawn = || {
        project
            .command(&[
                "create",
                "--directory",
                directory.to_str().unwrap(),
                "--title",
                "Fix the login",
                "--description",
                "Steps:\n1. \"Sign in\"",
            ])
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
    assert!(error.contains("retry only the parent link"), "{error}");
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
    // Larger than any pipe buffer, so the write fails when the CLI exits without reading it.
    let long = project.root.path().join("trace.txt");
    fs::write(&long, "x".repeat(1 << 20)).unwrap();
    let create = || {
        let directory = project.checkout();
        project
            .command(&[
                "create",
                "--directory",
                directory.to_str().unwrap(),
                "--title",
                "Attach the trace",
                "--description-file",
                long.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    };
    fs::write(project.fixture().join("signed-out"), "").unwrap();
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
    let directory = project.checkout();
    // CRLF text that a text-mode pipe on Windows translated once more.
    let create = || {
        project
            .command(&[
                "create",
                "--directory",
                directory.to_str().unwrap(),
                "--title",
                "Fix the login",
                "--description",
                "Steps:\r\r\n1. Sign in\r\r\n",
            ])
            .output()
            .unwrap()
    };
    project.once("create", "deny");
    let refused = failure(&create());
    assert!(refused.contains("Nothing was created"), "{refused}");
    let created = json(&create());
    assert_eq!(created["outcome"], "created");
    assert_eq!(json(&create())["outcome"], "recorded");
    assert_eq!(project.calls(POST), 2);
    assert_eq!(project.issues(), 1);
}
