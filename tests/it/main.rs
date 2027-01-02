//! Integration tests of `tj` against native subprocesses and real `SQLite` databases.

#[cfg(all(test, target_os = "linux"))]
mod awake;
#[cfg(test)]
mod azure;
#[cfg(all(test, unix))]
mod claude;
#[cfg(test)]
mod commands;
#[cfg(test)]
mod conventions;
#[cfg(test)]
mod development;
#[cfg(test)]
mod dispatch;
#[cfg(test)]
mod duplicates;
#[cfg(all(test, unix))]
mod forks;
#[cfg(test)]
mod github;
#[cfg(test)]
mod hook;
#[cfg(all(test, unix))]
mod install;
#[cfg(test)]
mod items;
#[cfg(all(test, unix))]
mod judgements;
#[cfg(test)]
mod lanes;
#[cfg(all(test, unix))]
mod launch;
#[cfg(all(test, unix))]
mod limits;
#[cfg(all(test, unix))]
mod local_checks;
#[cfg(test)]
mod local_github;
#[cfg(test)]
mod mcp;
#[cfg(test)]
mod messages;
#[cfg(all(test, unix))]
mod names;
#[cfg(test)]
mod native;
#[cfg(all(test, unix))]
mod notes;
#[cfg(test)]
mod overlaps;
#[cfg(test)]
mod owners;
#[cfg(test)]
mod plugins;
#[cfg(test)]
mod processes;
#[cfg(test)]
mod python;
#[cfg(test)]
mod reports;
#[cfg(all(test, unix))]
mod restarts;
#[cfg(test)]
mod review;
#[cfg(test)]
mod rulesets;
#[cfg(test)]
mod runtime;
#[cfg(all(test, target_os = "linux"))]
mod safety;
#[cfg(test)]
mod selection;
#[cfg(test)]
mod sessions;
#[cfg(test)]
mod setup;
#[cfg(test)]
mod skills;
#[cfg(all(test, unix))]
mod stages;
#[cfg(test)]
mod store;
#[cfg(test)]
mod stores;
#[cfg(unix)]
mod subagents;
#[cfg(test)]
mod terminals;
#[cfg(test)]
mod update;
#[cfg(all(test, unix))]
mod usage;
#[cfg(test)]
mod waits;
#[cfg(all(test, unix))]
mod worktree;
#[cfg(test)]
mod write_outcomes;

use chrono::Utc;
use diesel::{Connection, RunQueryDsl, dsl, sql_types::Text, sqlite::SqliteConnection};
use easy_ext::ext;
use newtype_uuid::TypedUuid;
use std::{
    collections::BTreeMap,
    env, fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Mutex, PoisonError},
    time::Duration,
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tj::{
    agents::{
        self,
        trust::{Subject, Trust},
    },
    domain::{
        item::{
            Created, Item, Kind, Request, Saved, Title,
            description::{Description, DoneWhen, Problem},
        },
        part::{Name, Parts},
        priority::Priority,
        session::{Caller, Handle, Role},
        tracker::Reference,
    },
    sqlite::Store,
};
use url::Url;

/// Ends, when a test ends however it ends, every runtime it started under `root`: they are
/// detached, so nothing else would. A runtime runs as `tj runtime` in its state folder, so it is
/// found by its folder as well as by a command line naming `root`.
struct Reaper<'a>(&'a Path);

impl Drop for Reaper<'_> {
    fn drop(&mut self) {
        let Ok(mut system) = System::new() else {
            return;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::Always)
                .with_cwd(UpdateKind::Always),
        );
        let root = self.0.to_string_lossy();
        // A process's folder has no links in its path, as macOS's temporary folder does.
        let real = std::fs::canonicalize(self.0).unwrap_or_else(|_| self.0.to_path_buf());
        let own = sysinfo::get_current_pid().ok();
        for (pid, process) in system.processes() {
            let under = process
                .cwd()
                .is_some_and(|folder| folder.starts_with(self.0) || folder.starts_with(&real));
            let naming = process
                .cmd()
                .iter()
                .any(|argument| argument.to_string_lossy().contains(&*root));
            if Some(*pid) != own && (under || naming) {
                process.kill();
            }
        }
    }
}

/// Send `signal` to the process `pid` from this one, which still runs when `tj` looks at who asked
/// it to end. `/usr/bin/kill` may have gone by then, and `tj` refuses what it can't see.
#[cfg(all(test, unix))]
fn signal(pid: u32, signal: nix::sys::signal::Signal) {
    let pid = nix::unistd::Pid::from_raw(i32::try_from(pid).unwrap());
    nix::sys::signal::kill(pid, signal).unwrap();
}

const THREAD: &str = "019a0000-0000-7000-8000-000000000001";
const NEXT: &str = "019a0000-0000-7000-8000-000000000002";
const ISSUE: &str = "https://github.com/paper/widget/issues/7";
const PR: &str = "https://github.com/paper/widget/pull/17";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MERGE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// What this build, which runs where Cargo built it, names each of TJ's own folders.
const OWN: &str = "tjentic-development";

/// A copy of this build's `tj` at `program`, which a test can replace as an update does. Cargo's
/// lock beside it keeps it a development build, so it uses the folders the build itself does.
fn copy_of_tj(program: &Path) {
    std::fs::write(program.with_file_name(".cargo-lock"), "").expect("write Cargo's lock");
    std::fs::copy(env!("CARGO_BIN_EXE_tj"), program).expect("copy tj");
}

/// Runs `command`, a program a test has just copied, to completion. Linux refuses to run a
/// file that a process still has open for writing ("text file busy"), and another test thread
/// that forks while the copy is being written holds that descriptor until it runs its own
/// program, so the run is tried again for a moment.
fn output_of_a_copy(command: &mut Command) -> Output {
    for _ in 0..50 {
        match command.output() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(100));
            }
            output => return output.unwrap(),
        }
    }
    command.output().unwrap()
}

/// `tj` run as from a plain shell on scratch folders under `root`, as [`scratch`] sets them.
fn tj(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tj"));
    scratch(&mut command, root);
    command
}

/// Point TJ's folders and both clients' profiles at folders under `root`, and remove every
/// client's markers, so `command` runs as from a plain shell, without a terminal, and never
/// touches the developer's own: TJ's state folder is [`state`], its settings folder [`settings`],
/// Claude's profile `root/claude` and Codex's `root/codex`.
fn scratch<'a>(command: &'a mut Command, root: &Path) -> &'a mut Command {
    for marker in Caller::MARKERS {
        command.env_remove(marker);
    }
    // Where a killed `tj` leaves its folders. One that doesn't exist would count as unset.
    let running = root.join("run");
    std::fs::create_dir_all(&running).unwrap();
    command
        .without_terminal()
        .env_remove("T3CODE_THREAD_ID")
        .env_remove("T3CODE_CLI_PATH")
        .env("XDG_RUNTIME_DIR", running)
        .env("XDG_STATE_HOME", root.join("state"))
        .env("LOCALAPPDATA", root.join("state"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("APPDATA", root.join("config"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("CLAUDE_CONFIG_DIR", root.join("claude"))
        .env("CODEX_HOME", root.join("codex"))
}

#[ext(CommandExt)]
impl Command {
    /// Leave the `tj` this runs no way to open a tab or window, or to name the tab the tests run
    /// in, whatever is on its `PATH`. A test of a terminal sets its stand-in's variables after.
    fn without_terminal(&mut self) -> &mut Self {
        for variable in [
            "GHOSTTY_SURFACE_ID",
            "KITTY_LISTEN_ON",
            "TERM_PROGRAM",
            "TERMINAL",
            "TMUX",
        ] {
            self.env_remove(variable);
        }
        // Over SSH `tj` opens only a tmux session, and no tmux server can keep its socket under a
        // file.
        self.env("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22")
            .env("TMUX_TMPDIR", "/dev/null")
    }
}

/// `tj` run as from a plain shell whose state folder is `state`, a folder named [`OWN`], with
/// its other folders under that.
fn tj_at(state: &Path) -> Command {
    assert_eq!(state.file_name(), Some(OWN.as_ref()));
    let mut command = tj(state);
    command
        .env("XDG_STATE_HOME", state.parent().expect("a parent folder"))
        .env("LOCALAPPDATA", state.parent().expect("a parent folder"));
    command
}

/// TJ's state folder under a scratch `root`.
fn state(root: &Path) -> PathBuf {
    root.join("state").join(OWN)
}

/// A temporary folder to run `tj` with. macOS's own is so deep that a runtime's socket in a scratch
/// folder there passes the system's limit, and `tj` then uses the real `/tmp`.
#[cfg(unix)]
fn shallow_temp() -> tempfile::TempDir {
    tempfile::tempdir_in("/tmp").expect("create a folder in /tmp")
}

/// Say yes to everything a start in `folder` asks about, as the user whose home folder is
/// `root/home`, in TJ's state folder `state`.
fn say_yes(root: &Path, state: &Path, folder: &Path) {
    let trust = Trust::new(state, Some(&root.join("home")), agents::files());
    let outstanding = trust.outstanding(folder);
    for subject in outstanding.expect("the folder can be checked") {
        trust.record(&subject).expect("the yes is recorded");
    }
}

/// Say yes to every project on this computer, as `tj trust` does, in TJ's state folder `state`.
fn trust_every_project(state: &Path) {
    Trust::new(state, None, agents::files())
        .record(&Subject::computer())
        .expect("the yes is recorded");
}

/// TJ's settings folder under a scratch `root`.
fn settings(root: &Path) -> PathBuf {
    root.join("config").join(OWN)
}

/// TJ's cache folder under a scratch `root`: in `LOCALAPPDATA`'s folder on Windows.
fn cache(root: &Path) -> PathBuf {
    if cfg!(windows) {
        state(root).join("cache")
    } else {
        root.join("cache").join(OWN)
    }
}

/// Put the stand-in program `tests/it/fixtures/<name>.rs` at `program`, in place of any file there.
/// Each is compiled at most once in a run: a compile is a load the tests that time a runtime's
/// start feel. On Unix the tests share one file, which is read-only so that a write to it fails.
fn stand_in(name: &'static str, program: &Path) {
    static BUILT: Mutex<BTreeMap<&str, PathBuf>> = Mutex::new(BTreeMap::new());
    let built = BUILT
        .lock()
        // Another test's stand-in didn't compile, and that test says so.
        .unwrap_or_else(PoisonError::into_inner)
        .entry(name)
        .or_insert_with(|| compiled(name))
        .clone();
    if cfg!(windows) {
        fs::copy(built, program).expect("copy a stand-in");
        return;
    }
    if program.exists() {
        fs::remove_file(program).expect("remove what the stand-in replaces");
    }
    // A link, since macOS scans each new program file when it first runs, which takes longer than
    // most tests' work.
    if fs::hard_link(&built, program).is_err() {
        // The temporary folder is on another file system. Copied by another process: a child
        // another test starts meanwhile would inherit this process's handle to the copy, and
        // Linux doesn't run a program that is open for writing.
        let copied = Command::new("cp").arg(&built).arg(program).status();
        assert!(copied.expect("run cp").success(), "copy {name}");
    }
}

/// The program `rustc` makes of `tests/it/fixtures/<name>.rs`, which stays for later runs. Its name
/// changes with the fixtures and the system, since runs from two checkouts, or from a container, can
/// share the folder.
fn compiled(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/fixtures");
    let mut sources = DefaultHasher::new();
    for source in glob::glob(fixtures.join("*.rs").to_str().unwrap()).unwrap() {
        fs::read(source.unwrap()).unwrap().hash(&mut sources);
    }
    let program = folder.join(format!(
        "fixture-{name}-{}-{}-{:016x}{}",
        env::consts::OS,
        env::consts::ARCH,
        sources.finish(),
        env::consts::EXE_SUFFIX
    ));
    if program.exists() {
        return program;
    }
    // Another run may be making the same one, and on Windows `rustc` leaves its symbols beside it.
    let scratch = tempfile::tempdir_in(folder).expect("create a folder for rustc");
    let own = scratch.path().join(name);
    let source = fixtures.join(format!("{name}.rs"));
    let status = Command::new("rustc")
        .arg("--edition=2024")
        .arg(source)
        .arg("-o")
        .arg(&own)
        .status()
        .expect("run rustc");
    assert!(status.success(), "compile {name}");
    #[cfg(unix)]
    fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o555))
        .expect("make the stand-in read-only");
    if let Err(error) = fs::rename(&own, &program) {
        // Windows refuses to replace one that another run made first and is copying.
        assert!(program.exists(), "put {name} in place: {error}");
    }
    program
}

/// Record in `store` that `session` has the role `role` on `item`, whoever owns the item.
fn link(store: &mut Store, session: Handle, item: Reference, role: Role) {
    let owner = store.item_owner(&item).unwrap();
    store
        .relink(session, item, role, owner, Utc::now())
        .unwrap();
}

/// A single-threaded tokio runtime, to await the store's thread from a synchronous test.
fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("start tokio")
}

/// This build's store in the state folder `state`.
fn store_file(state: &Path) -> PathBuf {
    tj::sqlite::Store::file_in(state).expect("name the store")
}

fn sql(path: &Path) -> SqliteConnection {
    open(&store_file(path))
}

/// The recorded item requests in `state`'s store whose item is not yet established, oldest first.
fn pending_requests(state: &Path) -> Vec<TypedUuid<Request>> {
    dsl::sql::<Text>(
        "SELECT id FROM item_requests WHERE state <> 'complete' ORDER BY requested_at, id",
    )
    .load::<String>(&mut sql(state))
    .expect("read the item requests")
    .iter()
    .map(|id| id.parse().expect("a request ID"))
    .collect()
}

/// Open a fixture database file, creating it when absent, and wait up to five seconds for another
/// connection's lock.
fn open(file: &Path) -> SqliteConnection {
    connect(file.to_str().expect("a Unicode fixture path"))
}

/// Open an existing database file only to read it.
fn read_only(file: &Path) -> SqliteConnection {
    let url = Url::from_file_path(file).expect("an absolute fixture path");
    connect(&format!("{url}?mode=ro"))
}

fn connect(name: &str) -> SqliteConnection {
    let mut db = SqliteConnection::establish(name).expect("open the fixture database");
    db.set_busy_timeout(Duration::from_secs(5));
    db
}

/// The parts `review` and `ci`, which [`work`]'s items affect and need.
fn parts() -> Parts {
    Parts::new(["review", "ci"].map(|name| Name::parse(name).expect("a part's name")))
}

/// A complete work item of `kind` called `title`, affecting `review` and needing `ci`.
fn work(title: &str, kind: Kind) -> Item {
    let parts = parts();
    Item::new(
        Title::parse(title).expect("a title"),
        kind,
        Priority::P2,
        parts.affects(&["review"], false).expect("a listed part"),
        parts.needs(&["ci"]).expect("a listed part"),
        Description::new(
            Problem::new("line one\nline <two>").expect("a problem"),
            DoneWhen::new(&["It works"]).expect("a result"),
            None,
            None,
        ),
    )
}

/// What a tracker holding exactly `item`, as `created`, reads back.
fn holding(item: &Item, created: Created) -> Saved {
    Saved {
        created,
        open: true,
        title: item.title().as_str().to_owned(),
        kind: Some(Ok(item.kind())),
        priority: Some(item.priority().as_str().to_owned()),
        labels: item.marks().iter().map(ToString::to_string).collect(),
        description: item.description().render(),
        revision: None,
    }
}
