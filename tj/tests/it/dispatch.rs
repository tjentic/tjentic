use diesel::{
    RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{Integer, Text},
    sqlite::SqliteConnection,
};
use serde_json::json;
use std::{
    convert::Infallible,
    env, fs,
    io::{self, BufRead, BufReader},
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

use super::{ISSUE, MERGE, PR, Reaper, SHA, THREAD};

const ITEM: &str = "39b094709f9b4fc697299dc049d8a390";

struct Trial {
    root: TempDir,
    db: SqliteConnection,
}

impl Drop for Trial {
    fn drop(&mut self) {
        drop(Reaper(self.root.path()));
    }
}

impl Trial {
    fn new(host: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let binary = root.path().join(executable("fixture"));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures/codex.rs");
        assert!(
            Command::new("rustc")
                .arg(source)
                .arg("-o")
                .arg(&binary)
                .status()
                .unwrap()
                .success()
        );
        for name in ["codex", "gh", "python"] {
            fs::copy(&binary, root.path().join(executable(name))).unwrap();
        }
        let state = root.path().join("state");
        let init = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
            .arg("--state")
            .arg(&state)
            .arg("init")
            .output()
            .unwrap();
        assert!(
            init.status.success(),
            "{}",
            String::from_utf8_lossy(&init.stderr)
        );
        let mut db = super::sql(&state);
        db.set_busy_timeout(Duration::from_millis(300));
        let directory = root.path().to_str().unwrap();
        sql_query(
            "INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host)
             VALUES(?1,'widget',?2,?3,?3,?4,'[]','assigned',?5)",
        )
        .bind::<Text, _>(ITEM)
        .bind::<Text, _>(THREAD)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(root.path().join(".git").to_str().unwrap())
        .bind::<Text, _>(host)
        .execute(&mut db)
        .unwrap();
        sql_query(
            "INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
             VALUES(?,?,?,?,?,?,?)",
        )
        .bind::<Text, _>(ITEM)
        .bind::<Text, _>(ISSUE)
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(host)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
        sql_query(
            "INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
             VALUES(?,?,?,?,?,?,1,'review','closed without merging','pending')",
        )
        .bind::<Text, _>(ITEM)
        .bind::<Text, _>(PR)
        .bind::<Text, _>(SHA)
        .bind::<Text, _>(host)
        .bind::<Text, _>(directory)
        .bind::<Text, _>(THREAD)
        .execute(&mut db)
        .unwrap();
        let links = json!({
            "totalCount": 1,
            "nodes": [{"url": PR, "headRefOid": SHA, "state": "OPEN", "mergeCommit": null}]
        });
        let forge =
            json!({"data":{"repository":{"issue":{"closedByPullRequestsReferences":links}}}});
        fs::write(root.path().join("forge.json"), forge.to_string()).unwrap();
        // A runtime folder of the trial's own, so a runtime it starts never binds in yours.
        let run = root.path().join("run");
        fs::create_dir(&run).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self { root, db }
    }

    fn command(&self, action: &str, mode: &str) -> Command {
        self.command_from(Path::new(env!("CARGO_BIN_EXE_tj-listener")), action, mode)
    }

    fn command_from(&self, program: &Path, action: &str, mode: &str) -> Command {
        let root = self.root.path();
        let mut cmd = Command::new(program);
        cmd.env("PATH", root)
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("TJ_FIXTURE_DIR", root)
            .env("TJ_FIXTURE_MODE", mode)
            .arg("--state")
            .arg(root.join("state"))
            .arg("--python")
            .arg(root.join(executable("python")))
            .arg(action)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, mode: &str) -> Output {
        self.command("reconcile", mode).output().unwrap()
    }

    fn pause(&self, action: &str, mode: &str, signal: &str) -> Child {
        self.pause_with(self.command(action, mode), signal)
    }

    /// Start `command` and wait until it writes `signal`.
    fn pause_with(&self, mut command: Command, signal: &str) -> Child {
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.root.path().join(signal).exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "listener exited before {signal}"
            );
            assert!(Instant::now() < deadline, "timed out waiting for {signal}");
            thread::sleep(Duration::from_millis(5));
        }
        child
    }

    fn release(&self) {
        fs::write(self.root.path().join("release"), "").unwrap();
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.root.path().join("calls")).unwrap()
    }

    fn queue_calls(&self) -> usize {
        self.calls()
            .lines()
            .filter(|call| call.starts_with("queue "))
            .count()
    }

    fn receipt(&mut self) -> String {
        dsl::sql::<Text>("SELECT delivery FROM pr_decisions")
            .get_result(&mut self.db)
            .unwrap()
    }
}

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

#[test]
fn rejected_codex_wake_leaves_the_notice_pending_without_queueing() {
    let mut trial = Trial::new("codex");
    let output = trial.run("refuse");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("fixture rejected missing project standards")
    );
    let calls = trial.calls();
    assert!(calls.lines().any(|call| call == "app-server daemon start"));
    assert!(calls.lines().any(|call| call
        == format!(
            "-I -m tjentic.watch.preflight {} {ITEM} {THREAD}",
            trial.root.path().join("state").display()
        )));
    assert_eq!(trial.queue_calls(), 0);
    assert_eq!(trial.receipt(), "pending");
}

#[test]
fn a_native_submission_leaves_sqlite_writable_and_only_one_listener_can_send() {
    let mut trial = Trial::new("codex");
    let sender = trial.pause("reconcile", "pause-queue", "submitted");
    let write =
        sql_query("UPDATE items SET last_error='independent writer'").execute(&mut trial.db);
    let mut duplicate = trial.command("reconcile", "ok").spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while duplicate.try_wait().unwrap().is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let reconciled_before_acknowledgement = duplicate.try_wait().unwrap().is_some();
    trial.release();
    assert!(sender.wait_with_output().unwrap().status.success());
    assert!(duplicate.wait_with_output().unwrap().status.success());
    assert!(reconciled_before_acknowledgement);
    assert_eq!(write.unwrap(), 1);
    assert_eq!(trial.queue_calls(), 1);
    assert_eq!(trial.receipt(), "queued");
}

#[test]
fn the_background_service_closes_another_item_while_a_queue_is_blocked() {
    let mut trial = Trial::new("codex");
    trial.db.set_busy_timeout(Duration::from_secs(10));
    trial.db.batch_execute("
        INSERT INTO items SELECT 'second','other',thread,directory,worktree,git_dir,command,phase,NULL,NULL,'claude' FROM items;
        INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
            SELECT 'second',issue,pr,revision,'claude',profile,thread FROM pr_waits;").unwrap();
    // A short grace, so the runtime exits soon after the waits end.
    let mut runtime = trial.command("runtime", "pause-queue");
    runtime.arg("--grace").arg("1");
    let mut service = trial.pause_with(runtime, "submitted");
    let forge = json!({"data":{"repository":{"issue":{"closedByPullRequestsReferences":{
        "totalCount":1,"nodes":[{"url":PR,"headRefOid":SHA,"state":"MERGED","mergeCommit":{"oid":MERGE}}]
    }}}}});
    fs::write(trial.root.path().join("forge.json"), forge.to_string()).unwrap();

    let deadline = Instant::now() + Duration::from_secs(35);
    let closed = loop {
        let closed: bool = dsl::sql::<diesel::sql_types::Bool>(
            "SELECT EXISTS(SELECT 1 FROM pr_decisions WHERE item='second' AND kind='closeout')",
        )
        .get_result(&mut trial.db)
        .unwrap();
        if closed || Instant::now() >= deadline {
            break closed;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let in_flight: String = dsl::sql::<Text>("SELECT delivery FROM pr_decisions WHERE item=")
        .bind::<Text, _>(ITEM)
        .sql(" AND kind='review'")
        .get_result(&mut trial.db)
        .unwrap();
    trial.release();
    if !closed {
        service.kill().unwrap();
    }
    let exit = service.wait_with_output().unwrap();
    assert!(closed, "the sole poller was waiting for the Codex queue");
    assert_eq!(in_flight, "dispatching");
    assert!(
        exit.status.success(),
        "{}",
        String::from_utf8_lossy(&exit.stderr)
    );
    assert_eq!(trial.queue_calls(), 1);
}

#[test]
fn a_definite_spawn_failure_can_be_retried_after_the_executable_is_restored() {
    let mut trial = Trial::new("codex");
    let result = trial.run("remove-codex");
    assert!(!result.status.success());
    assert_eq!(trial.queue_calls(), 0);
    assert_eq!(trial.receipt(), "pending");
    fs::copy(
        trial.root.path().join(executable("fixture")),
        trial.root.path().join(executable("codex")),
    )
    .unwrap();
    assert!(trial.run("ok").status.success());
    assert_eq!(trial.queue_calls(), 1);
    assert_eq!(trial.receipt(), "queued");
}

#[test]
fn a_newer_check_during_preflight_revokes_the_original_revision() {
    let mut trial = Trial::new("codex");
    trial
        .db
        .batch_execute("UPDATE items SET phase='ready'")
        .unwrap();
    sql_query("INSERT INTO deliveries(id,thread,directory,prompt) VALUES('fixture',?,'/fixture','fixture')")
        .bind::<Text, _>(THREAD)
        .execute(&mut trial.db)
        .unwrap();
    let insert = |db: &mut SqliteConnection, attempt: i32, revision: &str| {
        sql_query("INSERT INTO checks(item,attempt,revision,status,exit_code,output,delivery) VALUES(?,?,?,'',0,'','fixture')")
            .bind::<Text, _>(ITEM)
            .bind::<Integer, _>(attempt)
            .bind::<Text, _>(revision)
            .execute(db)
            .unwrap();
    };
    insert(&mut trial.db, 1, SHA);
    let sender = trial.pause("reconcile", "pause-preflight", "preflight");
    insert(&mut trial.db, 2, MERGE);
    trial.release();
    assert!(sender.wait_with_output().unwrap().status.success());
    assert_eq!(trial.queue_calls(), 0);
    assert_eq!(trial.receipt(), "pending");
}

#[test]
fn an_ambiguous_exit_or_crash_after_queue_submission_never_replays_the_message() {
    for crash in [false, true] {
        let mut trial = Trial::new("codex");
        let receipt = if crash {
            let mut sender = trial.pause("reconcile", "pause-queue", "submitted");
            sender.kill().unwrap();
            trial.release();
            assert!(!sender.wait_with_output().unwrap().status.success());
            "dispatching"
        } else {
            assert!(!trial.run("unknown").status.success());
            "uncertain"
        };
        assert_eq!(trial.receipt(), receipt);
        assert!(trial.run("ok").status.success());
        assert_eq!(trial.queue_calls(), 1);
    }
}

#[test]
fn claude_watch_emits_the_existing_json_contract_and_records_the_flushed_notice() {
    let mut trial = Trial::new("claude");
    let root = trial.root.path();
    let output = Command::new(env!("CARGO_BIN_EXE_tj-listener"))
        .arg("--state")
        .arg(root.join("state"))
        .args([
            "watch",
            "--host",
            "claude",
            "--thread",
            THREAD,
            "--once",
            "--profile",
        ])
        .arg(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({"id":1, "item":"widget","pr":PR,"revision":SHA,"reason":"closed without merging","profile":root,"thread":THREAD})
    );
    assert_eq!(trial.receipt(), "emitted");
}

#[test]
fn a_watchs_ensure_outlasts_another_processs_write_transaction() {
    let mut trial = Trial::new("claude");
    trial.db.batch_execute("BEGIN EXCLUSIVE").unwrap();
    let mut ensure = trial
        .command("ensure", "ok")
        .arg("--for-watch")
        .spawn()
        .unwrap();
    // Longer than the ten seconds every other command waits for a lock.
    thread::sleep(Duration::from_secs(12));
    let stopped = ensure.try_wait().unwrap();
    trial.db.batch_execute("COMMIT").unwrap();
    assert!(stopped.is_none(), "ensure exited with the database locked");
    let status = ensure.wait().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn a_watch_waiting_to_write_lets_new_readers_in_between_tries() {
    let trial = Trial::new("claude");
    let state = trial.root.path().join("state");
    let mut reader = super::sql(&state);
    reader
        .batch_execute("BEGIN; SELECT * FROM pr_decisions")
        .unwrap();
    // Its claim can't commit past that reader, and refuses new readers while it tries.
    let watch = trial
        .command("watch", "ok")
        .args([
            "--host",
            "claude",
            "--thread",
            THREAD,
            "--once",
            "--profile",
        ])
        .arg(trial.root.path())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_secs(2));
    // Another process, because `SQLite` shares a read lock among one process's connections.
    let asked = Instant::now();
    let report = trial.command("report", "ok").output().unwrap();
    let waited = asked.elapsed();
    reader.batch_execute("COMMIT").unwrap();
    let output = watch.wait_with_output().unwrap();

    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    // Within the five seconds Python's readers wait.
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn claude_watch_outlasts_another_processs_write_transaction_and_delivers_the_next_event() {
    let mut trial = Trial::new("claude");
    trial.db.set_busy_timeout(Duration::from_secs(5));
    let mut watch = trial
        .command("watch", "ok")
        .args(["--host", "claude", "--thread", THREAD, "--profile"])
        .arg(trial.root.path())
        .spawn()
        .unwrap();
    let mut events = BufReader::new(watch.stdout.take().unwrap()).lines();
    assert!(events.next().unwrap().unwrap().contains(r#""id":1,"#));

    // Exclusive, as a writer is while it commits, so the watch can neither read nor write.
    trial.db.batch_execute("BEGIN EXCLUSIVE;
        INSERT INTO items SELECT 'second','other',thread,directory,worktree,git_dir,command,phase,hold,last_error,host FROM items;
        INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
            SELECT 'second',issue,pr,revision,host,profile,thread FROM pr_waits;
        INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
            SELECT 'second',pr,revision,host,profile,thread,generation,kind,reason,'pending' FROM pr_decisions;").unwrap();
    // Longer than the ten seconds every other command waits for a lock.
    thread::sleep(Duration::from_secs(12));
    let stopped = watch.try_wait().unwrap();
    trial.db.batch_execute("COMMIT").unwrap();
    assert!(
        stopped.is_none(),
        "the watch exited with the database locked"
    );

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(events.next()));
    let next = receiver.recv_timeout(Duration::from_secs(10));
    watch.kill().unwrap();
    watch.wait().unwrap();
    assert!(
        next.unwrap()
            .unwrap()
            .unwrap()
            .contains(r#""item":"other""#)
    );
}

#[test]
fn one_refused_preflight_does_not_starve_another_eligible_notice() {
    let mut trial = Trial::new("codex");
    trial.db.batch_execute("
        INSERT INTO items SELECT 'second','other',thread,directory,worktree,git_dir,command,phase,hold,last_error,host FROM items;
        INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread)
            SELECT 'second',issue,pr,revision,host,profile,thread FROM pr_waits;
        INSERT INTO pr_decisions(item,pr,revision,host,profile,thread,generation,kind,reason,delivery)
            SELECT 'second',pr,revision,host,profile,thread,generation,kind,reason,'pending' FROM pr_decisions;").unwrap();
    trial.run("refuse-one");
    let states: Vec<(String, String)> =
        dsl::sql::<(Text, Text)>("SELECT item,delivery FROM pr_decisions ORDER BY id")
            .load(&mut trial.db)
            .unwrap();
    assert_eq!(
        states,
        [
            (ITEM.into(), "pending".into()),
            ("second".into(), "queued".into())
        ]
    );
    assert_eq!(trial.queue_calls(), 1);
}

#[test]
fn finishing_a_superseded_claim_cannot_acknowledge_a_different_submission() {
    use tj_listener::{
        domain::{delivery::Receipt, owner::Host},
        sqlite::{FinishError, Store},
    };
    let mut trial = Trial::new("codex");
    let mut store = Store::open(&trial.root.path().join("state")).unwrap();
    let notice = store.notices(Host::Codex, None).unwrap().remove(0);
    let claim = store
        .begin_submission(&notice, || Ok::<(), Infallible>(()))
        .unwrap()
        .unwrap();
    trial
        .db
        .batch_execute("UPDATE pr_decisions SET dispatch_token='other-claim'")
        .unwrap();
    assert!(matches!(
        store.finish(
            claim,
            &Ok::<_, tj_listener::domain::delivery::Failure<()>>(Receipt::Queued)
        ),
        Err(FinishError::LostClaim)
    ));
    assert_eq!(trial.receipt(), "dispatching");
}

#[test]
fn a_claim_that_waited_for_a_lock_runs_its_check_again() {
    use tj_listener::{
        domain::owner::Host,
        sqlite::{ClaimError, Store},
    };
    let mut trial = Trial::new("codex");
    let state = trial.root.path().join("state");
    let mut store = Store::open_waiting(&state, Duration::from_secs(30)).unwrap();
    let notice = store.notices(Host::Codex, None).unwrap().remove(0);
    trial.db.batch_execute("BEGIN IMMEDIATE").unwrap();
    let mut checks = 0;

    let claim = store.begin_submission(&notice, || {
        checks += 1;
        // What passed before the wait no longer does.
        if checks == 1 {
            Ok(())
        } else {
            Err(io::Error::other("the settings changed"))
        }
    });

    trial.db.batch_execute("COMMIT").unwrap();
    assert!(matches!(claim, Err(ClaimError::Refused(_))), "{claim:?}");
    assert_eq!(checks, 2);
    assert_eq!(trial.receipt(), "pending");
}

#[test]
fn a_finish_outlasts_another_processs_lock() {
    use tj_listener::{
        domain::{
            delivery::{Failure, Receipt},
            owner::Host,
        },
        sqlite::Store,
    };
    let mut trial = Trial::new("codex");
    let state = trial.root.path().join("state");
    let mut store = Store::open_waiting(&state, Duration::from_secs(30)).unwrap();
    let notice = store.notices(Host::Codex, None).unwrap().remove(0);
    let claim = store
        .begin_submission(&notice, || Ok::<(), Infallible>(()))
        .unwrap()
        .unwrap();
    trial.db.batch_execute("BEGIN EXCLUSIVE").unwrap();

    thread::scope(|scope| {
        let finish = scope.spawn(|| store.finish(claim, &Ok::<_, Failure<()>>(Receipt::Queued)));
        thread::sleep(Duration::from_secs(3));
        let gave_up = finish.is_finished();
        trial.db.batch_execute("COMMIT").unwrap();
        finish.join().unwrap().unwrap();
        assert!(!gave_up, "finish returned with the database locked");
    });

    assert_eq!(trial.receipt(), "queued");
}

#[test]
fn the_runtime_holds_back_a_delivery_while_another_runtime_sends_to_that_session() {
    let mut trial = Trial::new("codex");
    let conversation: String =
        dsl::sql::<Text>("SELECT thread FROM pr_decisions WHERE kind='review'")
            .get_result(&mut trial.db)
            .unwrap();
    let folder = trial.root.path().join("state").join("deliveries");
    fs::create_dir_all(&folder).unwrap();
    // A leaving runtime's poller still sending to that session holds this.
    let sending = fs::File::create(folder.join(format!("codex-{conversation}.lock"))).unwrap();
    sending.lock().unwrap();
    let mut runtime = trial.command("runtime", "ok").spawn().unwrap();

    thread::sleep(Duration::from_secs(3));
    let held_back = trial.queue_calls();
    sending.unlock().unwrap();
    // The next round, at most 15 seconds on, sends it.
    let deadline = Instant::now() + Duration::from_secs(25);
    while trial.queue_calls() == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    let sent = trial.queue_calls();
    runtime.kill().unwrap();
    runtime.wait().unwrap();

    assert_eq!(held_back, 0);
    assert_eq!(sent, 1);
}

#[test]
fn the_runtime_stays_past_its_grace_while_a_wait_remains() {
    let trial = Trial::new("codex");
    let mut runtime = trial.command("runtime", "ok");
    runtime.arg("--grace").arg("1");
    let mut runtime = runtime.spawn().unwrap();

    thread::sleep(Duration::from_secs(4));
    let stayed = runtime.try_wait().unwrap().is_none();
    runtime.kill().unwrap();
    let exit = runtime.wait_with_output().unwrap();

    assert!(stayed, "{}", String::from_utf8_lossy(&exit.stderr));
}

/// `register` saves the wait, then starts the runtime that polls it; when the runtime can't be
/// reached it still succeeds, saying so.
#[cfg(unix)]
#[test]
fn register_starts_the_runtime_or_says_the_saved_wait_may_not_be_polled() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let trial = Trial::new("codex");
    let root = trial.root.path();
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(arguments)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
    let head = git(&["rev-parse", "HEAD"]).trim().to_owned();
    let links = json!({"totalCount": 1, "nodes": [{"url": PR, "headRefOid": head, "state": "OPEN", "mergeCommit": null}]});
    fs::write(
        root.join("forge.json"),
        json!({"data":{"repository":{"issue":{"closedByPullRequestsReferences":links}}}})
            .to_string(),
    )
    .unwrap();
    // The fixtures first, then the real `git`.
    let path = format!("{}:{}", root.display(), env::var("PATH").unwrap());
    let user = fs::metadata(root).unwrap().uid();
    let register = |item: &str, environment: &[(&str, &Path)]| {
        let mut command = trial.command("register", "ok");
        command
            .env("PATH", &path)
            .env_remove("XDG_RUNTIME_DIR")
            .args([
                "--host",
                "codex",
                "--profile",
                root.to_str().unwrap(),
                "--thread",
                "019a0000-0000-7000-8000-0000000000aa",
                "--item",
                item,
                "--issue",
                ISSUE,
                "--directory",
                repo.to_str().unwrap(),
            ]);
        for (name, value) in environment {
            command.env(name, value);
        }
        command.output().unwrap()
    };
    let starts = || {
        fs::read_to_string(root.join("state").join("runtime.log"))
            .unwrap_or_default()
            .matches(" started on ")
            .count()
    };

    // A runtime folder others can open is refused, so no runtime can be reached.
    let open = root.join("open");
    let refused = open.join(format!("tjentic-{user}"));
    fs::create_dir_all(&refused).unwrap();
    fs::set_permissions(&refused, fs::Permissions::from_mode(0o755)).unwrap();
    let warned = register("gadget", &[("TMPDIR", &open)]);
    let private = root.join("private");
    fs::create_dir(&private).unwrap();
    let started = register("gizmo", &[("TMPDIR", &private)]);
    let _ = Command::new("pkill").arg("-f").arg(root).status();

    let text = |output: &Output| String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        warned.status.success(),
        "{}",
        String::from_utf8_lossy(&warned.stderr)
    );
    assert!(
        text(&warned).contains("Registered gadget"),
        "{}",
        text(&warned)
    );
    assert!(
        text(&warned).contains("may not be polled"),
        "{}",
        text(&warned)
    );
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    assert!(
        !text(&started).contains("may not be polled"),
        "{}",
        text(&started)
    );
    assert_eq!(starts(), 1);
}
