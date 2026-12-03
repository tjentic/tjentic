use diesel::{
    RunQueryDsl,
    connection::SimpleConnection,
    dsl, sql_query,
    sql_types::{Integer, Text},
    sqlite::SqliteConnection,
};
use serde_json::json;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

use super::{ISSUE, MERGE, PR, SHA, THREAD};

const ITEM: &str = "39b094709f9b4fc697299dc049d8a390";

struct Trial {
    root: TempDir,
    db: SqliteConnection,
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
        Self { root, db }
    }

    fn command(&self, action: &str, mode: &str) -> Command {
        self.command_from(Path::new(env!("CARGO_BIN_EXE_tj-listener")), action, mode)
    }

    fn command_from(&self, program: &Path, action: &str, mode: &str) -> Command {
        let root = self.root.path();
        let mut cmd = Command::new(program);
        cmd.env("PATH", root)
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
        let mut child = self.command(action, mode).spawn().unwrap();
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
    let mut service = trial.pause("serve", "pause-queue", "submitted");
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
    // With no wait left, `ensure` starts no background listener to outlive the test.
    trial
        .db
        .batch_execute("DELETE FROM pr_decisions; DELETE FROM pr_waits; BEGIN EXCLUSIVE")
        .unwrap();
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
    let output = ensure.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_background_listener_outlasts_another_processs_write_transaction() {
    let mut trial = Trial::new("codex");
    let mut service = trial.command("serve", "ok").spawn().unwrap();
    wait_until_asleep(&mut trial);
    trial.db.set_busy_timeout(Duration::from_secs(10));
    trial.db.batch_execute("BEGIN EXCLUSIVE").unwrap();
    // The next poll is fifteen seconds on, and with ten-second waits its second read would
    // end the listener twenty seconds after that.
    thread::sleep(Duration::from_secs(40));
    let stopped = service.try_wait().unwrap();
    trial.db.batch_execute("COMMIT").unwrap();
    service.kill().unwrap();
    service.wait().unwrap();
    assert!(
        stopped.is_none(),
        "the listener exited with the database locked"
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
    let claim = store.begin_submission(&notice).unwrap().unwrap();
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

/// A copy of the listener that a test can replace the way an update replaces the installed one.
#[cfg(unix)]
fn installed_copy(trial: &Trial) -> std::path::PathBuf {
    let folder = trial.root.path().join("installed");
    fs::create_dir(&folder).unwrap();
    let program = folder.join("tj-listener");
    fs::copy(env!("CARGO_BIN_EXE_tj-listener"), &program).unwrap();
    program
}

/// Replace `program` with a new file, as uv does, while a process runs from it.
#[cfg(unix)]
fn replace(program: &Path) {
    let next = program.with_extension("next");
    fs::copy(env!("CARGO_BIN_EXE_tj-listener"), &next).unwrap();
    fs::rename(next, program).unwrap();
}

/// Wait until `serve` has delivered the pending notice, so it is asleep between rounds.
fn wait_until_asleep(trial: &mut Trial) {
    let deadline = Instant::now() + Duration::from_secs(10);
    // The running `serve` can hold the database's write lock when this reads.
    while dsl::sql::<Text>("SELECT delivery FROM pr_decisions")
        .get_result::<String>(&mut trial.db)
        .ok()
        .as_deref()
        != Some("queued")
    {
        assert!(Instant::now() < deadline, "serve never finished its round");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A `serve` that dies with the test, whether or not an assertion fails, together with any
/// successor it started: those run detached, in a process group of their own.
#[cfg(unix)]
struct Serving {
    child: Child,
    state: std::path::PathBuf,
}

#[cfg(unix)]
impl Serving {
    fn start(trial: &Trial, program: &Path) -> Self {
        Self {
            child: trial.command_from(program, "serve", "ok").spawn().unwrap(),
            state: trial.root.path().join("state"),
        }
    }

    fn exits_within(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if self.child.try_wait().unwrap().is_some() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn holds_the_lock(&self) -> bool {
        let lock = fs::File::open(self.state.join("pr-listener.lock")).unwrap();
        matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock))
    }
}

#[cfg(unix)]
impl Drop for Serving {
    fn drop(&mut self) {
        // Neither can fail in a way that matters: the process may already be gone.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = Command::new("pkill").arg("-f").arg(&self.state).status();
    }
}

#[cfg(unix)]
#[test]
fn serve_hands_over_when_asked() {
    let mut trial = Trial::new("codex");
    let program = installed_copy(&trial);
    let state = trial.root.path().join("state");
    let mut first = Serving::start(&trial, &program);
    wait_until_asleep(&mut trial);
    let rounds_before = trial
        .calls()
        .lines()
        .filter(|call| call.starts_with("api"))
        .count();

    replace(&program);
    fs::write(state.join("pr-listener.handover"), "").unwrap();

    assert!(first.exits_within(Duration::from_secs(5)));
    assert!(first.child.wait().unwrap().success());
    assert!(!state.join("pr-listener.handover").exists());
    // The new serve reads the forge in its first round, then holds the lock while it sleeps.
    let deadline = Instant::now() + Duration::from_secs(10);
    while trial
        .calls()
        .lines()
        .filter(|call| call.starts_with("api"))
        .count()
        == rounds_before
    {
        assert!(Instant::now() < deadline, "no new serve started");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(first.holds_the_lock());
}

#[cfg(unix)]
#[test]
fn serve_keeps_serving_when_the_hand_over_fails() {
    let mut trial = Trial::new("codex");
    let program = installed_copy(&trial);
    let mut serve = Serving::start(&trial, &program);
    wait_until_asleep(&mut trial);

    // No program is left to start, so the successor can't spawn.
    fs::remove_file(&program).unwrap();
    fs::write(trial.root.path().join("state/pr-listener.handover"), "").unwrap();

    assert!(!serve.exits_within(Duration::from_millis(3500)));
    assert!(serve.holds_the_lock());
}

#[cfg(unix)]
#[test]
fn serve_stays_without_a_request() {
    let mut trial = Trial::new("codex");
    let program = installed_copy(&trial);
    let request = trial.root.path().join("state/pr-listener.handover");
    // A request left from before this serve started, such as when no listener ran.
    fs::write(&request, "").unwrap();
    thread::sleep(Duration::from_millis(100));
    let mut serve = Serving::start(&trial, &program);
    wait_until_asleep(&mut trial);

    let deadline = Instant::now() + Duration::from_secs(5);
    while request.exists() {
        assert!(Instant::now() < deadline, "the old request was kept");
        thread::sleep(Duration::from_millis(20));
    }
    replace(&program);
    assert!(!serve.exits_within(Duration::from_millis(2500)));
}
