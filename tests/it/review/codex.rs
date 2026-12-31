//! Exercise the real review command and both passes with an isolated, scripted app-server.
use super::*;
use crate::{NEXT, THREAD};

const ACTIVE: &str = "gpt-6.2-sol";
const DEFAULT: &str = "gpt-6.1-terra";

struct Session {
    forge: Forge,
    profile: PathBuf,
}

impl Session {
    fn new(model: &str) -> Self {
        let forge = Forge::new();
        let profile = forge.path().join("codex");
        fs::create_dir_all(profile.join("sessions")).unwrap();
        let bin = forge.path().join("bin");
        let codex = bin.join(executable("codex"));
        crate::stand_in("review_account", &codex);
        // Any probe of the other client records a failure, even a version check.
        crate::stand_in("review_account", &bin.join(executable("claude")));
        let pins: toml::Table = include_str!("../../../clients.toml").parse().unwrap();
        fs::write(profile.join("version"), pins["codex"].as_str().unwrap()).unwrap();
        fs::write(profile.join("model"), model).unwrap();
        Self { forge, profile }
    }

    fn lane(&self, settings: &str) {
        let folder = crate::settings(self.forge.path());
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("config.toml"),
            format!("[lanes.codex.L4]\n{settings}\n"),
        )
        .unwrap();
    }

    fn active(&self, model: Option<&str>) -> Command {
        self.active_in(THREAD, NEXT, model)
    }

    fn active_in(&self, thread: &str, session: &str, model: Option<&str>) -> Command {
        let path = self
            .profile
            .join("sessions")
            .join(format!("rollout-now-{thread}.jsonl"));
        let index = json!({"data":[{"id":thread,"sessionId":session,"modelProvider":"openai","ephemeral":false,"path":path}]});
        fs::write(self.profile.join("thread"), index.to_string()).unwrap();
        let turn = "019a0000-0000-7000-8000-000000000003";
        let rows = [
            json!({"type":"session_meta","payload":{"id":thread,"session_id":session,"account_scoped":true,"model_provider":"openai"}}),
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn}}),
            json!({"type":"turn_context","payload":{"turn_id":turn,"model":model}}),
            json!({"type":"response_item","payload":{"type":"function_call","call_id":"active","internal_chat_message_metadata_passthrough":{"turn_id":turn}}}),
        ];
        fs::write(path, rows.map(|row| row.to_string() + "\n").concat()).unwrap();
        let mut command = self.forge.command(&["7"]);
        command
            .env("CODEX_THREAD_ID", thread)
            .env("CODEX_SESSION_ID", session)
            .env("CODEX_TOOL_CALL_ID", "active");
        command
    }

    fn run(&self, command: &mut Command, scenario: &str, expected: i32) -> (String, String) {
        fs::write(self.profile.join("scenario"), scenario).unwrap();
        let log = self.profile.join("methods");
        fs::write(&log, "").unwrap();
        let output = command
            .env("CODEX_SQLITE_HOME", &self.profile)
            .output()
            .unwrap();
        let methods = fs::read_to_string(log).unwrap();
        let reason = stderr(&output);
        assert!(
            !self.forge.path().join("bin/probed-claude").exists(),
            "{scenario}"
        );
        assert_eq!(
            code(&output),
            expected,
            "{scenario} {reason} {} {methods}",
            stdout(&output)
        );
        assert!(
            !format!(
                "{reason}{}{:?}{:?}",
                stdout(&output),
                self.forge.comments(),
                self.forge.statuses()
            )
            .contains("private-")
        );
        (reason, methods)
    }
}

fn passes(methods: &str) -> Vec<&str> {
    methods
        .lines()
        .filter(|method| matches!(*method, "review/start" | "turn/start"))
        .collect()
}

#[test]
fn the_fixture_returns_windows_catalog_paths_as_json() {
    use std::io::Write as _;
    use tj::agents::codex::settings;

    let session = Session::new(DEFAULT);
    fs::write(session.profile.join("scenario"), "success").unwrap();
    let program = session.forge.path().join("bin").join(executable("codex"));
    for path in [
        r"C:\Users\Tester Name\tmp\catalog.json",
        r"\\server\share\review\catalog.json",
        r"C:\Users\O'Brien\catalog.json",
    ] {
        let flags = settings::arguments(&[
            ("model_catalog_json".into(), path.into()),
            ("model_reasoning_effort".into(), "high".into()),
        ]);
        let mut server = crate::scratch(Command::new(&program).env_clear(), session.forge.path())
            .args(["-c", "notify=[]", "app-server", "--strict-config"])
            .args(&flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            server.stdin.take().unwrap(),
            "{}",
            json!({"id":1,"method":"config/read"})
        )
        .unwrap();
        let output = server.wait_with_output().unwrap();
        assert!(output.status.success());
        let response: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{flags:?} {error}"));
        assert_eq!(response["result"]["config"]["model_catalog_json"], path);
    }
}

#[test]
fn the_shell_uses_the_named_account_and_never_looks_for_a_calling_turn() {
    let session = Session::new(DEFAULT);
    let mut command = session.forge.command(&["7", "--host", "codex"]);
    let (why, methods) = session.run(&mut command, "success", 0);
    assert!(why.contains(DEFAULT) && why.contains("--host"), "{why}");
    assert!(!methods.contains("thread/list"));
    assert_eq!(passes(&methods), ["review/start", "turn/start"]);
    assert_eq!(session.forge.states(), ["pending", "success"]);
}

#[test]
fn a_codex_turn_reviews_only_the_requested_head_and_rechecks_after_a_push_in_t3() {
    let mut session = Session::new(ACTIVE);
    session.lane("effort = \"medium\"");
    let mut command = session.active(Some(ACTIVE));
    command.env("T3CODE_THREAD_ID", THREAD);
    let (why, methods) = session.run(&mut command, "success", 0);
    assert!(
        why.contains("current turn") && why.contains("medium"),
        "{why}"
    );
    assert_eq!(passes(&methods), ["review/start", "turn/start"]);
    assert_eq!(session.forge.states(), ["pending", "success"]);
    assert!(
        session
            .forge
            .shown()
            .contains("Reviewer: codex, `gpt-6.2-sol`")
    );
    for status in session.forge.statuses() {
        assert_eq!(status["commit"], session.forge.head);
    }
    let head = session.forge.publish(&[("app.txt", "x = 3\n")]);
    fs::write(session.profile.join("judgment"), findings(&[DEFECT])).unwrap();
    let (_, methods) = session.run(&mut command, "success", 1);
    assert_eq!(passes(&methods), ["review/start", "turn/start"]);
    assert_eq!(
        session.forge.states(),
        ["pending", "success", "pending", "failure"]
    );
    assert_eq!(session.forge.statuses().last().unwrap()["commit"], head);
    assert!(session.forge.shown().contains("x is wrong."));
}

#[test]
fn concurrent_sessions_keep_their_own_models() {
    let runs = [(THREAD, NEXT, ACTIVE), (NEXT, THREAD, DEFAULT)].map(|(thread, session, model)| {
        std::thread::spawn(move || {
            let fixture = Session::new(model);
            let mut command = fixture.active_in(thread, session, Some(model));
            let (why, methods) = fixture.run(&mut command, "success", 0);
            assert!(why.contains(model) && why.contains("current turn"), "{why}");
            assert_eq!(passes(&methods), ["review/start", "turn/start"]);
            assert!(fixture.forge.shown().contains(model));
        })
    });
    for run in runs {
        run.join().unwrap();
    }
}

#[test]
fn only_missing_model_evidence_allows_the_verified_callers_lane_default() {
    let session = Session::new(DEFAULT);
    let (why, methods) = session.run(&mut session.active(Some(ACTIVE)), "unsupported", 2);
    assert!(why.contains("does not offer"), "{why}");
    assert!(passes(&methods).is_empty() && session.forge.statuses().is_empty());
    let (why, methods) = session.run(&mut session.active(None), "success", 0);
    assert!(
        why.contains(DEFAULT) && why.contains("lane default"),
        "{why}"
    );
    assert_eq!(passes(&methods), ["review/start", "turn/start"]);
}

#[test]
fn even_an_explicit_default_model_needs_a_verified_call() {
    let session = Session::new(DEFAULT);
    session.lane("model = \"terra\"");
    let mut command = session.active(Some(ACTIVE));
    command.env("CODEX_TOOL_CALL_ID", "stale");
    let (why, methods) = session.run(&mut command, "stale", 2);
    assert!(why.contains("open Codex turn"), "{why}");
    assert!(!methods.contains("model/list") && session.forge.statuses().is_empty());
    command
        .env("CODEX_TOOL_CALL_ID", "active")
        .args(["--host", "codex"]);
    let (why, methods) = session.run(&mut command, "success", 0);
    assert!(why.contains(DEFAULT) && why.contains("configured"), "{why}");
    assert_eq!(passes(&methods), ["review/start", "turn/start"]);
}

#[test]
fn unverified_or_conflicting_callers_cannot_authorize_a_probe() {
    let session = Session::new(ACTIVE);
    let mut implicit = session.forge.command(&["7"]);
    implicit.env("CODEX_THREAD_ID", THREAD);
    let (why, methods) = session.run(&mut implicit, "incomplete", 2);
    assert!(why.contains("current Codex tool call"), "{why}");
    assert!(methods.is_empty() && session.forge.statuses().is_empty());
    for (marker, value, host) in [
        ("CODEX_THREAD_ID", THREAD, "claude"),
        ("CODEX_THREAD_ID", THREAD, "codex"),
        ("T3CODE_THREAD_ID", THREAD, "codex"),
        ("CODEX_TOOL_CALL_ID", "incomplete", "codex"),
        ("CLAUDE_CODE_SESSION_ID", THREAD, "codex"),
    ] {
        let mut command = session.forge.command(&["7", "--host", host]);
        command.env(marker, value);
        let (why, methods) = session.run(&mut command, "unverified", 2);
        assert!(
            methods.is_empty() && session.forge.statuses().is_empty(),
            "{why} {methods}"
        );
    }
}

#[test]
fn uncertain_identity_a_changed_workspace_or_exhausted_quota_stops_before_pending() {
    let session = Session::new(ACTIVE);
    let mut command = session.active(Some(ACTIVE));
    for (scenario, reason) in [
        ("notify", "confined"),
        ("signed-out", "sign in"),
        ("unknown", "verify"),
        ("limit", "limit resets"),
        ("credits", "limit resets"),
        ("unknown-allowance", "allowance"),
        ("spent", "limit resets"),
        ("switched", "account"),
    ] {
        let (why, methods) = session.run(&mut command, scenario, 2);
        assert!(why.contains(reason), "{scenario} {why}");
        assert!(session.forge.statuses().is_empty() && !methods.contains("start"));
        if scenario == "notify" {
            assert!(!methods.contains("account/read"));
        }
        if matches!(
            scenario,
            "limit" | "credits" | "unknown-allowance" | "spent" | "switched"
        ) {
            assert!(
                methods.lines().collect::<Vec<_>>().ends_with(&[
                    "account/rateLimits/read",
                    "account/read",
                    "accountSession/list",
                ]),
                "{methods}"
            );
        }
    }
}

#[test]
fn an_incomplete_native_review_cannot_start_the_standards_pass() {
    let session = Session::new(ACTIVE);
    let (_, methods) = session.run(&mut session.active(Some(ACTIVE)), "partial", 2);
    assert_eq!(passes(&methods), ["review/start"]);
    assert_eq!(session.forge.states(), ["pending", "error"]);
}

#[test]
fn a_quota_update_during_the_login_check_stops_native_review() {
    quota_update("updated-before-native", &[]);
}

#[test]
fn a_quota_update_during_the_login_check_stops_the_standards_turn() {
    quota_update("updated-after-native", &["review/start"]);
}

fn quota_update(scenario: &str, sent: &[&str]) {
    let session = Session::new(DEFAULT);
    let mut command = session.forge.command(&["7", "--host", "codex"]);
    let (why, methods) = session.run(&mut command, scenario, 2);
    assert_eq!(passes(&methods), sent);
    assert!(
        methods.lines().collect::<Vec<_>>().ends_with(&[
            "account/rateLimits/read",
            "account/read",
            "accountSession/list",
            "account/rateLimits/read",
            "account/read",
            "accountSession/list",
        ]),
        "{methods}"
    );
    assert_eq!(session.forge.states(), ["pending", "error"]);
    assert!(why.contains("included allowance"), "{why}");
}

#[test]
fn neither_pass_starts_if_only_credits_remain_after_preparation() {
    for (scenario, sent) in [
        ("exhausted-before-native", &[][..]),
        ("exhausted-after-native", &["review/start"][..]),
    ] {
        let session = Session::new(DEFAULT);
        let mut command = session.forge.command(&["7", "--host", "codex"]);
        let (why, methods) = session.run(&mut command, scenario, 2);
        assert_eq!(passes(&methods), sent, "{scenario} {methods}");
        assert_eq!(session.forge.states(), ["pending", "error"]);
        assert!(why.contains("included allowance"), "{scenario} {why}");
    }
}
