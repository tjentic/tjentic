//! Exercises session registration, competing launches, recovery and claims against a scratch
//! store.

use chrono::Utc;
use diesel::{
    RunQueryDsl, dsl, sql_query,
    sql_types::{BigInt, Text},
    sqlite::SqliteConnection,
};
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::{Value, json};
use std::{
    env, fs, iter,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use tj::{
    domain::{
        client::Client,
        session::{EndReason, Handle, Host, Launch, Placement, Session, State, Wrapper},
    },
    processes::Table,
    sqlite::{
        Store,
        sessions::{BindError, Ended, OpenError, Opened},
    },
};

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

/// The session handle of the Claude conversation [`CLAUDE`].
fn claude() -> Handle {
    Handle::new(Client::Claude, CLAUDE.parse().unwrap())
}

/// The session handle of the Codex thread [`CODEX`].
fn codex() -> Handle {
    Handle::new(Client::Codex, CODEX.parse().unwrap())
}

fn launch_id(text: &str) -> TypedUuid<Launch> {
    TypedUuid::from_untyped_uuid(text.parse().unwrap())
}

/// A disposable TJ state directory, native profiles and fixture processes.
pub(crate) struct Bench {
    pub(crate) root: TempDir,
    /// The Codex app server double, named `codex` and found on PATH, and the process that stands in
    /// for launchers and native hosts.
    pub(crate) fixture: PathBuf,
    /// The folder put first on PATH, holding the `codex` a run finds.
    codex: PathBuf,
    children: Vec<Child>,
}

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

fn compile(source: &Path, output: &Path) {
    fs::create_dir_all(output.parent().unwrap()).unwrap();
    assert!(
        Command::new("rustc")
            .args(["--edition", "2024"])
            .arg(source)
            .arg("-o")
            .arg(output)
            .status()
            .unwrap()
            .success()
    );
}

impl Bench {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let codex = root.path().join("bin");
        let fixture = codex.join(executable("codex"));
        fs::create_dir(&codex).unwrap();
        super::stand_in("app_server", &fixture);
        Self {
            root,
            fixture,
            codex,
            children: Vec::new(),
        }
    }

    /// Make the `codex` a run finds one that exits at once, as a broken install does.
    fn break_codex(&mut self) {
        let source = self.path("broken.rs");
        fs::write(&source, "fn main() { std::process::exit(1) }").unwrap();
        self.codex = self.path("broken-bin");
        compile(&source, &self.codex.join(executable("codex")));
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    pub(crate) fn state(&self) -> PathBuf {
        super::state(self.root.path())
    }

    pub(crate) fn db(&self) -> SqliteConnection {
        super::sql(&self.state())
    }

    pub(crate) fn store(&self) -> Store {
        Store::open(&self.state()).unwrap()
    }

    /// `tj` run in `cwd` as from a plain shell, on this bench's folders and with its `codex` first
    /// on PATH.
    pub(crate) fn command(&self, cwd: &Path) -> Command {
        let mut command = super::tj(self.root.path());
        let inherited = env::var_os("PATH").unwrap_or_default();
        command
            .env(
                "PATH",
                env::join_paths(iter::once(self.codex.clone()).chain(env::split_paths(&inherited)))
                    .unwrap(),
            )
            .env("TJ_FIXTURE_DIR", self.root.path())
            .current_dir(cwd);
        command
    }

    pub(crate) fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        self.command(cwd).args(args).output().unwrap()
    }

    /// What `tj` printed to succeed at `args`, run from the bench's root.
    pub(crate) fn ok(&self, args: &[&str]) -> String {
        let output = self.run(self.root.path(), args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// The JSON `tj` printed to succeed at `args`, run from the bench's root.
    pub(crate) fn ok_json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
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

    pub(crate) fn thread(&self, id: &str, cwd: &Path, name: &str, updated: i64) -> Value {
        let thread = json!({
            "id": id, "cwd": cwd, "name": name, "createdAt": updated, "updatedAt": updated
        });
        fs::write(
            self.path(&format!("find-{id}.json")),
            json!({"data": [thread]}).to_string(),
        )
        .unwrap();
        thread
    }

    /// Record a launch as the launcher does: `wrapper` owns a terminal that runs `client` in
    /// `cwd`, resuming `session` when one is given.
    pub(crate) fn open(
        &self,
        launch: &str,
        client: Client,
        wrapper: u32,
        session: Option<Handle>,
        cwd: &Path,
    ) -> Result<Opened, OpenError> {
        let placement = Placement {
            client,
            cwd: cwd.to_path_buf(),
            worktree: None,
            host: None,
            title: None,
            item: None,
            parent: None,
            copy_of: None,
        };
        let wrapper = Wrapper::running(wrapper, &Table)
            .unwrap()
            .expect("the launcher runs");
        let launch = Launch::start(launch_id(launch), placement, wrapper, Utc::now());
        self.store()
            .open_launch(launch, session, &Table, Utc::now())
    }

    /// Record the session a launch started once its id was known.
    pub(crate) fn bind(&self, launch: &str, session: Handle) -> Result<Session, BindError> {
        self.store().bind_launch(launch_id(launch), session, &Table)
    }

    /// Record that a launch's terminal finished.
    pub(crate) fn end(&self, launch: &str, reason: &str) -> Ended {
        self.store()
            .end_launch(
                launch_id(launch),
                &EndReason::parse(reason).unwrap(),
                Utc::now(),
            )
            .unwrap()
    }

    /// `tj recover SESSION`, which opens the saved conversation in a TJ terminal.
    pub(crate) fn resume(&self, session: &str) -> Output {
        self.run(self.root.path(), &["recover", session])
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

fn text(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn json(output: &Output) -> Value {
    serde_json::from_str(&text(output)).unwrap()
}

fn workspace(bench: &Bench, name: &str) -> PathBuf {
    let directory = bench.path(name);
    fs::create_dir_all(&directory).unwrap();
    directory.canonicalize().unwrap()
}

#[test]
fn the_store_preserves_the_host_when_a_launch_binds_to_a_session() {
    let bench = Bench::new();
    let wrapper = Wrapper::running(std::process::id(), &Table)
        .unwrap()
        .unwrap();
    for (id, session, kind) in [(ONE, claude(), "kitty"), (TWO, codex(), "t3")] {
        let host = Host::new(kind, Some("same-id")).unwrap();
        let placement = Placement {
            client: session.client(),
            cwd: bench.root.path().to_owned(),
            worktree: None,
            host: Some(host.clone()),
            title: None,
            item: None,
            parent: None,
            copy_of: None,
        };
        let launch = Launch::start(launch_id(id), placement, wrapper, Utc::now());
        bench
            .store()
            .open_launch(launch, None, &Table, Utc::now())
            .unwrap();
        assert_eq!(bench.bind(id, session).unwrap().host(), Some(&host));
        let reloaded = bench.store().session(session).unwrap().unwrap();
        assert_eq!(reloaded.host(), Some(&host));
    }
}

#[test]
fn a_conversation_stays_with_the_tab_that_had_it_when_another_could_not_open_it() {
    for (ended, stays) in [("not-started", true), ("closed", false)] {
        let mut bench = Bench::new();
        let work = workspace(&bench, "work");
        let [tab, other] = [bench.process(), bench.process()];
        for (launch, process, reason) in [(ONE, tab, "closed"), (TWO, other, ended)] {
            bench
                .open(launch, Client::Claude, process, Some(claude()), &work)
                .unwrap();
            bench.end(launch, reason);
        }
        let had = [tab, other].map(|process| {
            let tab = Wrapper::running(process, &Table).unwrap().unwrap();
            bench.store().had(tab).unwrap() == [claude()]
        });
        assert_eq!(had, [stays, !stays], "after one that ended as {ended}");
    }
}

#[test]
fn a_live_tj_terminal_refuses_a_second_resume_and_a_stopped_one_hands_over_its_claims() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    let shown = work.display().to_string();
    let session = claude().to_string();
    let first = bench.process();
    let opened = bench
        .open(ONE, Client::Claude, first, Some(claude()), &work)
        .unwrap();
    assert_eq!(opened.launch.placement().cwd, work);
    assert_eq!(opened.session.unwrap().launch(), Some(launch_id(ONE)));
    let claimed = bench.ok(&[
        "sessions",
        "claim",
        "--session",
        &session,
        "--launch-id",
        ONE,
        "--path",
        &shown,
    ]);
    assert!(claimed.contains(&shown), "{claimed}");
    let linked = bench.ok(&[
        "sessions",
        "link",
        "--session",
        &session,
        "--item",
        ITEM,
        "--role",
        "reviewer",
    ]);
    assert!(linked.contains("reviewer"), "{linked}");

    let second = bench.process();
    let refused = bench
        .open(TWO, Client::Claude, second, Some(claude()), &work)
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains(&format!("already open in TJ process {first}")),
        "{refused}"
    );
    assert_eq!(
        bench.count(&format!(
            "SELECT count(*) FROM launches WHERE launch_id='{TWO}'"
        )),
        0
    );

    bench.stop(first);
    let moved = bench
        .open(TWO, Client::Claude, second, Some(claude()), &work)
        .unwrap()
        .session
        .unwrap();
    assert_eq!(moved.launch(), Some(launch_id(TWO)));
    assert_eq!(moved.wrapper().map(Wrapper::pid), Some(second));
    assert_eq!(moved.links()[0].role().as_str(), "reviewer");
    let owned = |launch: &str| {
        bench
            .ok(&[
                "sessions",
                "claims",
                "--session",
                &session,
                "--launch-id",
                launch,
            ])
            .contains(&shown)
    };
    assert_eq!((owned(ONE), owned(TWO)), (false, true));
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
    let retried = bench
        .open(TWO, Client::Claude, second, Some(claude()), &work)
        .unwrap();
    assert_eq!(retried.launch.id(), launch_id(TWO));
    let other = bench.process();
    let conflict = bench
        .open(TWO, Client::Claude, other, Some(claude()), &work)
        .unwrap_err();
    assert!(
        conflict.to_string().contains("already recorded"),
        "{conflict}"
    );
}

#[test]
fn the_sessions_an_update_leaves_behind_are_named_until_each_is_restarted() {
    let mut bench = Bench::new();
    let root = bench.root.path().to_path_buf();
    let _reaper = super::Reaper(&root);
    let work = workspace(&bench, "work");
    let (claude_tj, codex_tj, ended_tj) = (bench.process(), bench.process(), bench.process());
    bench
        .open(ONE, Client::Claude, claude_tj, Some(claude()), &work)
        .unwrap();
    bench
        .open(TWO, Client::Codex, codex_tj, None, &work)
        .unwrap();
    bench
        .open(
            "33333333-3333-4333-8333-333333333333",
            Client::Codex,
            ended_tj,
            Some(codex()),
            &work,
        )
        .unwrap();
    bench.stop(ended_tj);
    super::stores::outdate(&bench.state());

    let updated = bench.run(bench.root.path(), &["sessions", "items"]);

    text(&updated);
    let recover = format!("tj recover {CLAUDE}");
    let new_codex = format!("a new Codex session in {}", work.display());
    let said = stderr(&updated);
    assert!(said.contains("2 open sessions"), "{said}");
    let listed = bench.ok(&["sessions", "outdated"]);
    for list in [&said, &listed] {
        assert!(list.contains(&recover), "{list}");
        assert!(list.contains(&new_codex), "{list}");
        assert!(!list.contains(CODEX), "{list}");
    }

    bench.stop(claude_tj);
    let restarted = bench.process();
    bench
        .open(
            "44444444-4444-4444-8444-444444444444",
            Client::Claude,
            restarted,
            Some(claude()),
            &work,
        )
        .unwrap();
    let listed = bench.ok(&["sessions", "outdated"]);
    assert!(!listed.contains(&recover), "{listed}");
    assert!(listed.contains(&new_codex), "{listed}");
    bench.stop(codex_tj);
    let listed = bench.ok(&["sessions", "outdated"]);
    assert!(!listed.contains("Codex"), "{listed}");
}

#[test]
fn concurrent_resumes_of_one_session_bind_exactly_one_terminal() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    let wrappers: Vec<u32> = (0..6).map(|_| bench.process()).collect();
    let outcomes: Vec<Result<(), String>> = thread::scope(|scope| {
        let runs: Vec<_> = wrappers
            .iter()
            .enumerate()
            .map(|(index, pid)| {
                let (bench, work) = (&bench, &work);
                scope.spawn(move || {
                    bench
                        .open(
                            &format!("019a0000-0000-7000-8000-0000000000b{index}"),
                            Client::Claude,
                            *pid,
                            Some(claude()),
                            work,
                        )
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
            })
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let won = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    assert_eq!(won, 1, "{outcomes:?}");
    for refused in outcomes.iter().filter_map(|outcome| outcome.as_ref().err()) {
        assert!(refused.contains("already open in TJ process"), "{refused}");
    }
    assert_eq!(bench.count("SELECT count(*) FROM launches"), 1);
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
    let refused = bench.resume(CLAUDE);
    assert!(
        stderr(&refused).contains(&format!("Claude Code process {native} has it open")),
        "{}",
        stderr(&refused)
    );
    // Refused before TJ opened its store, so nothing was launched.
    assert!(!super::store_file(&bench.state()).exists());
    bench.stop(native);
}

#[test]
fn a_codex_session_a_plain_codex_terminal_has_open_is_refused() {
    let bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.thread(CODEX, &work, "Fix the parser", 1_800_000_000);
    // `codex resume <id>` in another terminal: a process named codex that names the thread.
    let mut holder = Command::new(&bench.fixture)
        .args(["wait", CODEX])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();

    let refused = bench.resume(CODEX);

    holder.kill().unwrap();
    holder.wait().unwrap();
    assert!(
        stderr(&refused).contains(&format!("Codex process {} has it open", holder.id())),
        "{}",
        stderr(&refused)
    );
    // Refused before TJ opened its store, so nothing was launched.
    assert!(!super::store_file(&bench.state()).exists());
}

#[test]
fn ending_a_terminal_keeps_the_session_resumable_and_listed() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    bench
        .open(ONE, Client::Claude, wrapper, Some(claude()), &work)
        .unwrap();
    let ended = bench.end(ONE, "closed");
    assert!(matches!(
        ended.session.unwrap().state(),
        State::Ended { .. }
    ));
    let rows = bench.ok_json(&["recover", "--json"]);
    assert_eq!(rows[0]["id"], CLAUDE);
    assert_eq!(rows[0]["interrupted"], false);
    let again = bench
        .open(TWO, Client::Claude, wrapper, Some(claude()), &work)
        .unwrap();
    assert_eq!(again.session.unwrap().state(), &State::Active);
}

#[test]
fn a_terminal_stopped_by_shutdown_is_listed_as_interrupted() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let wrapper = bench.process();
    bench
        .open(ONE, Client::Claude, wrapper, Some(claude()), &work)
        .unwrap();
    bench.stop(wrapper);
    assert_eq!(
        bench.ok_json(&["recover", "--json"])[0]["interrupted"],
        true
    );
}

#[test]
fn claims_require_the_exact_active_binding_and_resist_competitors() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "work");
    let other_work = workspace(&bench, "other");
    let path = work.to_str().unwrap();
    let second = "019a0000-0000-7000-8000-0000000000b2";
    let one = bench.process();
    let two = bench.process();
    bench
        .open(ONE, Client::Claude, one, Some(claude()), &work)
        .unwrap();
    let rival_handle = Handle::new(Client::Claude, second.parse().unwrap());
    bench
        .open(TWO, Client::Claude, two, Some(rival_handle), &other_work)
        .unwrap();
    let owner = claude().to_string();
    let rival = rival_handle.to_string();
    // Unmanaged or foreign launch bindings cannot claim for this session.
    for launch in [None, Some(TWO)] {
        let mut args = vec!["sessions", "claim", "--session", &owner, "--path", path];
        if let Some(launch) = launch {
            args.extend(["--launch-id", launch]);
        }
        assert!(bench.fail(&args).contains("does not match"));
    }
    bench.ok(&[
        "sessions",
        "claim",
        "--session",
        &owner,
        "--launch-id",
        ONE,
        "--path",
        path,
    ]);
    let repeat = bench.ok(&[
        "sessions",
        "claim",
        "--session",
        &owner,
        "--launch-id",
        ONE,
        "--path",
        path,
    ]);
    assert!(repeat.contains(path), "{repeat}");
    assert!(
        bench
            .fail(&[
                "sessions",
                "claim",
                "--session",
                &rival,
                "--launch-id",
                TWO,
                "--path",
                path
            ])
            .contains("is owned by")
    );
    assert!(
        bench
            .fail(&[
                "sessions",
                "release",
                "--session",
                &rival,
                "--launch-id",
                TWO,
                "--path",
                path
            ])
            .contains("is owned by")
    );
    // Ending keeps ownership; only the owner releases it, even after the directory is gone.
    bench.end(ONE, "closed");
    fs::remove_dir(&work).unwrap();
    bench.ok(&[
        "sessions",
        "release",
        "--session",
        &owner,
        "--launch-id",
        ONE,
        "--path",
        path,
    ]);
    bench.ok(&[
        "sessions",
        "release",
        "--session",
        &owner,
        "--launch-id",
        ONE,
        "--path",
        path,
    ]);
    assert_eq!(bench.count("SELECT count(*) FROM worktree_claims"), 0);
}

#[test]
fn linking_a_saved_conversation_records_it_and_lists_it_under_the_item() {
    let bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let session = claude().to_string();

    let linked = bench.ok(&["sessions", "link", "--session", &session, "--item", ITEM]);
    assert!(
        linked.contains(&session) && linked.contains("as owner"),
        "{linked}"
    );

    let shown = bench.ok(&["sessions", "show", &session]);
    for expected in [
        session.as_str(),
        work.to_str().unwrap(),
        "active",
        "as owner",
    ] {
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    let items = bench.ok(&["sessions", "items"]);
    assert!(
        items.contains(&session) && items.contains("owner"),
        "{items}"
    );
    let on_item = bench.ok(&["sessions", "linked", "--item", ITEM]);
    for expected in [session.as_str(), work.to_str().unwrap(), "owner", "active"] {
        assert!(on_item.contains(expected), "{expected}: {on_item}");
    }
    let claims = bench.ok(&["sessions", "claims", "--session", &session]);
    assert!(claims.contains("no worktree is claimed"), "{claims}");
}

#[test]
fn linking_a_session_no_client_saved_is_refused() {
    let bench = Bench::new();
    let unknown = format!("claude:{}", "019a0000-0000-7000-8000-0000000000ff");

    let refused = bench.fail(&["sessions", "link", "--session", &unknown, "--item", ITEM]);

    assert!(
        refused.contains("neither recorded nor saved by its client"),
        "{refused}"
    );
}

#[test]
fn recovery_scopes_to_the_directory_s_project_when_an_inherited_git_dir_names_another() {
    let bench = Bench::new();
    let repo = workspace(&bench, "repo");
    let other = workspace(&bench, "other");
    for folder in [&repo, &other] {
        assert!(
            Command::new("git")
                .arg("init")
                .arg("-q")
                .arg(folder)
                .status()
                .unwrap()
                .success()
        );
    }
    bench.transcript(CLAUDE, &repo, "Find the widget regression");
    let outside = "019a0000-0000-7000-8000-0000000000b2";
    bench.transcript(outside, &other, "Unrelated notes");
    fs::write(bench.path("list.json"), json!({"data": []}).to_string()).unwrap();

    // As inside a Git hook of the other repository.
    let output = bench
        .command(&repo)
        .args(["recover", "--json"])
        .env("GIT_DIR", other.join(".git"))
        .output()
        .unwrap();

    let found = json(&output);
    let ids: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [CLAUDE]);
}

#[test]
fn recovery_lists_both_clients_across_directories() {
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
    let run = |cwd: &Path, args: &[&str]| {
        let mut all = vec!["recover"];
        all.extend(args);
        all.push("--json");
        json(&bench.run(cwd, &all))
    };
    // Outside Git, the scope is the folder and everything under it.
    let everything = run(bench.root.path(), &[]);
    let ids: Vec<&str> = everything
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert_eq!(ids[0], CODEX);
    assert_eq!(ids[3], second_id);
    assert_eq!(everything[3]["directory_exists"], false);
    // Inside a repository, it is the repository's project.
    let scoped = run(&repo, &[]);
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
    let found = run(bench.root.path(), &["--search", "widget regression"]);
    assert_eq!(found[0]["id"], CLAUDE);
    assert_eq!(found[0]["provider"], "claude");
}

#[test]
fn a_resume_is_refused_for_a_gone_folder_or_an_unknown_session_saying_why() {
    let bench = Bench::new();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    std::fs::remove_dir_all(&work).unwrap();

    let gone = bench.fail(&["recover", CLAUDE]);
    let unknown = bench.fail(&["recover", "00000000-0000-4000-8000-000000000000"]);

    assert!(gone.contains("is gone"), "{gone}");
    assert!(
        unknown.contains("no saved Claude or Codex session"),
        "{unknown}"
    );
}

#[test]
fn a_new_codex_launch_binds_its_thread_once_known_and_resumes_by_native_id() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    let wrapper = bench.process();
    let opened = bench
        .open(FRESH, Client::Codex, wrapper, None, &work)
        .unwrap();
    assert!(opened.session.is_none());
    let bound = bench.bind(FRESH, codex()).unwrap();
    assert_eq!(bound.launch(), Some(launch_id(FRESH)));
    bench.end(FRESH, "closed");
    // Binding is idempotent, and the session never moves to another launch this way.
    bench.bind(FRESH, codex()).unwrap();
    bench
        .open(OTHER, Client::Codex, wrapper, None, &work)
        .unwrap();
    let refused = bench.bind(OTHER, codex()).unwrap_err();
    assert!(refused.to_string().contains("already bound"), "{refused}");
    let resumed = bench
        .open(AGAIN, Client::Codex, wrapper, Some(codex()), &work)
        .unwrap();
    assert_eq!(resumed.session.unwrap().launch(), Some(launch_id(AGAIN)));
}

#[test]
fn threads_created_through_the_app_server_resolve_exactly() {
    let bench = Bench::new();
    let work = workspace(&bench, "handoff");
    bench.thread(CODEX, &work, "Handoff recipient", 1_800_000_000);
    fs::write(bench.path(&format!("app-server-{CODEX}")), "").unwrap();
    let session = codex().to_string();

    bench.ok(&["sessions", "link", "--session", &session, "--item", ITEM]);

    let shown = bench.ok(&["sessions", "show", &session]);
    assert!(shown.contains(work.to_str().unwrap()), "{shown}");
}

#[test]
fn resuming_preserves_previously_refused_launch_history() {
    let mut bench = Bench::new();
    let work = workspace(&bench, "codex-work");
    let wrapper = bench.process();
    bench
        .open(TJ, Client::Codex, wrapper, Some(codex()), &work)
        .unwrap();
    bench.end(TJ, "not-started");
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
    let opened = bench
        .open(RESUMED, Client::Codex, wrapper, Some(codex()), &work)
        .unwrap();
    assert_eq!(opened.session.unwrap().launch(), Some(launch_id(RESUMED)));
    assert_eq!(
        bench.count(&format!("SELECT count(*) FROM launches WHERE launch_id='{OLD_SPELLING}' AND end_reason='not_started'")),
        1
    );
}

#[test]
fn recovery_lists_claude_when_codex_history_is_unavailable() {
    let mut bench = Bench::new();
    bench.break_codex();
    let work = workspace(&bench, "work");
    bench.transcript(CLAUDE, &work, "Fix the parser");
    let output = bench.run(bench.root.path(), &["recover", "--json"]);
    let rows = json(&output);
    assert_eq!(rows[0]["id"], CLAUDE);
    assert!(
        stderr(&output).contains("Codex history is unavailable"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_default_listing_never_resumes_and_prints_titles_without_control_characters() {
    let bench = Bench::new();
    let work = workspace(&bench, "gone");
    bench.transcript(CLAUDE, &work, "Fix\u{1b}[31m the\u{7}\nparser");
    fs::remove_dir(&work).unwrap();

    let output = bench.run(bench.root.path(), &["recover"]);

    let listing = text(&output);
    assert!(
        !listing.contains('\u{1b}') && !listing.contains('\u{7}'),
        "{listing:?}"
    );
    assert!(listing.contains("Fix [31m the parser"), "{listing:?}");
    assert!(listing.contains(CLAUDE), "{listing:?}");
    assert!(listing.contains("[directory missing]"), "{listing:?}");
    assert!(
        listing.contains("Resume one with tj recover SESSION_ID"),
        "{listing:?}"
    );
}

#[test]
fn a_closing_launch_keeps_its_open_marker_and_an_ended_one_drops_it() {
    use newtype_uuid::TypedUuid;
    use tj::{domain::session::LaunchState, sqlite::Store};
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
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
    assert!(matches!(state(ONE), LaunchState::Closing { .. }));
    // An ended launch's tab cannot hold its session, whatever its stored marker says.
    let ended = state(TWO);
    assert!(matches!(ended, LaunchState::Ended { .. }));
    assert!(!ended.is_open());
}
