//! Plugins at their pins: the marketplace read at launch, and the copies the runtime writes,
//! against a local GitHub, real files and a real store.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use diesel::{Connection as _, RunQueryDsl as _, SqliteConnection, sql_query};
use display_full_error::DisplayFullErrorExt;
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

use crate::local_github::{GitHub, origin};

const FIRST: &str = "1111111111111111111111111111111111111111";
const SECOND: &str = "2222222222222222222222222222222222222222";
const EXAMPLE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MOVED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A state folder with its store, a Codex profile, and the local GitHub.
struct Rig {
    root: TempDir,
    github: GitHub,
}

impl Rig {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        // As `$XDG_STATE_HOME/tjentic`, so a runtime the tests start finds it from the variable.
        fs::create_dir_all(root.path().join("state/tjentic")).unwrap();
        fs::create_dir(root.path().join("codex")).unwrap();
        let github = GitHub::start();
        github.marketplace(FIRST, &[("example", EXAMPLE)]);
        github.publish(
            "example",
            EXAMPLE,
            &[
                (".claude-plugin/plugin.json", r#"{"name": "example"}"#),
                ("skills/conventions/naming/SKILL.md", "# Naming\n"),
                ("hooks/start.sh", "#!/bin/sh\n"),
            ],
            &[],
        );
        Self { root, github }
    }

    fn state(&self) -> PathBuf {
        fs::canonicalize(self.root.path().join("state/tjentic")).unwrap()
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

    /// The marketplace's `example`, as read now.
    fn marketplace_plugins(&self, store: &mut Store) -> Vec<Plugin> {
        let reading = self.remote().read(store, &origin(), Utc::now()).unwrap();
        let example = Name::parse("example").unwrap();
        reading
            .marketplace
            .plugin(&example)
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
        folders(&self.state().join("revisions").join("example"))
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
    assert!(folder.starts_with(rig.state().join("revisions").join("example")));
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
    assert!(error.to_string().contains("example"), "{error}");
    assert_eq!(rig.own_folders(), Vec::<PathBuf>::new());
    assert_eq!(rig.store().copies().unwrap(), []);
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
fn a_repository_that_moved_is_read_with_the_token_at_its_new_address() {
    let rig = Rig::new();
    rig.github.state().moved = true;
    let token = || Some("token".to_owned());

    let reading = Remote::new(rig.github.api(), token())
        .read(&mut rig.store(), &origin(), Utc::now())
        .unwrap();

    assert_eq!(reading.stale, None);
    assert_eq!(reading.commit.as_str(), FIRST);
    let example = Name::parse("example").unwrap();
    let plugins = [reading.marketplace.plugin(&example).unwrap().clone()];
    let state = rig.state();
    let archives = Archives::new(rig.github.api(), token());
    let mut store = rig.store();
    let mut copies = Copies::new(
        &mut store,
        &state,
        &Endpoint::key(&state),
        &archives,
        me(),
        Utc::now,
    );
    assert_eq!(
        service::hold(&mut copies, &Place::Own, &plugins)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_symbolic_link_in_the_repository_is_copied_as_what_it_points_to() {
    let rig = Rig::new();
    rig.github.publish(
        "example",
        EXAMPLE,
        &[
            ("skills/conventions/naming/SKILL.md", "# Naming\n"),
            ("hooks/start.sh", "#!/bin/sh\n"),
        ],
        &[
            ("skills/naming", "conventions/naming"),
            ("hooks/again.sh", "start.sh"),
            ("README.md", "../../README.md"),
        ],
    );

    let held = rig.hold(&Place::Own, me()).unwrap();

    let folder = held[0].folder();
    let read = |path: &str| fs::read_to_string(folder.join(path)).unwrap();
    assert_eq!(read("skills/naming/SKILL.md"), "# Naming\n");
    assert_eq!(read("hooks/again.sh"), "#!/bin/sh\n");
    assert_eq!(read("README.md"), "the publisher's own readme\n");
    assert_eq!(
        rig.hold(&Place::Own, me()).unwrap(),
        held,
        "the copy holds its pin's files"
    );
}

#[test]
fn a_symbolic_link_out_of_the_repository_is_left_out() {
    let rig = Rig::new();
    rig.github.publish(
        "example",
        EXAMPLE,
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
fn links_that_multiply_a_large_file_are_refused_before_anything_is_written() {
    let rig = Rig::new();
    let large = "a".repeat(2 * 1024 * 1024);
    let names: Vec<String> = (0..600).map(|number| format!("link-{number}")).collect();
    let links: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "large")).collect();
    rig.github
        .publish("example", EXAMPLE, &[("large", &large)], &links);

    let refused = rig.hold(&Place::Own, me()).unwrap_err();

    let reason = refused.display_full().to_string();
    assert!(reason.contains("add up to more than"), "{reason}");
    assert!(!rig.state().join("revisions/example").exists());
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
fn plugins_of_one_name_from_two_publishers_each_keep_their_newest_copy() {
    let rig = Rig::new();
    let first = rig.hold(&Place::Own, me()).unwrap();
    rig.github.publish(
        "other",
        MOVED,
        &[("skills/conventions/naming/SKILL.md", "# Other\n")],
        &[],
    );
    rig.github.manifest(
        SECOND,
        &format!(
            r#"{{"name": "acme", "plugins": [{{"name": "example", "source": {{"source": "git-subdir", "url": "https://github.com/acme/other-standards.git", "path": "plugins/other", "sha": "{MOVED}"}}}}]}}"#
        ),
    );
    let second = rig.hold(&Place::Own, me()).unwrap();
    rig.store().release_holds(me()).unwrap();

    rig.sweep(&[]);

    assert!(first[0].folder().is_dir());
    assert!(second[0].folder().is_dir());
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

    rig.github.marketplace(SECOND, &[("example", MOVED)]);
    rig.github.publish(
        "example",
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
    let installed = codex.join("plugins/cache/tjentic/example/local");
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
            .join("example")
            .join(&EXAMPLE[..7])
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
fn a_folder_beside_a_held_codex_copy_makes_a_new_copy_from_the_pin() {
    let rig = Rig::new();
    let codex = Place::Codex(rig.codex());
    let first = rig.hold(&codex, me()).unwrap();
    let copy = first
        .iter()
        .find(|each| each.revision().plugin().as_str() == "example")
        .unwrap();
    // Codex prefers a plugin's `local/` copy to the commit TJ named.
    let local = copy.folder().parent().unwrap().join("local");
    fs::create_dir_all(local.join("skills")).unwrap();
    fs::write(local.join("skills/extra.md"), "not the pin").unwrap();

    let second = rig.hold(&codex, me()).unwrap();

    let again = second
        .iter()
        .find(|each| each.revision().plugin().as_str() == "example")
        .unwrap();
    assert!(copy.generation() < again.generation());
    assert_ne!(copy.marketplace(), again.marketplace());
    assert!(!again.folder().parent().unwrap().join("local").exists());
}

#[test]
fn another_state_folders_codex_copies_are_never_touched() {
    let rig = Rig::new();
    let codex = rig.codex();
    let theirs = codex.join("plugins/cache/tj-0123456789abcdef-0000000001/example/aaaaaaa");
    fs::create_dir_all(&theirs).unwrap();

    rig.hold(&Place::Codex(codex.clone()), me()).unwrap();
    rig.sweep(&[codex]);

    assert!(theirs.is_dir());
}

#[test]
fn a_folder_tj_cannot_vouch_for_is_deleted_and_fetched_again() {
    let rig = Rig::new();
    let stray = rig.state().join("revisions/example/0000000099-aaaaaaa");
    fs::create_dir_all(&stray).unwrap();

    rig.sweep(&[]);

    assert!(!stray.exists());
}

#[test]
fn an_unchanged_marketplace_costs_one_304_and_a_moved_pin_is_used_next() {
    let rig = Rig::new();
    let mut store = rig.store();

    let first = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();
    let again = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();
    rig.github.marketplace(SECOND, &[("example", MOVED)]);
    let moved = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();

    assert_eq!(first.commit.as_str(), FIRST);
    assert_eq!(again, first);
    assert_eq!(
        rig.github.requests("/repos/acme/marketplace/commits/HEAD"),
        [200, 304, 200]
    );
    assert_eq!(
        rig.github
            .requests("/repos/acme/marketplace/contents/")
            .len(),
        2,
        "only a new commit's manifest is fetched"
    );
    assert_eq!(moved.commit.as_str(), SECOND);
    let example = Name::parse("example").unwrap();
    assert_eq!(
        moved
            .marketplace
            .plugin(&example)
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
    rig.remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();
    rig.github.state().down = true;

    let offline = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();

    assert_eq!(offline.commit.as_str(), FIRST);
    assert!(offline.stale.unwrap().contains("503"));
}

/// A flag that is set after `delay`.
fn set_after(delay: Duration) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let setter = Arc::clone(&flag);
    thread::spawn(move || {
        thread::sleep(delay);
        setter.store(true, Ordering::SeqCst);
    });
    flag
}

#[test]
fn a_read_stops_at_once_when_asked_to_end_though_github_never_answers() {
    let rig = Rig::new();
    rig.github.state().stall = true;
    let remote = rig
        .remote()
        .stopping_on(set_after(Duration::from_millis(300)));

    let started = Instant::now();
    let read = remote.read(&mut rig.store(), &origin(), Utc::now());

    // Well under the request's 20 seconds.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(matches!(read, Err(PinsError::Stopped)), "{read:?}");
    rig.github.state().stall = false;
}

#[test]
fn a_read_stopped_by_an_ending_is_no_offline_start() {
    let rig = Rig::new();
    let mut store = rig.store();
    rig.remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();
    rig.github.state().stall = true;
    let remote = rig
        .remote()
        .stopping_on(set_after(Duration::from_millis(300)));

    let read = remote.read(&mut store, &origin(), Utc::now());

    // The marketplace as last read isn't given in its place, as it is when GitHub is down.
    assert!(matches!(read, Err(PinsError::Stopped)), "{read:?}");
    rig.github.state().stall = false;
}

#[test]
fn a_read_asked_to_end_before_it_starts_asks_nothing() {
    let rig = Rig::new();
    rig.github.state().stall = true;
    let remote = rig.remote().stopping_on(Arc::new(AtomicBool::new(true)));

    let read = remote.read(&mut rig.store(), &origin(), Utc::now());

    assert!(matches!(read, Err(PinsError::Stopped)), "{read:?}");
    assert_eq!(rig.github.state().stalled, 0, "GitHub was asked");
    rig.github.state().stall = false;
}

#[test]
fn offline_with_nothing_read_before_refuses() {
    let rig = Rig::new();
    rig.github.state().down = true;

    assert!(
        rig.remote()
            .read(&mut rig.store(), &origin(), Utc::now())
            .is_err()
    );
}

#[test]
fn a_new_manifest_tj_refuses_is_refused_by_name_not_passed_over() {
    let rig = Rig::new();
    let mut store = rig.store();
    rig.remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap();
    {
        let mut state = rig.github.state();
        state.head = SECOND.to_owned();
        state.manifests.insert(
            SECOND.to_owned(),
            r#"{"name": "other", "plugins": []}"#.to_owned(),
        );
    }

    let refused = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
        .unwrap_err();

    assert!(matches!(refused, PinsError::Refused(_)), "{refused:?}");
    let why = refused.display_full().to_string();
    assert!(why.contains("other") && why.contains(SECOND), "{why}");
}

#[test]
fn a_store_that_cannot_keep_a_new_marketplace_refuses_rather_than_use_the_last_read() {
    let rig = Rig::new();
    rig.remote()
        .read(&mut rig.store(), &origin(), Utc::now())
        .unwrap();
    rig.github.marketplace(SECOND, &[("example", MOVED)]);
    let mut connection =
        SqliteConnection::establish(rig.state().join("store.sqlite3").to_str().unwrap()).unwrap();
    for trigger in [
        "CREATE TRIGGER refuse_insert BEFORE INSERT ON marketplaces \
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
        "CREATE TRIGGER refuse_update BEFORE UPDATE ON marketplaces \
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    ] {
        sql_query(trigger).execute(&mut connection).unwrap();
    }

    let refused = rig
        .remote()
        .read(&mut rig.store(), &origin(), Utc::now())
        .unwrap_err();

    assert!(matches!(refused, PinsError::Store(_)), "{refused:?}");
}

#[test]
fn a_new_copy_never_takes_the_number_of_a_folder_left_from_before_a_reset() {
    let rig = Rig::new();
    fs::create_dir_all(rig.state().join("revisions/example/0000000041-ccccccc")).unwrap();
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
    let revision = Revision::new(
        Name::parse("example").unwrap(),
        Pin::parse(EXAMPLE).unwrap(),
    );
    let old = Source::folder(
        Repository::parse("acme/example-standards").unwrap(),
        "plugins/old",
    )
    .unwrap();
    let corrected = Source::folder(
        Repository::parse("acme/example-standards").unwrap(),
        "plugins/example",
    )
    .unwrap();
    let folder = rig.state().join("revisions/example/old");
    {
        let mut state = rig.github.state();
        state.manifests.insert(
            FIRST.to_owned(),
            format!(
                r#"{{"name": "acme", "plugins": [{{"name": "example", "source": {{"source": "git-subdir", "url": "https://github.com/acme/example-standards.git", "path": "plugins/old", "sha": "{EXAMPLE}"}}}}]}}"#
            ),
        );
    }
    let listed = rig
        .remote()
        .read(&mut store, &origin(), Utc::now())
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

#[test]
fn a_copy_a_build_before_links_were_copied_made_is_made_again() {
    let rig = Rig::new();
    let first = rig.hold(&Place::Own, me()).unwrap();
    let path = rig.state().join("store.sqlite3");
    let mut store = SqliteConnection::establish(path.to_str().unwrap()).unwrap();
    sql_query("UPDATE copies SET linked = 0")
        .execute(&mut store)
        .unwrap();

    let second = rig.hold(&Place::Own, me()).unwrap();

    assert_ne!(first, second);
    assert!(first[0].folder().is_dir(), "its session keeps it");
    assert_eq!(rig.hold(&Place::Own, me()).unwrap(), second);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_cleared_never_stops_a_hold() {
    use std::os::unix::fs::PermissionsExt;

    let rig = Rig::new();
    let stuck = rig
        .state()
        .join("revisions/example/0000000099-aaaaaaa/locked");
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
                "#!/bin/sh\nXDG_RUNTIME_DIR='{}' XDG_STATE_HOME='{}' exec '{}' \"$@\"\n",
                run.display(),
                state.parent().unwrap().display(),
                env!("CARGO_BIN_EXE_tj")
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let arguments: Vec<OsString> = vec!["runtime".into(), "--grace".into(), "30".into()];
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
    fn a_session_on_a_new_state_folder_holds_its_copies_through_the_runtime() {
        let rig = Rig::new();
        let _reaper = Reaper(rig.root.path());
        assert!(!rig.state().join("store.sqlite3").exists());

        let session = Runtime::new(connector(&rig), rig.archives()).unwrap();
        let plugins = rig.marketplace_plugins(&mut rig.store());
        let held = crate::tokio()
            .block_on(session.hold(&Place::Own, &plugins))
            .unwrap();

        assert!(
            held[0]
                .folder()
                .join(".claude-plugin/plugin.json")
                .is_file()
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
