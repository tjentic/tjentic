use diesel::{
    RunQueryDsl, dsl, sql_query,
    sql_types::{BigInt, Text},
    sqlite::SqliteConnection,
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use tj_listener::processes::Table;

pub(crate) const CLAUDE: &str = "019a0000-0000-7000-8000-00000000c1a0";
pub(crate) const CODEX: &str = "019a0000-0000-7000-8000-00000000c0de";
const ITEM: &str = "https://github.com/paper/widget/issues/7";

// Launch ids: a launcher names each launch with a fresh UUID.
const ONE: &str = "019a0000-0000-7000-8000-00000000a001";
const TWO: &str = "019a0000-0000-7000-8000-00000000a002";
const TJ: &str = "019a0000-0000-7000-8000-00000000a003";
const FRESH: &str = "019a0000-0000-7000-8000-00000000a004";
const OTHER: &str = "019a0000-0000-7000-8000-00000000a005";
const AGAIN: &str = "019a0000-0000-7000-8000-00000000a006";
const RESUMED: &str = "019a0000-0000-7000-8000-00000000a007";
const OLD_SPELLING: &str = "019a0000-0000-7000-8000-00000000a009";

/// A disposable TJ state directory, native profiles and fixture processes.
pub(crate) struct Bench {
    pub(crate) root: TempDir,
    pub(crate) fixture: PathBuf,
    children: Vec<Child>,
}

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

impl Bench {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let fixture = root.path().join(executable("app-server"));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/app_server.rs");
        assert!(
            Command::new("rustc")
                .args(["--edition", "2024"])
                .arg(source)
                .arg("-o")
                .arg(&fixture)
                .status()
                .unwrap()
                .success()
        );
        Self {
            root,
            fixture,
            children: Vec::new(),
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    pub(crate) fn state(&self) -> PathBuf {
        self.path("state")
    }

    pub(crate) fn db(&self) -> SqliteConnection {
        super::sql(&self.state())
    }

    pub(crate) fn profiles(&self) -> Vec<String> {
        vec![
            "--claude-profile".into(),
            self.path("claude").display().to_string(),
            "--codex".into(),
            json!([self.fixture]).to_string(),
        ]
    }

    pub(crate) fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tj-listener"))
            .arg("--state")
            .arg(self.state())
            .args(args)
            .env("TJ_FIXTURE_DIR", self.root.path())
            .current_dir(cwd)
            .output()
            .unwrap()
    }

    pub(crate) fn ok(&self, args: &[&str]) -> Value {
        let output = self.run(self.root.path(), args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    pub(crate) fn fail(&self, args: &[&str]) -> String {
        let output = self.run(self.root.path(), args);
        assert!(!output.status.success(), "{args:?} unexpectedly succeeded");
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    /// A running process standing in for a TJ launcher or a native host.
    pub(crate) fn process(&mut self) -> u32 {
        let child = Command::new(&self.fixture)
            .arg("wait")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        self.children.push(child);
        pid
    }

    pub(crate) fn stop(&mut self, pid: u32) {
        let index = self.children.iter().position(|c| c.id() == pid).unwrap();
        let mut child = self.children.remove(index);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    pub(crate) fn transcript(&self, id: &str, cwd: &Path, said: &str) {
        let path = self.path(&format!("claude/projects/fixture/{id}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let record =
            json!({"type": "user", "sessionId": id, "cwd": cwd, "message": {"content": said}});
        fs::write(path, format!("{record}\n")).unwrap();
    }

    /// A transcript with a record of the session and no turn in it.
    #[cfg(unix)]
    pub(crate) fn transcript_without_turns(&self, id: &str, cwd: &Path) {
        let path = self.path(&format!("claude/projects/fixture/{id}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let record = json!({"type": "queue-operation", "sessionId": id, "cwd": cwd});
        fs::write(path, format!("{record}\n")).unwrap();
    }

    pub(crate) fn thread(&self, id: &str, cwd: &Path, name: &str, updated: i64) -> Value {
        self.thread_with_rollout(id, cwd, name, updated, None)
    }

    /// A Codex thread as the app server lists it, with the rollout file it names.
    pub(crate) fn thread_with_rollout(
        &self,
        id: &str,
        cwd: &Path,
        name: &str,
        updated: i64,
        rollout: Option<&Path>,
    ) -> Value {
        let thread = json!({
            "id": id, "cwd": cwd, "name": name, "updatedAt": updated, "path": rollout,
        });
        fs::write(
            self.path(&format!("find-{id}.json")),
            json!({"data": [thread]}).to_string(),
        )
        .unwrap();
        thread
    }

    pub(crate) fn open(&self, launch: &str, host: &str, wrapper: u32, session: &str) -> Output {
        let wrapper = wrapper.to_string();
        let mut args = vec![
            "sessions",
            "open",
            "--launch-id",
            launch,
            "--host",
            host,
            "--wrapper-pid",
            &wrapper,
            "--session",
            session,
        ];
        let profiles = self.profiles();
        args.extend(profiles.iter().map(String::as_str));
        self.run(self.root.path(), &args)
    }

    pub(crate) fn count(&self, sql: &str) -> i64 {
        dsl::sql::<BigInt>(sql).get_result(&mut self.db()).unwrap()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn workspace(bench: &Bench, name: &str) -> PathBuf {
    let directory = bench.path(name);
    fs::create_dir_all(&directory).unwrap();
    directory.canonicalize().unwrap()
}

#[test]
fn a_live_tj_terminal_refuses_a_second_resume_and_a_stopped_one_hands_over() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let session = format!("claude:{CLAUDE}");
    let first = bench.process();
    let opened = stdout(&bench.open(ONE, "claude", first, CLAUDE));
    assert_eq!(opened["directory"], json!(work));
    assert_eq!(opened["session"]["launch_id"], ONE);
    let mut link = vec![
        "sessions",
        "link",
        "--session",
        &session,
        "--item",
        ITEM,
        "--role",
        "reviewer",
    ];
    let profiles = bench.profiles();
    link.extend(profiles.iter().map(String::as_str));
    bench.ok(&link);

    let second = bench.process();
    let refused = bench.open(TWO, "claude", second, CLAUDE);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains(&format!("already open in TJ process {first}")),
        "{}",
        stderr(&refused)
    );
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM launches WHERE launch_id='{TWO}'"
        )),
        0
    );

    bench.stop(first);
    let moved = stdout(&bench.open(TWO, "claude", second, CLAUDE));
    assert_eq!(moved["session"]["launch_id"], TWO);
    assert_eq!(moved["session"]["wrapper"]["pid"], second);
    assert_eq!(moved["session"]["links"][0]["role"], "reviewer");
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM session_resumes WHERE source='{ONE}' AND destination='{TWO}'"
        )),
        1
    );
    assert_eq!(
        bench.count(&format!(
            "SELECT open FROM launches WHERE launch_id='{ONE}'"
        )),
        0
    );

    // A lost reply is retried with the same launch and wrapper; another wrapper is a conflict.
    let retried = stdout(&bench.open(TWO, "claude", second, CLAUDE));
    assert_eq!(retried["session"]["launch_id"], TWO);
    let other = bench.process();
    assert!(stderr(&bench.open(TWO, "claude", other, CLAUDE)).contains("already recorded"));
}

#[test]
fn concurrent_resumes_of_one_session_bind_exactly_one_terminal() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrappers: Vec<u32> = (0..6).map(|_| bench.process()).collect();
    let outcomes: Vec<Output> = thread::scope(|scope| {
        let runs: Vec<_> = wrappers
            .iter()
            .enumerate()
            .map(|(index, pid)| {
                let bench = &bench;
                scope.spawn(move || {
                    bench.open(
                        &format!("019a0000-0000-7000-8000-0000000000b{index}"),
                        "claude",
                        *pid,
                        CLAUDE,
                    )
                })
            })
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let won = outcomes.iter().filter(|o| o.status.success()).count();
    assert_eq!(
        won,
        1,
        "{:?}",
        outcomes.iter().map(stderr).collect::<Vec<_>>()
    );
    for refused in outcomes.iter().filter(|o| !o.status.success()) {
        assert!(
            stderr(refused).contains("already open in TJ process"),
            "{}",
            stderr(refused)
        );
    }
    assert_eq!(bench.count("SELECT count(*) FROM launches"), 1);
}

#[test]
fn a_missing_directory_or_unknown_session_launches_nothing() {
    let mut bench = Bench::new();
    let gone = bench.path("deleted-worktree");
    bench.transcript(CLAUDE, &gone, "Fix the parser");
    let wrapper = bench.process();
    let missing = bench.open(ONE, "claude", wrapper, CLAUDE);
    assert!(
        stderr(&missing).contains("Recorded directory is missing"),
        "{}",
        stderr(&missing)
    );
    let unknown = bench.open(ONE, "codex", wrapper, CODEX);
    assert!(
        stderr(&unknown).contains("No saved Codex conversation"),
        "{}",
        stderr(&unknown)
    );
    assert_eq!(bench.count("SELECT count(*) FROM launches"), 0);
    assert_eq!(bench.count("SELECT count(*) FROM sessions"), 0);
}

#[test]
fn a_claude_session_open_outside_tj_is_refused_until_its_process_exits() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let native = bench.process();
    let recorded = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        + 5_000;
    let records = bench.path("claude/sessions");
    fs::create_dir_all(&records).unwrap();
    fs::write(
        records.join(format!("{native}.json")),
        json!({"pid": native, "sessionId": CLAUDE, "startedAt": recorded}).to_string(),
    )
    .unwrap();
    let wrapper = bench.process();
    let refused = bench.open(ONE, "claude", wrapper, CLAUDE);
    assert!(
        stderr(&refused).contains(&format!("already open in process {native}")),
        "{}",
        stderr(&refused)
    );
    assert_eq!(bench.count("SELECT count(*) FROM launches"), 0);
    bench.stop(native);
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
}

#[test]
fn a_codex_resume_opens_in_the_directory_codex_recorded() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    bench.thread(CODEX, &work, "Review widgets", 1_800_000_000);
    let wrapper = bench.process();
    let opened = stdout(&bench.open(ONE, "codex", wrapper, CODEX));
    assert_eq!(opened["directory"], json!(work));
    assert_eq!(opened["session"]["session"], format!("codex:{CODEX}"));
}

#[test]
fn an_ending_can_carry_the_start_of_its_client_so_no_one_reads_it_started_and_not_ended() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
    let ended = bench.ok(&[
        "sessions",
        "end",
        "--launch-id",
        ONE,
        "--reason",
        "quit",
        "--client-started-at",
        "2026-12-04T10:00:00Z",
    ]);
    assert_eq!(ended["launch"]["client_started_at"], "2026-12-04T10:00:00Z");
    assert_eq!(ended["session"]["state"], "ended");
}

#[test]
fn ending_a_terminal_keeps_the_session_resumable_and_listed() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
    let ended = bench.ok(&["sessions", "end", "--launch-id", ONE, "--reason", "quit"]);
    assert_eq!(ended["session"]["state"], "ended");
    let mut list = vec!["recover", "--json", "--search="];
    let profiles = bench.profiles();
    list.extend(profiles.iter().map(String::as_str));
    let rows = bench.ok(&list);
    assert_eq!(rows[0]["id"], CLAUDE);
    assert_eq!(rows[0]["interrupted"], false);
    let again = stdout(&bench.open(TWO, "claude", wrapper, CLAUDE));
    assert_eq!(again["session"]["state"], "active");
}

#[test]
fn a_terminal_stopped_by_shutdown_is_listed_as_interrupted() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
    bench.stop(wrapper);
    let mut list = vec!["recover", "--json", "--search="];
    let profiles = bench.profiles();
    list.extend(profiles.iter().map(String::as_str));
    assert_eq!(bench.ok(&list)[0]["interrupted"], true);
}

#[test]
fn claims_are_retired() {
    let bench = Bench::new();
    for command in ["claim", "release", "claims"] {
        assert!(
            bench
                .fail(&["sessions", command, "--session", "claude:x"])
                .contains("unrecognized subcommand")
        );
    }
}

#[test]
fn ending_names_are_checked_and_the_old_closed_still_ends_a_launch() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
    let refused = bench.fail(&["sessions", "end", "--launch-id", ONE, "--reason", "lost"]);
    assert!(refused.contains("not a launch ending"), "{refused}");
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM launches WHERE launch_id='{ONE}' AND ended_at IS NULL"
        )),
        1
    );
    let ended = bench.ok(&["sessions", "end", "--launch-id", ONE, "--reason", "closed"]);
    assert_eq!(ended["launch"]["end_reason"], "closed");
    bench.stop(wrapper);
    let wrapper = bench.process();
    stdout(&bench.open(TWO, "claude", wrapper, CLAUDE));
    let ended = bench.ok(&[
        "sessions",
        "end",
        "--launch-id",
        TWO,
        "--reason",
        "tab-closed",
    ]);
    assert_eq!(ended["launch"]["end_reason"], "tab-closed");
    assert_eq!(ended["session"]["end_reason"], "tab-closed");
}

#[cfg(target_os = "linux")]
#[test]
fn a_launch_records_its_wrappers_boot_and_is_lost_once_the_wrapper_is_killed() {
    use tj_listener::{
        domain::session::ending::{Stop, Tab},
        sqlite::Store,
    };
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    stdout(&bench.open(ONE, "claude", wrapper, CLAUDE));
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM launches l JOIN sessions s ON s.id=l.session
             WHERE l.wrapper_boot_id='{}' AND l.wrapper_start_ticks > 0
             AND s.wrapper_boot_id=l.wrapper_boot_id
             AND s.wrapper_start_ticks=l.wrapper_start_ticks",
            boot.trim()
        )),
        1
    );
    let state = bench.state();
    let launch = || {
        Store::open(&state, &Table)
            .unwrap()
            .launch(ONE.parse().unwrap())
            .unwrap()
            .unwrap()
    };
    assert_eq!(launch().tab(&Table).unwrap(), Some(Tab::Open));
    // A clock stepped by an hour since the launch bound doesn't make it look stopped.
    sql_query(
        "UPDATE launches SET wrapper_started_at=strftime('%Y-%m-%dT%H:%M:%SZ', \
         wrapper_started_at, '-1 hour')",
    )
    .execute(&mut bench.db())
    .unwrap();
    assert_eq!(launch().tab(&Table).unwrap(), Some(Tab::Open));
    // Killed outright, as at a power loss, it records nothing, and reads as lost.
    bench.stop(wrapper);
    assert_eq!(
        launch().tab(&Table).unwrap(),
        Some(Tab::Stopped(Stop::Lost))
    );
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM launches WHERE launch_id='{ONE}' AND ended_at IS NULL"
        )),
        1
    );
    // A process that took its PID is not mistaken for it.
    let reused = bench.process();
    sql_query("UPDATE launches SET wrapper_pid=?")
        .bind::<BigInt, _>(i64::from(reused))
        .execute(&mut bench.db())
        .unwrap();
    assert_eq!(
        launch().tab(&Table).unwrap(),
        Some(Tab::Stopped(Stop::Lost))
    );
}

#[test]
fn recovery_lists_both_hosts_across_directories_and_resolves_exact_ids() {
    let bench = Bench::new();
    let repo = workspace(&bench, "repo");
    assert!(
        Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(&repo)
            .status()
            .unwrap()
            .success()
    );
    let elsewhere = workspace(&bench, "elsewhere");
    bench.transcript(CLAUDE, &repo.join("src"), "Find the widget regression");
    let outside = "019a0000-0000-7000-8000-0000000000b2";
    bench.transcript(outside, &elsewhere, "Unrelated notes");
    let first = bench.thread(CODEX, &repo, "Review widgets", 1_900_000_000);
    let second_id = "019a0000-0000-7000-8000-0000000000c2";
    let second = bench.thread(
        second_id,
        &bench.path("removed"),
        "Old worktree",
        1_700_000_000,
    );
    fs::write(
        bench.path("list.json"),
        json!({"data": [first, second]}).to_string(),
    )
    .unwrap();
    let profiles = bench.profiles();
    let with = |extra: &[&str]| {
        let mut args = vec!["recover"];
        args.extend(extra);
        args.extend(profiles.iter().map(String::as_str));
        args.push("--json");
        args.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let run = |cwd: &Path, args: Vec<String>| {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        stdout(&bench.run(cwd, &args))
    };
    let everything = run(bench.root.path(), with(&["--search="]));
    let ids: Vec<&str> = everything
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 4);
    assert_eq!(ids[0], CODEX);
    assert_eq!(ids[3], second_id);
    assert_eq!(everything[3]["directory_exists"], false);
    let scoped = run(&repo, with(&["--search="]));
    let mut scoped: Vec<&str> = scoped
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    scoped.sort_unstable();
    let mut expected = [CLAUDE, CODEX];
    expected.sort_unstable();
    assert_eq!(scoped, expected);
    let found = run(bench.root.path(), with(&["--search=widget regression"]));
    assert_eq!(found[0]["id"], CLAUDE);
    assert_eq!(found[0]["provider"], "claude");
    let mut resolve = vec!["recover", "--resolve", CODEX];
    resolve.extend(profiles.iter().map(String::as_str));
    let resolved = stdout(&bench.run(&elsewhere, &resolve));
    assert_eq!(
        (resolved["provider"].as_str(), resolved["cwd"].clone()),
        (Some("codex"), json!(repo))
    );
    let mut unknown = vec![
        "recover",
        "--resolve",
        "019a0000-0000-7000-8000-0000000000ff",
    ];
    unknown.extend(profiles.iter().map(String::as_str));
    assert!(stderr(&bench.run(&elsewhere, &unknown)).contains("no session has the ID or the name"));
}

#[test]
fn a_new_codex_launch_binds_its_thread_once_known_and_resumes_by_native_id() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    bench.thread(CODEX, &work, "Review widgets", 1_800_000_000);
    let wrapper = bench.process();
    let pid = wrapper.to_string();
    let mut start = vec![
        "sessions",
        "open",
        "--launch-id",
        FRESH,
        "--host",
        "codex",
        "--wrapper-pid",
        &pid,
        "--cwd",
        work.to_str().unwrap(),
    ];
    let profiles = bench.profiles();
    start.extend(profiles.iter().map(String::as_str));
    let opened = bench.ok(&start);
    assert_eq!(opened["session"], Value::Null);
    let bound = bench.ok(&["sessions", "bind", "--launch-id", FRESH, "--session", CODEX]);
    assert_eq!(bound["session"]["launch_id"], FRESH);
    bench.ok(&[
        "sessions",
        "end",
        "--launch-id",
        FRESH,
        "--reason",
        "closed",
    ]);
    // Binding is idempotent, and the session never moves to another launch this way.
    bench.ok(&["sessions", "bind", "--launch-id", FRESH, "--session", CODEX]);
    let mut other = start.clone();
    other[3] = OTHER;
    bench.ok(&other);
    assert!(
        bench
            .fail(&["sessions", "bind", "--launch-id", OTHER, "--session", CODEX])
            .contains("already bound")
    );
    let resumed = stdout(&bench.open(AGAIN, "codex", wrapper, CODEX));
    assert_eq!(resumed["session"]["launch_id"], AGAIN);
}

#[test]
fn threads_created_through_the_app_server_resolve_exactly() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "handoff");
    bench.thread(CODEX, &work, "Handoff recipient", 1_800_000_000);
    fs::write(bench.path(&format!("app-server-{CODEX}")), "").unwrap();
    let wrapper = bench.process();
    let opened = stdout(&bench.open(ONE, "codex", wrapper, CODEX));
    assert_eq!(opened["directory"], json!(work));
}

// Windows CI did not see the stand-in's command line; that detection is unverified there.
#[cfg(unix)]
#[test]
fn a_plain_codex_terminal_resuming_the_session_is_refused() {
    // The stand-in is visible even to a test binary running in another checkout.
    let held = uuid::Uuid::from_u128(u128::from(std::process::id())).to_string();
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    bench.thread(&held, &work, "Native", 1_800_000_000);
    // A stand-in for `codex resume <id>` started outside TJ.
    let codex = bench.path(&executable("codex-stand-in"));
    std::os::unix::fs::symlink(&bench.fixture, &codex).unwrap();
    let mut native = Command::new(&codex)
        .args(["wait", "resume", &held])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let wrapper = bench.process();
    let refused = bench.open(ONE, "codex", wrapper, &held);
    assert!(
        stderr(&refused).contains(&format!("already open in process {}", native.id())),
        "{}",
        stderr(&refused)
    );
    assert_eq!(bench.count("SELECT count(*) FROM launches"), 0);
    native.kill().unwrap();
    native.wait().unwrap();
    stdout(&bench.open(ONE, "codex", wrapper, &held));
}

#[test]
fn resuming_preserves_previously_refused_launch_history() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    bench.thread(CODEX, &work, "Native", 1_800_000_000);
    let wrapper = bench.process();
    stdout(&bench.open(TJ, "codex", wrapper, CODEX));
    bench.ok(&[
        "sessions",
        "end",
        "--launch-id",
        TJ,
        "--reason",
        "not-started",
    ]);
    let mut db = bench.db();
    sql_query(
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,
            session,ended_at,end_reason)
         SELECT ?1,'codex',cwd,1,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',id,
            '2026-11-10T10:00:00Z','not_started' FROM sessions",
    )
    .bind::<Text, _>(OLD_SPELLING)
    .execute(&mut db)
    .unwrap();
    let opened = stdout(&bench.open(RESUMED, "codex", wrapper, CODEX));
    assert_eq!(opened["session"]["launch_id"], RESUMED);
    assert_eq!(
        bench.count(&format!("SELECT count(*) FROM launches WHERE launch_id='{OLD_SPELLING}' AND end_reason='not_started'")),
        1
    );
}

#[test]
fn recovery_lists_claude_when_codex_history_is_unavailable() {
    let bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let broken = json!([bench.path("missing-codex")]).to_string();
    let claude_profile = bench.path("claude");
    let output = bench.run(
        bench.root.path(),
        &[
            "recover",
            "--json",
            "--search=",
            "--claude-profile",
            claude_profile.to_str().unwrap(),
            "--codex",
            &broken,
        ],
    );
    let rows = stdout(&output);
    assert_eq!(rows[0]["id"], CLAUDE);
    assert!(
        stderr(&output).contains("Codex history is unavailable"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_closing_launch_keeps_its_open_marker_and_an_ended_one_drops_it() {
    use newtype_uuid::TypedUuid;
    use tj_listener::{domain::session::LaunchState, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path(), &Table).unwrap();
    let mut db = super::sql(tmp.path());
    sql_query(
        "INSERT INTO launches(launch_id,host,cwd,wrapper_pid,wrapper_started_at,created_at,
            closing_requested_at,ended_at,end_reason,open)
         VALUES(?1,'codex','/w',1,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',
            '2026-11-08T11:00:00Z',NULL,NULL,1),
               (?2,'codex','/w',2,'2026-11-08T10:00:00Z','2026-11-08T10:00:00Z',
            NULL,'2026-11-08T12:00:00Z','closed',1)",
    )
    .bind::<Text, _>(ONE)
    .bind::<Text, _>(TWO)
    .execute(&mut db)
    .unwrap();
    let mut state = |id: &str| {
        let id: TypedUuid<_> = id.parse().unwrap();
        store.launch(id).unwrap().unwrap().state().clone()
    };
    assert!(matches!(
        state(ONE),
        LaunchState::Closing { open: true, .. }
    ));
    // An ended launch's tab cannot hold its session, whatever its stored marker says.
    let ended = state(TWO);
    assert!(matches!(ended, LaunchState::Ended { .. }));
    assert!(!ended.is_open());
}

fn git(directory: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", stderr(&output));
}

#[test]
fn a_launch_records_the_branch_its_folder_held_when_it_bound_and_keeps_it() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "checkout");
    git(&work, &["init", "--quiet"]);
    git(
        &work,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    let state = bench.state();
    let branch = |launch: &str| {
        dsl::sql::<diesel::sql_types::Nullable<Text>>(
            "SELECT branch FROM launches WHERE launch_id=",
        )
        .bind::<Text, _>(launch)
        .get_result::<Option<String>>(&mut super::sql(&state))
        .unwrap()
    };
    // A new Codex launch binds once its thread is known, on the branch checked out then.
    let wrapper = bench.process();
    let pid = wrapper.to_string();
    let mut start = vec![
        "sessions",
        "open",
        "--launch-id",
        FRESH,
        "--host",
        "codex",
        "--wrapper-pid",
        &pid,
        "--cwd",
        work.to_str().unwrap(),
    ];
    let profiles = bench.profiles();
    start.extend(profiles.iter().map(String::as_str));
    bench.ok(&start);
    assert_eq!(branch(FRESH), None);
    git(&work, &["switch", "--quiet", "-c", "feature/widgets"]);
    let bound = bench.ok(&["sessions", "bind", "--launch-id", FRESH, "--session", CODEX]);
    assert_eq!(bound["session"]["launch_id"], FRESH);
    assert_eq!(branch(FRESH).as_deref(), Some("feature/widgets"));
    // A retried bind keeps the branch recorded first.
    git(&work, &["switch", "--quiet", "-c", "later"]);
    // A tag of the same name makes `--short` answer `heads/later`.
    git(&work, &["tag", "later"]);
    bench.ok(&["sessions", "bind", "--launch-id", FRESH, "--session", CODEX]);
    assert_eq!(branch(FRESH).as_deref(), Some("feature/widgets"));
    // A resume binds as it opens, and a detached `HEAD` holds no branch.
    bench.transcript(CLAUDE, &work, "Fix widgets");
    let claude = bench.process();
    let opened = stdout(&bench.open(ONE, "claude", claude, CLAUDE));
    assert_eq!(opened["launch"]["branch"], "later");
    git(&work, &["switch", "--quiet", "--detach"]);
    bench.stop(claude);
    let again = bench.process();
    stdout(&bench.open(TWO, "claude", again, CLAUDE));
    assert_eq!(branch(TWO), None);
    assert_eq!(branch(ONE).as_deref(), Some("later"));
}
