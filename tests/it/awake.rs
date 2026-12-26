//! The holds on idle sleep that `tj` takes, as a stand-in for GNOME's session manager on a bus of
//! its own sees them, with no logind: which there are, and in what order they come and go.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead as _, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;
use zbus::{
    blocking::{Connection, connection},
    zvariant::OwnedFd,
};

use super::{
    Reaper,
    claude::{Rig, eventually},
    restarts::Open,
    review::{Forge, silent_bus},
    subagents::{ASKS, worker, working},
};

/// GNOME's session manager, which notes each inhibitor of suspend as `+<reason>` when it comes
/// and `-<reason>` when it goes.
struct SessionManager {
    seen: Arc<Mutex<Vec<String>>>,
    /// Whether it hangs once asked to end an inhibitor.
    hangs: bool,
    reasons: HashMap<u32, String>,
}

#[zbus::interface(name = "org.gnome.SessionManager")]
impl SessionManager {
    fn inhibit(&mut self, app: &str, window: u32, reason: &str, flags: u32) -> u32 {
        assert_eq!((app, window), ("io.github.tjentic.tj", 0));
        assert_eq!(flags, 4, "GNOME's flag for suspend alone");
        let cookie = u32::try_from(self.reasons.len()).unwrap() + 1;
        self.reasons.insert(cookie, reason.to_owned());
        self.seen.lock().unwrap().push(format!("+{reason}"));
        cookie
    }

    fn uninhibit(&mut self, cookie: u32) {
        if self.hangs {
            thread::sleep(Duration::from_mins(2));
        }
        let reason = &self.reasons[&cookie];
        self.seen.lock().unwrap().push(format!("-{reason}"));
    }
}

/// systemd-logind, which notes each inhibitor it grants.
struct Logind(Arc<Mutex<Vec<String>>>);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Logind {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> OwnedFd {
        self.0
            .lock()
            .unwrap()
            .push(format!("{what} {who} {why} {mode}"));
        std::os::fd::OwnedFd::from(File::open("/dev/null").unwrap()).into()
    }
}

/// A bus of its own, ended with it.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon, which every Linux desktop has");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_owned();
        Self { daemon, address }
    }

    fn serve(
        &self,
        name: &str,
        path: &str,
        service: impl zbus::object_server::Interface,
    ) -> Connection {
        connection::Builder::address(self.address.as_str())
            .unwrap()
            .name(name.to_owned())
            .unwrap()
            .serve_at(path.to_owned(), service)
            .unwrap()
            .build()
            .unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A session bus with only GNOME's session manager on it.
struct Gnome {
    bus: Bus,
    seen: Arc<Mutex<Vec<String>>>,
    _served: Connection,
}

impl Gnome {
    fn start() -> Self {
        Self::hanging(false)
    }

    fn hanging(hangs: bool) -> Self {
        let bus = Bus::start();
        let seen = Arc::default();
        let manager = SessionManager {
            seen: Arc::clone(&seen),
            hangs,
            reasons: HashMap::new(),
        };
        let served = bus.serve(
            "org.gnome.SessionManager",
            "/org/gnome/SessionManager",
            manager,
        );
        Self {
            bus,
            seen,
            _served: served,
        }
    }

    /// `command`, on this desktop and with no logind.
    fn hosts<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus.address)
            .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent/bus")
    }

    /// When `event` was seen, among the others.
    fn at(&self, event: &str) -> Option<usize> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .position(|seen| seen == event)
    }
}

#[test]
fn a_review_an_agent_waits_for_hands_its_hold_over_before_it_lets_go() {
    let gnome = Gnome::start();
    let forge = Forge::new();
    let _reaper = Reaper(forge.path());

    // As any agent runs it, with none of a known client's markers.
    let output = gnome
        .hosts(&mut forge.handing_over(&["7", "--host", "claude"]))
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{said}");
    // GNOME's hold is enough where logind has none.
    assert!(
        !said.contains("could not keep the computer awake"),
        "{said}"
    );
    let seen = |event| gnome.at(event).unwrap_or_else(|| panic!("no {event}"));
    let handed = seen("+tj hands work over");
    assert!(seen("+tj review is running") < handed);
    assert!(handed < seen("-tj review is running"));
    eventually("the handover's hold never ended", || {
        gnome.at("-tj hands work over").is_some()
    });
}

#[test]
fn a_session_holds_sleep_off_while_it_works_and_not_while_it_rests() {
    const HELD: &str = "+a TJ session is working";
    let gnome = Gnome::start();
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let mut session = gnome
        .hosts(&mut rig.command(&rig.project, None))
        .env("STAND_IN_WAIT", "1")
        .spawn()
        .unwrap();
    eventually("Claude never started", || rig.path("pid").exists());
    let pid = fs::read_to_string(rig.path("pid")).unwrap();
    let pid: u32 = pid.trim().parse().unwrap();
    // As Claude records it. A session at rest reads `shell` while `tj watch` runs beside it.
    let records = rig.path("claude/sessions");
    fs::create_dir_all(&records).unwrap();
    let record = |status: &str| {
        let record = json!({
            "pid": pid,
            "sessionId": Uuid::new_v4(),
            "startedAt": Utc::now().timestamp_millis(),
            "status": status,
        });
        fs::write(records.join(format!("{pid}.json")), record.to_string()).unwrap();
    };

    record("shell");
    thread::sleep(Duration::from_secs(2));
    assert_eq!(gnome.at(HELD), None, "held at rest");
    record("busy");
    eventually("not held during a turn", || gnome.at(HELD).is_some());
    record("shell");
    eventually("still held after the turn", || {
        gnome.at("-a TJ session is working").is_some()
    });

    let ended = Command::new("kill").arg(session.id().to_string()).status();
    assert!(ended.unwrap().success());
    session.wait().unwrap();
}

#[test]
fn a_subagent_holds_sleep_off_until_it_ends_while_its_session_rests() {
    let gnome = Gnome::start();
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let session = Open::hosted(&rig, ASKS, &working(), |tab| {
        gnome.hosts(tab);
    });

    worker(&rig);

    eventually("not held while it works", || {
        gnome.at("+a TJ session is working").is_some()
    });
    let released = || gnome.at("-a TJ session is working").is_some();
    assert!(!released(), "let go while it works");
    fs::write(rig.path("go"), "").unwrap();
    eventually("still held after it ended", released);
    session.end();
}

#[test]
fn a_desktop_that_never_answers_does_not_cost_the_review_its_logind_hold() {
    let system = Bus::start();
    let granted = Arc::default();
    let logind = Logind(Arc::clone(&granted));
    let _served = system.serve("org.freedesktop.login1", "/org/freedesktop/login1", logind);
    let forge = Forge::new();
    let socket = forge.path().join("silent-session-bus");
    let asked = silent_bus(&socket);

    let output = forge
        .command(&["7", "--host", "claude"])
        .env("DBUS_SYSTEM_BUS_ADDRESS", &system.address)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", socket.display()),
        )
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert!(
        !said.contains("could not keep the computer awake"),
        "{said}"
    );
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) > 0);
    assert_eq!(
        *granted.lock().unwrap(),
        ["idle tj tj review is running block"]
    );
}

#[test]
fn a_desktop_that_hangs_as_the_hold_ends_does_not_keep_the_review_from_ending() {
    let gnome = Gnome::hanging(true);
    let forge = Forge::new();
    let started = Instant::now();

    let output = gnome
        .hosts(&mut forge.command(&["7", "--host", "claude"]))
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(started.elapsed() < Duration::from_mins(1));
    assert!(gnome.at("+tj review is running").is_some());
}
