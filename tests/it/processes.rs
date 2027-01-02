//! Process groups: a session process starting a dummy client, and ending it and everything it
//! started however the session ends, against real processes.
//!
//! The session process is this test binary run again as [`session_process`], with
//! [`SESSION`] naming a folder that holds its client's script.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;
use tj::{
    domain::session::Wrapper,
    processes::{
        Table,
        child::{Child, Seat, Waited},
        ending::end,
        signals::{Endings, Work},
    },
    sqlite::Store,
};

use super::{Reaper, scratch, state};

/// The variable naming a session process's folder.
const SESSION: &str = "IT_SESSION";

/// How long the cases' groups have to end: the 5-second grace, and a second for the `SIGKILL`.
const ENDED_WITHIN: Duration = Duration::from_secs(6);

/// How long a session process has to start its client and record its group.
const READY_WITHIN: Duration = Duration::from_mins(1);

/// A session process the cases start: this binary running [`session_process`] alone.
fn session_command(folder: &Path) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "processes::session_process",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(SESSION, folder);
    scratch(&mut command, folder);
    command
}

/// What the session process the cases start does: start the client the folder's `script`
/// describes, in a group of its own, at the terminal when the folder holds `foreground`, record
/// the group in the folder's `state`, connect to that state folder's runtime when the folder
/// holds `runtime`, and write `ready` with the group's ID. Then wait for the client to exit, or
/// for a signal to end, end its group either way, and forget the group. Not a case.
#[test]
#[ignore = "the session process the other cases start, not a case of its own"]
fn session_process() {
    let Some(folder) = env::var_os(SESSION).map(PathBuf::from) else {
        return;
    };
    let endings = Endings::take(Work::Client, |_| false).unwrap();
    let mut store = Store::open(&state(&folder)).unwrap();
    let me = Wrapper::running(process::id(), &Table).unwrap().unwrap();
    #[cfg(unix)]
    let _link = folder
        .join("runtime")
        .exists()
        .then(|| unix::connect(&folder));
    let seat = if folder.join("foreground").exists() {
        Seat::Terminal
    } else {
        Seat::Apart
    };
    #[cfg(unix)]
    if seat == Seat::Terminal {
        fs::write(folder.join("before"), unix::settings()).unwrap();
    }
    let mut child = Child::start(client(&folder), seat).unwrap();
    let group = child.group();
    store.record_group(me, group).unwrap();
    fs::write(folder.join("ready"), group.leader().to_string()).unwrap();
    while child.wait_for(Duration::from_mins(1), &endings).unwrap() == Waited::Running {}
    end(vec![child]).unwrap();
    store.forget_group(group).unwrap();
    #[cfg(unix)]
    if seat == Seat::Terminal {
        fs::write(folder.join("holder"), unix::holder()).unwrap();
        fs::write(folder.join("after"), unix::settings()).unwrap();
    }
}

/// The client the folder's `script` describes, run in the folder.
fn client(folder: &Path) -> Command {
    let script = fs::read_to_string(folder.join("script")).unwrap();
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("sh");
        command.arg("-c").arg(script);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-Command", &script]);
        command
    };
    command.current_dir(folder);
    command
}

/// A session process's folder, with its client's script.
struct Session {
    root: TempDir,
}

impl Session {
    fn new(script: &str) -> Self {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join("script"), script).unwrap();
        fs::create_dir_all(state(root.path())).unwrap();
        Self { root }
    }

    fn folder(&self) -> &Path {
        self.root.path()
    }

    /// Wait for the session process to have written `name`, holding at least `lines` lines.
    fn wait_for(&self, name: &str, lines: usize) -> String {
        let deadline = Instant::now() + READY_WITHIN;
        loop {
            if let Ok(text) = fs::read_to_string(self.folder().join(name))
                && text.lines().count() >= lines
            {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "no {name} within {READY_WITHIN:?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// The processes the client wrote to `pids`, once `count` of them have, as running now.
    fn started(&self, count: usize) -> Vec<Wrapper> {
        self.wait_for("ready", 1);
        self.wait_for("pids", count)
            .lines()
            .map(|line| {
                let pid = line.trim().parse().unwrap();
                Wrapper::running(pid, &Table)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{pid} isn't running"))
            })
            .collect()
    }

    /// The groups recorded in its store.
    #[cfg(unix)]
    fn recorded(&self) -> usize {
        Store::open(&state(self.folder()))
            .unwrap()
            .groups()
            .unwrap()
            .len()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Its runtime and anything left are detached, so end each.
        drop(Reaper(self.root.path()));
    }
}

/// Wait until none of `processes` runs, failing when one still does after `within`.
fn all_end(processes: &[Wrapper], within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        let left: Vec<u32> = processes
            .iter()
            .filter(|process| process.is_running(&Table).unwrap())
            .map(|process| process.pid())
            .collect();
        if left.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{left:?} still ran {within:?} later"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(unix)]
mod unix {
    use std::{
        ffi::OsString,
        os::unix::{fs::MetadataExt, process::CommandExt as _},
        process::Stdio,
    };
    #[cfg(target_os = "linux")]
    use std::{
        io::BufRead as _,
        sync::atomic::{AtomicBool, Ordering},
    };

    use nix::{
        sys::signal::{Signal, kill, killpg},
        unistd::{Pid, getpgid, getpgrp, tcgetpgrp},
    };
    use process_wrap::std::{CommandWrap, ProcessSession};
    use tj::{
        domain::session::{Group, ports::Processes as _},
        ipc::{
            endpoint::Endpoint,
            link::{Connector, Link},
        },
        processes::ending::{EndError, Ended},
    };

    use super::*;

    /// Connect this session process to its state folder's runtime, starting one, in the
    /// runtime folder its environment names.
    pub(super) fn connect(folder: &Path) -> (tokio::runtime::Runtime, Link) {
        let state = fs::canonicalize(state(folder)).unwrap();
        let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap());
        let user = fs::metadata(folder).unwrap().uid();
        let endpoint = Endpoint::locate(Some(&runtime), &env::temp_dir(), user, &state).unwrap();
        let arguments: Vec<OsString> = vec!["runtime".into()];
        let connector = Connector::new(
            endpoint,
            PathBuf::from(env!("CARGO_BIN_EXE_tj")),
            arguments,
            state,
        );
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let link = tokio.block_on(connector.connect(None)).unwrap();
        (tokio, link)
    }

    /// The terminal's settings, as `stty -g` prints them.
    pub(super) fn settings() -> String {
        let output = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    /// Whether this process's group holds the terminal's foreground.
    pub(super) fn holder() -> &'static str {
        if tcgetpgrp(std::io::stdin()).is_ok_and(|group| group == getpgrp()) {
            "tj"
        } else {
            "another"
        }
    }

    fn signal(process: &std::process::Child, signal: Signal) {
        kill(Pid::from_raw(i32::try_from(process.id()).unwrap()), signal).unwrap();
    }

    /// Whether `pid` is stopped, as `ps` shows it.
    fn stopped(pid: u32) -> bool {
        let output = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .starts_with('T')
    }

    /// The parent of `pid`, as `ps` shows it.
    fn parent(pid: u32) -> u32 {
        let output = Command::new("ps")
            .args(["-o", "ppid=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .unwrap()
    }

    /// A client that starts two grandchildren in its group and waits.
    const TWO_GRANDCHILDREN: &str =
        "sleep 600 & echo $! >> pids; sleep 600 & echo $! >> pids; echo $$ >> pids; wait";

    #[test]
    fn ending_a_session_process_ends_its_client_and_grandchildren() {
        let session = Session::new(TWO_GRANDCHILDREN);
        let mut tj = session_command(session.folder()).spawn().unwrap();
        let started = session.started(3);
        let asked = Instant::now();
        signal(&tj, Signal::SIGTERM);
        all_end(&started, ENDED_WITHIN);
        assert!(asked.elapsed() < ENDED_WITHIN);
        assert!(tj.wait().unwrap().success());
        assert_eq!(session.recorded(), 0);
    }

    #[test]
    fn a_client_that_exits_leaves_nothing_it_started_running() {
        let session = Session::new("sleep 600 & echo $! >> pids; sleep 1");
        let mut tj = session_command(session.folder()).spawn().unwrap();
        let started = session.started(1);
        all_end(&started, Duration::from_secs(1) + ENDED_WITHIN);
        assert!(tj.wait().unwrap().success());
        assert_eq!(session.recorded(), 0);
    }

    #[test]
    fn a_recorded_group_whose_leader_s_id_is_another_process_s_is_left_alone() {
        // A process leading a group of its own, with a child in it, under a recorded ID.
        let mut stranger = Command::new("sh")
            .args(["-c", "sleep 600 & wait"])
            .process_group(0)
            .spawn()
            .unwrap();
        let held = Wrapper::running(stranger.id(), &Table).unwrap().unwrap();
        let booted = Table.booted_at().unwrap();
        for group in [
            // A session's client that had the ID before the stranger.
            Group::new(
                held.pid(),
                held.started_at() - chrono::TimeDelta::minutes(5),
                None,
            ),
            // A row left from before the machine last booted.
            Group::new(held.pid(), booted - chrono::TimeDelta::hours(1), None),
        ] {
            let ended = Table.end(vec![group], booted);
            assert!(matches!(ended[..], [Ok(Ended::Gone)]), "{ended:?}");
            assert!(held.is_running(&Table).unwrap());
        }
        assert!(Table.started_at(held.pid()).unwrap().is_some());
        stranger.kill().unwrap();
        stranger.wait().unwrap();
        let _ = killpg(
            Pid::from_raw(i32::try_from(held.pid()).unwrap()),
            Signal::SIGKILL,
        );
    }

    #[test]
    fn a_recorded_group_whose_leader_has_gone_is_signalled_only_in_its_session() {
        // A group whose leader exited, leaving a member, in a session of its own.
        let leader = CommandWrap::with_new("sh", |command| {
            command
                .args(["-c", "sleep 600 >/dev/null 2>&1 & echo $!"])
                .stdout(Stdio::piped());
        })
        .wrap(ProcessSession)
        .spawn()
        .unwrap()
        .wait_with_output()
        .unwrap();
        let member: u32 = String::from_utf8(leader.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let member = Wrapper::running(member, &Table).unwrap().unwrap();
        let id = u32::try_from(
            getpgid(Some(Pid::from_raw(i32::try_from(member.pid()).unwrap())))
                .unwrap()
                .as_raw(),
        )
        .unwrap();
        let since = member.started_at() - chrono::TimeDelta::seconds(1);
        let booted = Table.booted_at().unwrap();
        let elsewhere = Group::new(id, since, Some(id + 1));
        assert!(matches!(
            Table.end(vec![elsewhere], booted)[..],
            [Ok(Ended::Gone)]
        ));
        assert!(member.is_running(&Table).unwrap());
        let ours = Group::new(id, since, Some(id));
        assert!(matches!(
            Table.end(vec![ours], booted)[..],
            [Ok(Ended::Terminated | Ended::Killed)]
        ));
        all_end(&[member], ENDED_WITHIN);
    }

    #[test]
    fn a_recorded_group_whose_id_no_process_can_have_is_not_reported_gone() {
        let group = Group::new(u32::MAX, chrono::Utc::now(), None);
        let ended = Table.end(vec![group], Table.booted_at().unwrap());
        assert!(
            matches!(ended[..], [Err(EndError::Signal { .. })]),
            "{ended:?}"
        );
    }

    /// The variable giving [`process_short_of_file_handles`] the leader of the group it reads.
    #[cfg(target_os = "linux")]
    const LEADER: &str = "IT_LEADER";

    /// The conversation the leader's command line names, as a Codex client's does.
    #[cfg(target_os = "linux")]
    const CONVERSATION: uuid::Uuid = uuid::Uuid::from_u128(0x0436_0556);

    /// Take and give back one file handle about every millisecond while `reading` says so, so
    /// that a read needing the last one sometimes fails.
    #[cfg(target_os = "linux")]
    fn contend(reading: &AtomicBool) {
        while reading.load(Ordering::Relaxed) {
            let handle = fs::File::open("/dev/null");
            let until = Instant::now() + Duration::from_micros(50);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            drop(handle);
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether a client's descendant in a session of its own ended with the client, while part
    /// of the process table couldn't be read; `None` when all of it was.
    #[cfg(target_os = "linux")]
    fn ended_partly_read(spare: &mut Vec<fs::File>) -> Option<bool> {
        let mut command = Command::new("sh");
        command
            .args(["-c", "setsid sleep 600 >/dev/null & echo $!; wait"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // Room for the client's pipes, then three handles: what reading the whole table takes.
        spare.clear();
        let mut client = Child::start(command, Seat::Apart).unwrap();
        let (_, output) = client.take_pipes().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(output)
            .read_line(&mut line)
            .unwrap();
        let descendant = line.trim().parse().unwrap();
        let descendant = Wrapper::running(descendant, &Table).unwrap().unwrap();
        while let Ok(handle) = fs::File::open("/dev/null") {
            spare.push(handle);
        }
        spare.truncate(spare.len() - 3);
        let reading = AtomicBool::new(true);
        let ended = thread::scope(|scope| {
            scope.spawn(|| contend(&reading));
            let ended = end(vec![client]);
            reading.store(false, Ordering::Relaxed);
            ended
        });
        spare.clear();
        let gone = !descendant.is_running(&Table).unwrap();
        let _ = kill(
            Pid::from_raw(i32::try_from(descendant.pid()).unwrap()),
            Signal::SIGKILL,
        );
        matches!(ended, Err(EndError::Table { .. })).then_some(gone)
    }

    /// Read the process table, and end the group [`LEADER`] leads, with no file handle left and
    /// with a few, so some reads fail and others don't. Not a case.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "the process another case starts, not a case of its own"]
    fn process_short_of_file_handles() {
        let Ok(leader) = env::var(LEADER) else {
            return;
        };
        let leader = Wrapper::running(leader.parse().unwrap(), &Table)
            .unwrap()
            .unwrap();
        let id = Pid::from_raw(i32::try_from(leader.pid()).unwrap());
        let session = nix::unistd::getsid(Some(id)).unwrap();
        let group = Group::new(
            leader.pid(),
            leader.started_at(),
            Some(u32::try_from(session.as_raw()).unwrap()),
        );
        let booted = Table.booted_at().unwrap();
        let mut held = Vec::new();
        while let Ok(handle) = fs::File::open("/dev/null") {
            held.push(handle);
        }
        let mut wrong = Vec::new();
        for left in 0..4 {
            match Table.started_at(leader.pid()) {
                Ok(Some(at)) if at == leader.started_at() => {}
                Err(_) => {}
                other => wrong.push(format!("{left} handles left, started at: {other:?}")),
            }
            match Table.booted_at() {
                Ok(at) if at == booted => {}
                Err(_) => {}
                other => wrong.push(format!("{left} handles left, booted at: {other:?}")),
            }
            // With two the leader reads, so the group would end.
            if left < 2 {
                let ended = Table.end(vec![group], booted);
                if !matches!(ended[..], [Err(EndError::Table { .. })]) {
                    wrong.push(format!("{left} handles left, ended: {ended:?}"));
                }
            }
            if left < 3 {
                held.pop();
            }
        }
        // Another thread takes and gives back the third, so part of the table can't be read.
        let reading = AtomicBool::new(true);
        thread::scope(|scope| {
            scope.spawn(|| contend(&reading));
            for _ in 0..100 {
                if let Ok(None) = Table.started_at(leader.pid()) {
                    wrong.push("partly read, the leader isn't running".to_owned());
                }
                if let Ok(None) = Table.codex_holding(CONVERSATION) {
                    wrong.push("partly read, nothing holds the conversation".to_owned());
                }
            }
            reading.store(false, Ordering::Relaxed);
        });
        // The contended read may be the descendant's own, so one try isn't enough.
        if !(0..20).any(|_| ended_partly_read(&mut held) == Some(true)) {
            wrong.push("partly read, a client's descendant is left running".to_owned());
        }
        wrong.dedup();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(
            Table.codex_holding(CONVERSATION).unwrap(),
            Some(leader.pid())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_s_id_is_no_running_process() {
        let thread = thread::spawn(|| {
            let id = u32::try_from(nix::unistd::gettid().as_raw()).unwrap();
            assert_ne!(id, process::id());
            Table.started_at(id).unwrap()
        });
        assert_eq!(thread.join().unwrap(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_that_cannot_be_read_is_never_taken_as_gone() {
        let mut leader = Command::new("sh")
            .arg0("codex")
            .args(["-c", "sleep 600; :", "sh", &CONVERSATION.to_string()])
            .process_group(0)
            .spawn()
            .unwrap();
        let output = Command::new("sh")
            .args(["-c", "ulimit -n 64; exec \"$@\"", "sh"])
            .arg(env::current_exe().unwrap())
            .args([
                "--exact",
                "processes::unix::process_short_of_file_handles",
                "--ignored",
                "--test-threads=1",
            ])
            .env(LEADER, leader.id().to_string())
            .output()
            .unwrap();
        let running = leader.try_wait().unwrap().is_none();
        let _ = killpg(
            Pid::from_raw(i32::try_from(leader.id()).unwrap()),
            Signal::SIGKILL,
        );
        leader.wait().unwrap();
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{printed}");
        assert!(printed.contains("1 passed"), "{printed}");
        assert!(running);
    }

    #[test]
    fn a_hangup_while_the_session_ends_does_not_cut_the_ending_short() {
        // The client ignores SIGTERM, so the session is still ending when the hangups come.
        let session = Session::new(&format!("trap '' TERM; {TWO_GRANDCHILDREN}"));
        let mut tj = session_command(session.folder()).spawn().unwrap();
        let started = session.started(3);
        signal(&tj, Signal::SIGHUP);
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(200));
            signal(&tj, Signal::SIGHUP);
            signal(&tj, Signal::SIGINT);
        }
        all_end(&started, ENDED_WITHIN);
        assert!(tj.wait().unwrap().success());
        // The session process got to the end: it forgot the group.
        assert_eq!(session.recorded(), 0);
    }

    #[test]
    fn a_descendant_in_its_own_session_ends_with_the_session() {
        // One client ends its descendant on SIGTERM, as Claude does; the other ignores SIGTERM,
        // and so does its descendant, which only its recorded ID reaches after the group's kill.
        for script in [
            "setsid sleep 600 & gc=$!; echo $gc >> pids; trap 'kill $gc; exit 0' TERM; \
             echo $$ >> pids; sleep 600 & wait",
            "trap '' TERM; setsid sleep 600 & echo $! >> pids; echo $$ >> pids; \
             sleep 600 & wait",
        ] {
            let session = Session::new(script);
            let mut tj = session_command(session.folder()).spawn().unwrap();
            let started = session.started(2);
            signal(&tj, Signal::SIGTERM);
            all_end(&started, ENDED_WITHIN);
            assert!(tj.wait().unwrap().success(), "{script}");
        }
    }

    /// A session connected to its runtime, in a runtime folder of its own.
    fn connected(script: &str) -> (Session, std::process::Child) {
        let session = Session::new(script);
        fs::write(session.folder().join("runtime"), "").unwrap();
        fs::create_dir(session.folder().join("run")).unwrap();
        let tj = session_command(session.folder())
            .env("XDG_RUNTIME_DIR", session.folder().join("run"))
            .spawn()
            .unwrap();
        (session, tj)
    }

    #[test]
    fn the_runtime_ends_the_groups_of_a_session_process_killed_outright() {
        let (session, mut tj) = connected(TWO_GRANDCHILDREN);
        let started = session.started(3);
        signal(&tj, Signal::SIGKILL);
        tj.wait().unwrap();
        all_end(&started, ENDED_WITHIN);
        // The runtime forgets the group once it has ended it.
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.recorded() > 0 {
            assert!(Instant::now() < deadline, "the group is still recorded");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_runtime_started_after_both_were_killed_ends_the_groups() {
        let (session, mut tj) = connected(TWO_GRANDCHILDREN);
        let started = session.started(3);
        let runtime = fs::read_to_string(state(session.folder()).join("store-runtime.log"))
            .unwrap()
            .lines()
            .find_map(|line| {
                line.strip_prefix("runtime ")?
                    .split_once(' ')?
                    .0
                    .parse::<i32>()
                    .ok()
            })
            .unwrap();
        kill(Pid::from_raw(runtime), Signal::SIGKILL).unwrap();
        signal(&tj, Signal::SIGKILL);
        tj.wait().unwrap();
        // The client went with the thread that started it; its grandchildren didn't.
        let grandchildren = &started[..2];
        thread::sleep(Duration::from_millis(500));
        assert!(
            grandchildren
                .iter()
                .all(|process| process.is_running(&Table).unwrap())
        );
        let ensured = scratch(
            &mut Command::new(env!("CARGO_BIN_EXE_tj")),
            session.folder(),
        )
        .arg("ensure")
        .env("XDG_RUNTIME_DIR", session.folder().join("run"))
        .output()
        .unwrap();
        assert!(
            ensured.status.success(),
            "{}",
            String::from_utf8_lossy(&ensured.stderr)
        );
        all_end(grandchildren, ENDED_WITHIN);
    }

    #[test]
    fn the_runtime_keeps_a_row_whose_owner_s_id_another_process_holds_unless_its_leader_proves_it()
    {
        let session = Session::new("");
        fs::create_dir(session.folder().join("run")).unwrap();
        let mut store = Store::open(&state(session.folder())).unwrap();
        let five_minutes = chrono::TimeDelta::minutes(5);
        // As after a clock step: the owner and its client run, but their start times read
        // shifted, so the owner's ID seems another process's and the client's group reused.
        let mut owner = Command::new("sleep").arg("600").spawn().unwrap();
        let owner_now = Wrapper::running(owner.id(), &Table).unwrap().unwrap();
        let mut client = Command::new("sleep")
            .arg("600")
            .process_group(0)
            .spawn()
            .unwrap();
        let client_now = Wrapper::running(client.id(), &Table).unwrap().unwrap();
        store
            .record_group(
                Wrapper::new(owner_now.pid(), owner_now.started_at() - five_minutes),
                Group::new(client.id(), client_now.started_at() - five_minutes, None),
            )
            .unwrap();
        // An owner that died, whose row the sweep forgets, which shows it ran.
        let mut gone = Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        let since = chrono::Utc::now() - chrono::TimeDelta::seconds(1);
        store
            .record_group(
                Wrapper::new(gone.id(), since),
                Group::new(gone.id(), since, None),
            )
            .unwrap();
        let ensured = scratch(
            &mut Command::new(env!("CARGO_BIN_EXE_tj")),
            session.folder(),
        )
        .arg("ensure")
        .env("XDG_RUNTIME_DIR", session.folder().join("run"))
        .output()
        .unwrap();
        assert!(
            ensured.status.success(),
            "{}",
            String::from_utf8_lossy(&ensured.stderr)
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.recorded() > 1 {
            assert!(Instant::now() < deadline, "the runtime didn't sweep");
            thread::sleep(Duration::from_millis(50));
        }
        let kept = store.groups().unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1.leader(), client.id());
        assert!(client_now.is_running(&Table).unwrap());
        for process in [&mut owner, &mut client] {
            process.kill().unwrap();
            process.wait().unwrap();
        }
    }

    #[test]
    fn a_runtime_asked_to_end_leaves_as_it_retires() {
        let (session, mut tj) = connected("echo $$ >> pids; exec sleep 600");
        session.started(1);
        let log = state(session.folder()).join("store-runtime.log");
        let runtime = fs::read_to_string(&log)
            .unwrap()
            .lines()
            .find_map(|line| {
                line.strip_prefix("runtime ")?
                    .split_once(' ')?
                    .0
                    .parse()
                    .ok()
            })
            .unwrap();
        kill(Pid::from_raw(runtime), Signal::SIGTERM).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !fs::read_to_string(&log)
            .unwrap()
            .contains(&format!("runtime {runtime} exited"))
        {
            assert!(
                Instant::now() < deadline,
                "the runtime didn't leave in order"
            );
            thread::sleep(Duration::from_millis(50));
        }
        // It removed its socket, so none is left for the next runtime to replace.
        let sockets: Vec<_> = fs::read_dir(session.folder().join("run").join("tjentic"))
            .unwrap()
            .collect();
        assert!(sockets.is_empty(), "{sockets:?}");
        signal(&tj, Signal::SIGTERM);
        tj.wait().unwrap();
    }

    /// A `tmux` server of the case's own, so it never reaches yours.
    struct Tmux {
        socket: PathBuf,
    }

    impl Tmux {
        fn command(&self) -> Command {
            let mut command = Command::new("tmux");
            command
                .arg("-S")
                .arg(&self.socket)
                .args(["-f", "/dev/null"])
                .env_remove("TMUX");
            command
        }
    }

    impl Drop for Tmux {
        fn drop(&mut self) {
            let _ = self.command().arg("kill-server").status();
        }
    }

    #[test]
    fn an_interactive_client_reads_the_terminal_and_tj_gets_it_back_as_it_was() {
        // The second client crashes in raw mode, leaving the terminal for TJ to restore.
        for ending in ["stty sane", "kill -9 $$"] {
            let session = Session::new(&format!(
                "stty raw -echo; dd bs=1 count=5 of=got 2>/dev/null; {ending}"
            ));
            fs::write(session.folder().join("foreground"), "").unwrap();
            let tmux = Tmux {
                socket: session.folder().join("tmux"),
            };
            let folder = format!("{SESSION}={}", session.folder().display());
            let program = env::current_exe().unwrap();
            let session_process = shlex::try_join([
                "exec",
                "env",
                &folder,
                program.to_str().unwrap(),
                "--exact",
                "processes::session_process",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .unwrap();
            let started = tmux
                .command()
                .args([
                    "new-session",
                    "-d",
                    "-x",
                    "80",
                    "-y",
                    "24",
                    &session_process,
                ])
                .status()
                .unwrap();
            assert!(started.success());
            session.wait_for("ready", 1);
            // A client outside the foreground would be stopped at its first read.
            thread::sleep(Duration::from_millis(500));
            assert!(
                tmux.command()
                    .args(["send-keys", "-l", "hello"])
                    .status()
                    .unwrap()
                    .success()
            );
            // The session process writes `after` last, once the client has exited.
            let after = session.wait_for("after", 1);
            let read = |name: &str| fs::read_to_string(session.folder().join(name)).unwrap();
            assert_eq!(read("got"), "hello", "{ending}");
            assert_eq!(after, read("before"), "{ending}");
            assert_eq!(read("holder"), "tj", "{ending}");
        }
    }

    #[test]
    fn a_client_stopped_at_the_terminal_stops_tj_as_a_job_its_shell_continues() {
        let session = Session::new("dd bs=1 count=5 of=got 2>/dev/null");
        fs::write(session.folder().join("foreground"), "").unwrap();
        let tmux = Tmux {
            socket: session.folder().join("tmux"),
        };
        let send = |keys: &[&str]| {
            assert!(
                tmux.command()
                    .arg("send-keys")
                    .args(keys)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        let started = tmux
            .command()
            .args([
                "new-session",
                "-d",
                "-x",
                "80",
                "-y",
                "24",
                "bash --norc --noprofile -i",
            ])
            .status()
            .unwrap();
        assert!(started.success());
        let folder = format!("{SESSION}={}", session.folder().display());
        let program = env::current_exe().unwrap();
        let session_process = shlex::try_join([
            "env",
            &folder,
            program.to_str().unwrap(),
            "--exact",
            "processes::session_process",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .unwrap();
        send(&["-l", &session_process]);
        send(&["Enter"]);
        let leader: u32 = session.wait_for("ready", 1).trim().parse().unwrap();
        let tj = parent(leader);
        thread::sleep(Duration::from_millis(500));
        send(&["C-z"]);
        // The client stops, and TJ with it, as the shell's job.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !(stopped(leader) && stopped(tj)) {
            assert!(Instant::now() < deadline, "TJ didn't stop with its client");
            thread::sleep(Duration::from_millis(50));
        }
        send(&["-l", "fg"]);
        send(&["Enter"]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while stopped(leader) || stopped(tj) {
            assert!(
                Instant::now() < deadline,
                "fg didn't continue TJ and its client"
            );
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(500));
        send(&["-l", "hello"]);
        send(&["Enter"]);
        let after = session.wait_for("after", 1);
        let read = |name: &str| fs::read_to_string(session.folder().join(name)).unwrap();
        assert_eq!(read("got"), "hello");
        assert_eq!(after, read("before"));
        assert_eq!(read("holder"), "tj");
    }
}

#[cfg(windows)]
#[test]
fn killing_a_session_process_ends_its_client_and_grandchildren_through_its_job() {
    let session = Session::new(
        "foreach ($n in 1..2) { \
           $p = Start-Process -FilePath ping -ArgumentList '-n','600','127.0.0.1' \
             -NoNewWindow -PassThru; Add-Content -Path pids -Value $p.Id }; \
         Add-Content -Path pids -Value $PID; Start-Sleep -Seconds 600",
    );
    let mut tj = session_command(session.folder()).spawn().unwrap();
    let started = session.started(3);
    tj.kill().unwrap();
    tj.wait().unwrap();
    all_end(&started, ENDED_WITHIN);
}

/// A leader that has exited stays listed while this case holds a handle to it (#526), and can't be
/// killed again.
#[cfg(windows)]
#[test]
fn a_recorded_leader_that_has_exited_is_gone_while_a_handle_keeps_it_listed() {
    use tj::{domain::session::Group, processes::ending::Ended};

    let mut leader = Command::new("ping")
        .args(["-n", "600", "127.0.0.1"])
        .stdout(process::Stdio::null())
        .spawn()
        .unwrap();
    let started = Wrapper::running(leader.id(), &Table).unwrap().unwrap();
    leader.kill().unwrap();
    leader.wait().unwrap();
    let group = Group::new(started.pid(), started.started_at(), None);
    let ended = Table.end(vec![group], Table.booted_at().unwrap());
    assert!(matches!(ended[..], [Ok(Ended::Gone)]), "{ended:?}");
}

/// The process table never opens the idle process, PID 0, which always runs, so it lists it with
/// no start time each time it reads it (#518).
#[cfg(windows)]
#[test]
fn a_running_process_the_table_cannot_open_is_unknown() {
    assert!(Wrapper::running(0, &Table).is_err());
}
