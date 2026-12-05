//! Plugins at their pins: the marketplace read at launch, and the copies the runtime writes,
//! against a local GitHub, real files and a real store.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use chrono::Utc;
use diesel::{Connection as _, RunQueryDsl as _, SqliteConnection, sql_query};
use display_full_error::DisplayFullErrorExt;
use flate2::{Compression, write::GzEncoder};
use tempfile::TempDir;
use tj::{
    domain::{
        forge::Repository,
        plugin::{
            Name, Pin, Plugin, Revision, Source,
            ports::{HoldError, PinsError},
            replica::{Contents, Place, Replica},
            service,
        },
        session::Wrapper,
    },
    ipc::endpoint::Endpoint,
    marketplace::remote::Remote,
    processes::Table,
    revisions::copies::{Archives, Copies},
    sqlite::Store,
};
use url::Url;

const FIRST: &str = "1111111111111111111111111111111111111111";
const SECOND: &str = "2222222222222222222222222222222222222222";
const RUST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MOVED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[derive(Default)]
struct State {
    /// The marketplace's default branch.
    head: String,
    /// Each marketplace commit's manifest.
    manifests: BTreeMap<String, String>,
    /// Each `owner/name/commit`'s gzipped tarball.
    tarballs: BTreeMap<String, Vec<u8>>,
    /// How many of the next tarball requests get half the tarball, then a closed connection.
    cut_off: usize,
    /// Answer every request with 503.
    down: bool,
    /// Each request's path and status.
    seen: Vec<(String, u16)>,
}

/// A local GitHub REST API: the marketplace's default branch and manifests, and publishers'
/// tarballs.
pub(super) struct GitHub {
    port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GitHub {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, stop) = (Arc::clone(&state), Arc::clone(&stop));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Ok(stream) = stream {
                        let state = Arc::clone(&state);
                        thread::spawn(move || serve(&stream, &state));
                    }
                }
            })
        };
        Self {
            port,
            state,
            stop,
            thread: Some(thread),
        }
    }

    pub(super) fn api(&self) -> Url {
        Url::parse(&format!("http://127.0.0.1:{}/", self.port)).unwrap()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The marketplace's default branch at `commit`, whose manifest pins `plugins`.
    pub(super) fn marketplace(&self, commit: &str, plugins: &[(&str, &str)]) {
        let entries: Vec<String> = plugins
            .iter()
            .map(|(name, pin)| {
                format!(
                    r#"{{"name": "{name}", "source": {{"source": "git-subdir", "url": "https://github.com/tjentic/{name}-standards.git", "path": "plugins/{name}", "sha": "{pin}"}}}}"#
                )
            })
            .collect();
        let mut state = self.state();
        state.head = commit.to_owned();
        state.manifests.insert(
            commit.to_owned(),
            format!(
                r#"{{"name": "tjentic", "plugins": [{}]}}"#,
                entries.join(",")
            ),
        );
    }

    /// `plugin`'s publisher at `commit`, holding `files` under `plugins/<plugin>/`, and
    /// `links`, each a symbolic link in that folder to a path.
    pub(super) fn publish(
        &self,
        plugin: &str,
        commit: &str,
        files: &[(&str, &str)],
        links: &[(&str, &str)],
    ) {
        let top = format!("tjentic-{plugin}-standards-{}", &commit[..7]);
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut add = |path: String, body: &str| {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            let script = Path::new(&path)
                .extension()
                .is_some_and(|extension| extension == "sh");
            header.set_mode(if script { 0o755 } else { 0o644 });
            header.set_cksum();
            builder
                .append_data(&mut header, path, body.as_bytes())
                .unwrap();
        };
        add(format!("{top}/README.md"), "the publisher's own readme\n");
        for (path, body) in files {
            add(format!("{top}/plugins/{plugin}/{path}"), body);
        }
        for (path, target) in links {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            builder
                .append_link(
                    &mut header,
                    format!("{top}/plugins/{plugin}/{path}"),
                    target,
                )
                .unwrap();
        }
        let tarball = builder.into_inner().unwrap().finish().unwrap();
        self.state()
            .tarballs
            .insert(format!("tjentic/{plugin}-standards/{commit}"), tarball);
    }

    /// Take `plugin`'s tarball at `commit` away, so its download fails.
    pub(super) fn unpublish(&self, plugin: &str, commit: &str) {
        self.state()
            .tarballs
            .remove(&format!("tjentic/{plugin}-standards/{commit}"));
    }

    fn requests(&self, prefix: &str) -> Vec<u16> {
        self.state()
            .seen
            .iter()
            .filter(|(path, _)| path.starts_with(prefix))
            .map(|(_, status)| *status)
            .collect()
    }

    fn tarball_requests(&self) -> usize {
        self.state()
            .seen
            .iter()
            .filter(|(path, _)| path.contains("/tarball/"))
            .count()
    }
}

impl Drop for GitHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        drop(TcpStream::connect(("127.0.0.1", self.port)));
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn serve(stream: &TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let target = line
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let mut etag = None;
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("if-none-match")
        {
            etag = Some(value.trim().to_owned());
        }
    }
    let mut state = state.lock().unwrap();
    let (status, headers, body, cut) = if state.down {
        (503, String::new(), b"down".to_vec(), false)
    } else if target == "/repos/tjentic/marketplace/commits/HEAD" {
        let current = format!("\"{}\"", state.head);
        if etag.as_deref() == Some(current.as_str()) {
            (304, format!("ETag: {current}\r\n"), Vec::new(), false)
        } else {
            (
                200,
                format!("ETag: {current}\r\n"),
                state.head.clone().into_bytes(),
                false,
            )
        }
    } else if let Some(commit) = target
        .strip_prefix("/repos/tjentic/marketplace/contents/.claude-plugin/marketplace.json?ref=")
    {
        match state.manifests.get(commit) {
            Some(manifest) => (200, String::new(), manifest.clone().into_bytes(), false),
            None => (404, String::new(), b"{}".to_vec(), false),
        }
    } else if let Some(rest) = target.strip_prefix("/repos/") {
        let key = rest.replace("/tarball/", "/");
        match state.tarballs.get(&key).cloned() {
            Some(tarball) => {
                let cut = state.cut_off > 0;
                state.cut_off = state.cut_off.saturating_sub(1);
                (200, String::new(), tarball, cut)
            }
            None => (404, String::new(), b"{}".to_vec(), false),
        }
    } else {
        (404, String::new(), b"{}".to_vec(), false)
    };
    state.seen.push((target, status));
    drop(state);
    let mut stream = stream;
    let head = format!(
        "HTTP/1.1 {status} Fake\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let sent = if cut {
        &body[..body.len() / 2]
    } else {
        &body[..]
    };
    drop(stream.write_all(head.as_bytes()));
    drop(stream.write_all(sent));
    drop(stream.flush());
}

/// A state folder with its store, a Codex profile, and the local GitHub.
struct Rig {
    root: TempDir,
    github: GitHub,
}

impl Rig {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join("state")).unwrap();
        fs::create_dir(root.path().join("codex")).unwrap();
        let github = GitHub::start();
        github.marketplace(FIRST, &[("rust", RUST)]);
        github.publish(
            "rust",
            RUST,
            &[
                (".claude-plugin/plugin.json", r#"{"name": "rust"}"#),
                ("skills/conventions/naming/SKILL.md", "# Naming\n"),
                ("hooks/start.sh", "#!/bin/sh\n"),
            ],
            &[],
        );
        Self { root, github }
    }

    fn state(&self) -> PathBuf {
        fs::canonicalize(self.root.path().join("state")).unwrap()
    }

    fn codex(&self) -> PathBuf {
        fs::canonicalize(self.root.path().join("codex")).unwrap()
    }

    fn store(&self) -> Store {
        Store::open(&self.state()).unwrap()
    }

    fn archives(&self) -> Archives {
        Archives::new(self.github.api(), None)
    }

    fn remote(&self) -> Remote {
        Remote::new(self.github.api(), None)
    }

    /// Hold every plugin of the marketplace at `place` for `holder`, as the runtime does: clear
    /// first, then hold.
    fn hold(&self, place: &Place, holder: Wrapper) -> Result<Vec<Replica>, HoldError> {
        let mut store = self.store();
        let plugins = self.marketplace_plugins(&mut store);
        let state = self.state();
        let archives = self.archives();
        let mut copies = Copies::new(
            &mut store,
            &state,
            &Endpoint::key(&state),
            &archives,
            holder,
            Utc::now,
        );
        let homes = match place {
            Place::Own => Vec::new(),
            Place::Codex(home) => vec![home.clone()],
        };
        assert!(copies.sweep(&homes).is_empty());
        service::hold(&mut copies, place, &plugins)
    }

    /// Hold as [`Self::hold`] does, for this process, but without clearing first, as when a
    /// sweep couldn't remove a folder.
    fn hold_uncleared(&self, place: &Place) -> Result<Vec<Replica>, HoldError> {
        let mut store = self.store();
        let plugins = self.marketplace_plugins(&mut store);
        let state = self.state();
        let archives = self.archives();
        let mut copies = Copies::new(
            &mut store,
            &state,
            &Endpoint::key(&state),
            &archives,
            me(),
            Utc::now,
        );
        service::hold(&mut copies, place, &plugins)
    }

    /// Hold as [`Self::hold`] does, for this process, whatever the sweep couldn't clear.
    #[cfg(unix)]
    fn hold_leniently(&self, place: &Place) -> Result<Vec<Replica>, HoldError> {
        let mut store = self.store();
        let plugins = self.marketplace_plugins(&mut store);
        let state = self.state();
        let archives = self.archives();
        let mut copies = Copies::new(
            &mut store,
            &state,
            &Endpoint::key(&state),
            &archives,
            me(),
            Utc::now,
        );
        assert!(
            !copies.sweep(&[]).is_empty(),
            "the stuck folder is reported"
        );
        service::hold(&mut copies, place, &plugins)
    }

    /// The marketplace's `rust`, as read now.
    fn marketplace_plugins(&self, store: &mut Store) -> Vec<Plugin> {
        let reading = self.remote().read(store, Utc::now()).unwrap();
        let rust = Name::parse("rust").unwrap();
        reading
            .marketplace
            .plugin(&rust)
            .cloned()
            .into_iter()
            .collect()
    }

    /// Clear as the runtime does at its start.
    fn sweep(&self, homes: &[PathBuf]) {
        let mut store = self.store();
        let state = self.state();
        let archives = self.archives();
        let problems = Copies::new(
            &mut store,
            &state,
            &Endpoint::key(&state),
            &archives,
            me(),
            Utc::now,
        )
        .sweep(homes);
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// The folders under TJ's own folder of copies.
    fn own_folders(&self) -> Vec<PathBuf> {
        folders(&self.state().join("revisions").join("rust"))
    }
}

fn folders(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    found.sort();
    found
}

fn me() -> Wrapper {
    Wrapper::running(std::process::id(), &Table)
        .unwrap()
        .unwrap()
}

/// A process that runs until its input closes.
fn holder_process() -> (Child, Wrapper) {
    let child = Command::new("git")
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let holder = Wrapper::running(child.id(), &Table).unwrap().unwrap();
    (child, holder)
}

fn end(mut child: Child) {
    drop(child.stdin.take());
    child.wait().unwrap();
}

#[test]
fn a_revision_is_downloaded_once_and_both_sessions_get_its_folder() {
    let rig = Rig::new();

    let first = rig.hold(&Place::Own, me()).unwrap();
    let second = rig.hold(&Place::Own, me()).unwrap();

    assert_eq!(rig.github.tarball_requests(), 1);
    assert_eq!(first, second);
    let folder = first[0].folder();
    assert!(folder.starts_with(rig.state().join("revisions").join("rust")));
    assert_eq!(
        fs::read_to_string(folder.join("skills/conventions/naming/SKILL.md")).unwrap(),
        "# Naming\n"
    );
    assert!(
        !folder.join("README.md").exists(),
        "only the plugin's own folder is unpacked"
    );
}

#[test]
fn a_cut_off_download_leaves_no_folder_and_the_next_start_writes_it_whole() {
    let rig = Rig::new();
    rig.github.state().cut_off = 1;

    let error = rig.hold(&Place::Own, me()).unwrap_err();

    assert!(matches!(error, HoldError::Download { .. }), "{error}");
    assert!(error.to_string().contains("rust"), "{error}");
    assert_eq!(rig.own_folders(), Vec::<PathBuf>::new());
    assert!(rig.store().copies().unwrap().is_empty());
    let held = rig.hold(&Place::Own, me()).unwrap();
    assert!(
        held[0]
            .folder()
            .join(".claude-plugin/plugin.json")
            .is_file()
    );
    assert_eq!(
        folders(&rig.state().join("revisions-staging")),
        Vec::<PathBuf>::new(),
        "the next start clears what the cut-off one staged"
    );
}

#[test]
fn a_symbolic_link_in_the_tarball_is_left_out() {
    let rig = Rig::new();
    rig.github.publish(
        "rust",
        RUST,
        &[("skills/conventions/naming/SKILL.md", "# Naming\n")],
        &[("secrets", "/etc/passwd"), ("skills/up", "../../..")],
    );

    let held = rig.hold(&Place::Own, me()).unwrap();

    let folder = held[0].folder();
    assert!(fs::symlink_metadata(folder.join("secrets")).is_err());
    assert!(fs::symlink_metadata(folder.join("skills/up")).is_err());
    assert!(folder.join("skills/conventions/naming/SKILL.md").is_file());
}

#[test]
fn a_changed_folder_is_replaced_from_the_pin_and_the_old_one_stays_for_its_session() {
    let rig = Rig::new();
    let (session, holder) = holder_process();
    let old = rig.hold(&Place::Own, holder).unwrap();
    fs::write(
        old[0].folder().join("skills/conventions/naming/SKILL.md"),
        "# Edited by an agent\n",
    )
    .unwrap();

    let new = rig.hold(&Place::Own, me()).unwrap();

    assert_ne!(old[0].folder(), new[0].folder());
    assert!(old[0].generation() < new[0].generation());
    assert_eq!(rig.github.tarball_requests(), 2);
    assert_eq!(
        fs::read_to_string(new[0].folder().join("skills/conventions/naming/SKILL.md")).unwrap(),
        "# Naming\n"
    );
    assert!(old[0].folder().is_dir(), "its session still uses it");
    end(session);
    rig.sweep(&[]);
    assert!(!old[0].folder().exists(), "no session uses it any more");
    assert!(
        new[0].folder().is_dir(),
        "the newest copy stays for the next session"
    );
}

#[test]
fn an_added_file_or_a_removed_one_is_found_too() {
    let rig = Rig::new();
    let first = rig.hold(&Place::Own, me()).unwrap();
    fs::write(first[0].folder().join("skills/extra.md"), "added").unwrap();
    let second = rig.hold(&Place::Own, me()).unwrap();
    assert_ne!(first, second);
    fs::remove_file(second[0].folder().join("hooks/start.sh")).unwrap();

    let third = rig.hold(&Place::Own, me()).unwrap();

    assert_ne!(second, third);
}

#[test]
fn holds_are_recorded_before_the_answer_and_a_moved_pin_keeps_the_held_folder() {
    let rig = Rig::new();
    let (session, holder) = holder_process();
    let held = rig.hold(&Place::Own, holder).unwrap();
    let holds = rig.store().holds().unwrap();
    assert_eq!(holds.len(), 1);
    assert_eq!(holds[0].generation, held[0].generation());
    assert_eq!(holds[0].holder, holder);

    rig.github.marketplace(SECOND, &[("rust", MOVED)]);
    rig.github.publish(
        "rust",
        MOVED,
        &[("skills/conventions/naming/SKILL.md", "# Moved\n")],
        &[],
    );
    let moved = rig.hold(&Place::Own, me()).unwrap();

    assert_eq!(moved[0].revision().pin().commit().as_str(), MOVED);
    assert!(held[0].folder().is_dir());
    end(session);
    rig.sweep(&[]);
    assert!(!held[0].folder().exists());
    assert_eq!(rig.own_folders(), vec![moved[0].folder().to_path_buf()]);
}

#[test]
fn a_codex_copy_has_its_own_marketplace_and_is_staged_outside_the_cache() {
    let rig = Rig::new();
    let codex = rig.codex();
    let key = Endpoint::key(&rig.state());
    // Codex's own install of the plugin, and what a crash left in this state folder's staging.
    let installed = codex.join("plugins/cache/tjentic/rust/local");
    fs::create_dir_all(&installed).unwrap();
    let crashed = codex.join(format!("plugins/tj-staging-{key}/copy-crashed/tree"));
    fs::create_dir_all(&crashed).unwrap();

    let held = rig.hold(&Place::Codex(codex.clone()), me()).unwrap();

    let replica = &held[0];
    let marketplace = format!("tj-{key}-{}", replica.generation());
    assert_eq!(replica.marketplace(), Some(marketplace.as_str()));
    assert_eq!(
        replica.folder(),
        codex
            .join("plugins/cache")
            .join(&marketplace)
            .join("rust")
            .join(&RUST[..7])
    );
    assert!(
        replica
            .folder()
            .join("skills/conventions/naming/SKILL.md")
            .is_file()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(replica.folder().join("hooks/start.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "a hook stays executable");
    }
    assert!(!crashed.exists(), "the staging a crash left is cleared");
    assert!(installed.is_dir(), "Codex's own install is left alone");
    assert_eq!(rig.github.tarball_requests(), 1);
    let own = rig.hold(&Place::Own, me()).unwrap();
    assert_eq!(
        rig.github.tarball_requests(),
        1,
        "TJ's own copy was the source"
    );
    assert!(own[0].folder().starts_with(rig.state()));
}

#[test]
fn another_state_folders_codex_copies_are_never_touched() {
    let rig = Rig::new();
    let codex = rig.codex();
    let theirs = codex.join("plugins/cache/tj-0123456789abcdef-0000000001/rust/aaaaaaa");
    fs::create_dir_all(&theirs).unwrap();

    rig.hold(&Place::Codex(codex.clone()), me()).unwrap();
    rig.sweep(&[codex]);

    assert!(theirs.is_dir());
}

#[test]
fn a_folder_tj_cannot_vouch_for_is_deleted_and_fetched_again() {
    let rig = Rig::new();
    let stray = rig.state().join("revisions/rust/0000000099-aaaaaaa");
    fs::create_dir_all(&stray).unwrap();

    rig.sweep(&[]);

    assert!(!stray.exists());
}

#[test]
fn an_unchanged_marketplace_costs_one_304_and_a_moved_pin_is_used_next() {
    let rig = Rig::new();
    let mut store = rig.store();

    let first = rig.remote().read(&mut store, Utc::now()).unwrap();
    let again = rig.remote().read(&mut store, Utc::now()).unwrap();
    rig.github.marketplace(SECOND, &[("rust", MOVED)]);
    let moved = rig.remote().read(&mut store, Utc::now()).unwrap();

    assert_eq!(first.commit.as_str(), FIRST);
    assert_eq!(again, first);
    assert_eq!(
        rig.github
            .requests("/repos/tjentic/marketplace/commits/HEAD"),
        [200, 304, 200]
    );
    assert_eq!(
        rig.github
            .requests("/repos/tjentic/marketplace/contents/")
            .len(),
        2,
        "only a new commit's manifest is fetched"
    );
    assert_eq!(moved.commit.as_str(), SECOND);
    let rust = Name::parse("rust").unwrap();
    assert_eq!(
        moved
            .marketplace
            .plugin(&rust)
            .unwrap()
            .pin()
            .commit()
            .as_str(),
        MOVED
    );
    assert_eq!(moved.stale, None);
}

#[test]
fn offline_a_session_uses_the_marketplace_last_read_and_says_why() {
    let rig = Rig::new();
    let mut store = rig.store();
    rig.remote().read(&mut store, Utc::now()).unwrap();
    rig.github.state().down = true;

    let offline = rig.remote().read(&mut store, Utc::now()).unwrap();

    assert_eq!(offline.commit.as_str(), FIRST);
    assert!(offline.stale.unwrap().contains("503"));
}

#[test]
fn offline_with_nothing_read_before_refuses() {
    let rig = Rig::new();
    rig.github.state().down = true;

    assert!(rig.remote().read(&mut rig.store(), Utc::now()).is_err());
}

#[test]
fn a_new_manifest_tj_refuses_is_refused_by_name_not_passed_over() {
    let rig = Rig::new();
    let mut store = rig.store();
    rig.remote().read(&mut store, Utc::now()).unwrap();
    {
        let mut state = rig.github.state();
        state.head = SECOND.to_owned();
        state.manifests.insert(
            SECOND.to_owned(),
            format!(
                r#"{{"name": "tjentic", "plugins": [{{"name": "rust", "source": {{"source": "url", "url": "https://gitlab.com/tjentic/rust-standards.git", "sha": "{MOVED}"}}}}]}}"#
            ),
        );
    }

    let refused = rig.remote().read(&mut store, Utc::now()).unwrap_err();

    assert!(matches!(refused, PinsError::Refused(_)), "{refused:?}");
    let why = refused.display_full().to_string();
    assert!(why.contains("rust") && why.contains(SECOND), "{why}");
}

#[test]
fn a_store_that_cannot_keep_a_new_marketplace_refuses_rather_than_use_the_last_read() {
    let rig = Rig::new();
    rig.remote().read(&mut rig.store(), Utc::now()).unwrap();
    rig.github.marketplace(SECOND, &[("rust", MOVED)]);
    let mut connection =
        SqliteConnection::establish(rig.state().join("store.sqlite3").to_str().unwrap()).unwrap();
    for event in ["INSERT", "UPDATE"] {
        sql_query(format!(
            "CREATE TRIGGER refuse_{event} BEFORE {event} ON marketplace \
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END"
        ))
        .execute(&mut connection)
        .unwrap();
    }

    let refused = rig.remote().read(&mut rig.store(), Utc::now()).unwrap_err();

    assert!(matches!(refused, PinsError::Store(_)), "{refused:?}");
}

#[test]
fn a_new_copy_never_takes_the_number_of_a_folder_left_from_before_a_reset() {
    let rig = Rig::new();
    fs::create_dir_all(rig.state().join("revisions/rust/0000000041-ccccccc")).unwrap();
    let key = Endpoint::key(&rig.state());
    fs::create_dir_all(rig.codex().join(format!("plugins/cache/tj-{key}-50"))).unwrap();

    let own = rig.hold_uncleared(&Place::Own).unwrap();
    let codex = rig.hold_uncleared(&Place::Codex(rig.codex())).unwrap();

    assert_eq!(own[0].generation().get(), 42);
    assert_eq!(codex[0].generation().get(), 51);
}

#[test]
fn a_source_corrected_at_the_same_commit_is_not_taken_for_the_old_copy() {
    let rig = Rig::new();
    let mut store = rig.store();
    let revision = Revision::new(Name::parse("rust").unwrap(), Pin::parse(RUST).unwrap());
    let old = Source::folder(
        Repository::parse("tjentic/rust-standards").unwrap(),
        "plugins/old",
    )
    .unwrap();
    let corrected = Source::folder(
        Repository::parse("tjentic/rust-standards").unwrap(),
        "plugins/rust",
    )
    .unwrap();
    let folder = rig.state().join("revisions/rust/old");
    {
        let mut state = rig.github.state();
        state.manifests.insert(
            FIRST.to_owned(),
            format!(
                r#"{{"name": "tjentic", "plugins": [{{"name": "rust", "source": {{"source": "git-subdir", "url": "https://github.com/tjentic/rust-standards.git", "path": "plugins/old", "sha": "{RUST}"}}}}]}}"#
            ),
        );
    }
    let listed = rig
        .remote()
        .read(&mut store, Utc::now())
        .unwrap()
        .marketplace
        .plugin(revision.plugin())
        .cloned()
        .unwrap();
    assert_eq!(listed.source(), &old);
    store
        .record_copy(
            &listed,
            None,
            &Contents::default(),
            0,
            |_| folder.clone(),
            Utc::now(),
        )
        .unwrap();

    assert!(
        store
            .newest_copy(&revision, &corrected, None)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store
            .newest_copy(&revision, &old, None)
            .unwrap()
            .unwrap()
            .source,
        old
    );
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_cleared_never_stops_a_hold() {
    use std::os::unix::fs::PermissionsExt;

    let rig = Rig::new();
    let stuck = rig.state().join("revisions/rust/0000000099-aaaaaaa/locked");
    fs::create_dir_all(&stuck).unwrap();
    fs::write(stuck.join("file"), "kept").unwrap();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o555)).unwrap();

    let held = rig.hold_leniently(&Place::Own);

    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o755)).unwrap();
    let held = held.unwrap();
    assert!(
        held[0]
            .folder()
            .join(".claude-plugin/plugin.json")
            .is_file()
    );
    assert!(stuck.join("file").is_file(), "left for the next sweep");
}

#[cfg(unix)]
#[test]
fn a_copy_with_a_file_tj_cannot_read_is_replaced() {
    use std::os::unix::fs::PermissionsExt;

    let rig = Rig::new();
    let first = rig.hold(&Place::Own, me()).unwrap();
    let hidden = first[0].folder().join("skills/conventions/naming/SKILL.md");
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000)).unwrap();

    let second = rig.hold(&Place::Own, me());

    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o644)).unwrap();
    let second = second.unwrap();
    assert_ne!(first[0].folder(), second[0].folder());
    assert_eq!(
        fs::read_to_string(
            second[0]
                .folder()
                .join("skills/conventions/naming/SKILL.md")
        )
        .unwrap(),
        "# Naming\n"
    );
}

#[cfg(unix)]
#[test]
fn a_state_folder_moved_behind_a_link_keeps_its_copies_and_their_names() {
    let rig = Rig::new();
    let (session, holder) = holder_process();
    let own = rig.hold(&Place::Own, holder).unwrap();
    let codex = rig.hold(&Place::Codex(rig.codex()), holder).unwrap();
    let before = rig.state();
    let moved = rig.root.path().join("state-moved");
    fs::rename(&before, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &before).unwrap();
    let marketplace = codex[0].marketplace().unwrap().to_owned();

    let again = rig.hold(&Place::Codex(rig.codex()), me()).unwrap();

    end(session);
    let own_now = moved.join(own[0].folder().strip_prefix(&before).unwrap());
    assert!(
        own_now.join(".claude-plugin/plugin.json").is_file(),
        "TJ's own copy stays"
    );
    assert_eq!(
        again[0].folder(),
        codex[0].folder(),
        "the copy in use is used again"
    );
    assert_eq!(again[0].marketplace(), Some(marketplace.as_str()));
    assert!(
        rig.codex()
            .join("plugins/cache")
            .join(&marketplace)
            .is_dir(),
        "the name given is the one on disk"
    );
}

/// Through a real runtime process, the only writer of the copies.
#[cfg(unix)]
mod runtime {
    use std::{ffi::OsString, os::unix::fs::MetadataExt, os::unix::fs::PermissionsExt};

    use tj::{
        domain::plugin::ports::Revisions,
        ipc::link::{Connector, Copies as Runtime},
    };

    use super::*;
    use crate::Reaper;

    /// Starts this rig's runtime from `tj`, with a runtime folder of its own, since the
    /// connector passes its own environment on.
    fn connector(rig: &Rig) -> Connector {
        let run = rig.root.path().join("run");
        fs::create_dir_all(&run).unwrap();
        let state = rig.state();
        let user = fs::metadata(rig.root.path()).unwrap().uid();
        let endpoint = Endpoint::locate(Some(&run), &std::env::temp_dir(), user, &state).unwrap();
        let script = rig.root.path().join("start-tj");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nXDG_RUNTIME_DIR='{}' exec '{}' \"$@\"\n",
                run.display(),
                env!("CARGO_BIN_EXE_tj")
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let arguments: Vec<OsString> = vec![
            "--state".into(),
            state.clone().into(),
            "runtime".into(),
            "--grace".into(),
            "30".into(),
        ];
        Connector::new(endpoint, script, arguments, state)
    }

    #[test]
    fn two_sessions_asking_at_once_cause_one_download_through_the_runtime() {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        let plugins = rig.marketplace_plugins(&mut rig.store());
        let first = Runtime::new(connector(&rig), rig.archives()).unwrap();
        let second = Runtime::new(connector(&rig), rig.archives()).unwrap();
        let codex = Place::Codex(rig.codex());

        let (one, two, three) = crate::tokio().block_on(async {
            tokio::join!(
                first.hold(&Place::Own, &plugins),
                second.hold(&Place::Own, &plugins),
                second.hold(&codex, &plugins)
            )
        });

        let (one, two, three) = (one.unwrap(), two.unwrap(), three.unwrap());
        assert_eq!(rig.github.tarball_requests(), 1);
        assert_eq!(one[0].folder(), two[0].folder());
        assert!(one[0].folder().join(".claude-plugin/plugin.json").is_file());
        assert!(three[0].folder().starts_with(rig.codex()));
        assert_eq!(
            rig.store().holds().unwrap().len(),
            2,
            "one hold per copy for this process"
        );
    }

    #[test]
    fn a_session_keeps_the_store_from_being_reset_while_it_uses_its_copies() {
        let rig = Rig::new();
        let session = Runtime::new(connector(&rig), rig.archives()).unwrap();
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(rig.state().join("store.sqlite3.lock"))
            .unwrap();

        assert!(
            matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)),
            "a reset needs the lock alone"
        );
        drop(session);
        lock.try_lock().unwrap();
    }
}
