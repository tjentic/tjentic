//! `tj-listener recover --open`, against real `SQLite`, Git and processes and a stand-in `kitten`.

#![cfg(unix)]

use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

use diesel::{RunQueryDsl, sql_query, sql_types::Text};

use super::sessions::Bench;

const KITTEN: &str = include_str!("fixtures/kitten.sh");
const LAUNCHER: &str = "/installed/bin/tj";

/// How a session's last launch stands when `tj recover --open` runs.
#[derive(Clone, Copy)]
enum Launch {
    /// Ended as its launcher recorded.
    Ended(&'static str),
    /// Never ended, and its process is gone: lost.
    Lost,
    /// Still running.
    Running,
}

/// A repository with sessions recorded in it, and a stand-in `kitten` that records the tabs
/// `tj recover --open` asks for.
struct Rig {
    bench: Bench,
    repo: PathBuf,
    kitten: PathBuf,
    sessions: u32,
    /// Whether a session's launches are marked started, as the launcher does. A launch from
    /// before the mark was recorded has none.
    marks_started: bool,
    /// Seconds `tj recover` waits for a reopened tab's client to start.
    timeout: u32,
}

/// `git` in `directory`, which must succeed.
fn git(directory: &Path, args: &[&str]) -> String {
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
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository at `path` with one commit.
fn init(path: &Path) -> PathBuf {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "--quiet"]);
    git(path, &["commit", "--quiet", "--allow-empty", "-m", "start"]);
    path.canonicalize().unwrap()
}

impl Rig {
    fn new() -> Self {
        let bench = Bench::new();
        let repo = init(&bench.path("repo"));
        let kitten = bench.path("bin");
        fs::create_dir_all(&kitten).unwrap();
        let script = kitten.join("kitten");
        fs::write(&script, KITTEN).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            bench,
            repo,
            kitten,
            sessions: 0,
            marks_started: true,
            timeout: 10,
        }
    }

    /// A worktree of the repository at `.worktrees/<name>` on a new branch of that name.
    fn worktree(&self, name: &str) -> PathBuf {
        let folder = self.repo.join(".worktrees").join(name);
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                name,
                folder.to_str().unwrap(),
            ],
        );
        folder.canonicalize().unwrap()
    }

    /// A worktree of the repository at `.worktrees/<name>` with a detached `HEAD`, as a launch
    /// that records no branch leaves it.
    fn detached_worktree(&self, name: &str) -> PathBuf {
        let folder = self.repo.join(".worktrees").join(name);
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                folder.to_str().unwrap(),
            ],
        );
        folder.canonicalize().unwrap()
    }

    /// Record a session that ran in `folder`, with `parent` as the session that started it, and
    /// leave its launch as `launch` says. Returns the session's native ID.
    fn session(&mut self, folder: &Path, launch: Launch, parent: Option<&str>) -> String {
        self.sessions += 1;
        let id = format!("019a0000-0000-7000-8000-{:012}", self.sessions);
        let launch_id = format!("019a0000-0000-7000-8000-{:012}", 1000 + self.sessions);
        self.bench.transcript(&id, folder, "Work on the widget");
        let wrapper = self.bench.process();
        let wrapper_text = wrapper.to_string();
        let mut open = vec![
            "sessions",
            "open",
            "--launch-id",
            &launch_id,
            "--host",
            "claude",
            "--wrapper-pid",
            &wrapper_text,
            "--session",
            &id,
        ];
        let parent = parent.map(|parent| format!("claude:{parent}"));
        if let Some(parent) = &parent {
            open.extend(["--parent", parent]);
        }
        let profiles = self.bench.profiles();
        open.extend(profiles.iter().map(String::as_str));
        self.bench.ok(&open);
        // The launcher marks the client started once it has run on for a few seconds.
        if self.marks_started {
            self.bench
                .ok(&["sessions", "started", "--launch-id", &launch_id]);
        }
        match launch {
            Launch::Ended(reason) => {
                self.bench.ok(&[
                    "sessions",
                    "end",
                    "--launch-id",
                    &launch_id,
                    "--reason",
                    reason,
                ]);
            }
            Launch::Lost => self.bench.stop(wrapper),
            Launch::Running => {}
        }
        id
    }

    /// Another launch of `session`, as a resume makes, left as `ended` says. The client is marked
    /// started unless `started` says otherwise. `n` tells launches apart.
    fn relaunch(&mut self, session: &str, n: u32, started: bool, ended: &str) {
        let launch = format!("019a0000-0000-7000-8000-{:012}", 5000 + n);
        let wrapper = self.bench.process().to_string();
        let profiles = self.bench.profiles();
        let mut open = vec![
            "sessions",
            "open",
            "--launch-id",
            &launch,
            "--host",
            "claude",
            "--wrapper-pid",
            &wrapper,
            "--session",
            session,
        ];
        open.extend(profiles.iter().map(String::as_str));
        self.bench.ok(&open);
        if started {
            self.bench
                .ok(&["sessions", "started", "--launch-id", &launch]);
        }
        self.bench
            .ok(&["sessions", "end", "--launch-id", &launch, "--reason", ended]);
    }

    /// Remove what Claude saved of `session`, as when its terminal stopped before the first
    /// prompt, or Claude has cleaned up its transcripts.
    fn forget(&self, session: &str) {
        fs::remove_file(
            self.bench
                .path(&format!("claude/projects/fixture/{session}.jsonl")),
        )
        .unwrap();
    }

    /// A new worktree `.worktrees/<name>`, and a session recorded in it as `session` records one.
    fn in_worktree(
        &mut self,
        name: &str,
        launch: Launch,
        parent: Option<&str>,
    ) -> (PathBuf, String) {
        let folder = self.worktree(name);
        let session = self.session(&folder, launch, parent);
        (folder, session)
    }

    /// Set what is recorded of a session's work, as the work module will.
    fn work(&self, session: &str, work: &str) {
        let outcome = if work == "finished" {
            ", outcome='declared', declarer='you', summary='done', finished_at='2026-12-03T00:00:00Z'"
        } else {
            ""
        };
        sql_query(format!(
            "UPDATE sessions SET work='{work}'{outcome} WHERE native_id=?"
        ))
        .bind::<Text, _>(session)
        .execute(&mut self.bench.db())
        .unwrap();
    }

    /// `tj-listener recover --open` in `directory`, as it runs in a Kitty window 7 that Kitty lists
    /// unless `lists` says otherwise, with scratch state and client folders.
    fn recover_in(&self, directory: &Path, lists: &str, extra: &[(&str, &str)]) -> Output {
        let timeout = self.timeout.to_string();
        let options = [
            "--open",
            "--launcher",
            LAUNCHER,
            "--start-timeout",
            &timeout,
        ];
        self.run_in(directory, lists, &options, extra)
    }

    /// `tj-listener recover` with `options` in `directory`, as it runs in a Kitty window 7 that
    /// Kitty lists unless `lists` says otherwise, with scratch state and client folders.
    fn run_in(
        &self,
        directory: &Path,
        lists: &str,
        options: &[&str],
        extra: &[(&str, &str)],
    ) -> Output {
        self.command_in(directory, lists, options, extra)
            .output()
            .unwrap()
    }

    /// The command [`Self::run_in`] runs.
    fn command_in(
        &self,
        directory: &Path,
        lists: &str,
        options: &[&str],
        extra: &[(&str, &str)],
    ) -> Command {
        let bench = &self.bench;
        let scratch = |name: &str| {
            let folder = bench.path(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj-listener"));
        command
            .arg("--state")
            .arg(bench.state())
            .arg("recover")
            .args(options)
            .args(bench.profiles())
            .current_dir(directory)
            .env_remove("LOCALAPPDATA")
            .env_remove("APPDATA")
            .env_remove("XDG_CONFIG_HOME")
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.kitten.display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env("XDG_STATE_HOME", scratch("scratch-state"))
            .env("CLAUDE_CONFIG_DIR", scratch("scratch-claude"))
            .env("CODEX_HOME", scratch("scratch-codex"))
            .env("KITTY_LISTEN_ON", "unix:/nowhere/kitty.sock")
            .env("KITTY_WINDOW_ID", "7")
            .env("FAKE_KITTEN_DIR", &self.kitten)
            .env("FAKE_KITTEN_WINDOWS", lists)
            .env("FAKE_KITTEN_BIND", "1")
            .env("FAKE_KITTEN_START", "1")
            .env("TJ_FIXTURE_DIR", bench.root.path())
            .env("FAKE_TJ_LISTENER", env!("CARGO_BIN_EXE_tj-listener"))
            .env("FAKE_TJ_STATE", bench.state())
            .env("FAKE_CLAUDE_PROFILE", bench.path("claude"));
        for (name, value) in extra {
            command.env(name, value);
        }
        command
    }

    fn recover(&self) -> Output {
        self.recover_in(&self.repo, r#"{"id":7}"#, &[])
    }

    /// Every `kitten` call so far, each as its arguments.
    fn calls(&self) -> Vec<Vec<String>> {
        let Ok(text) = fs::read_to_string(self.kitten.join("calls")) else {
            return Vec::new();
        };
        let mut calls: Vec<Vec<String>> = Vec::new();
        for line in text.lines() {
            if line == "CALL" {
                calls.push(Vec::new());
            } else {
                calls.last_mut().unwrap().push(line.to_owned());
            }
        }
        calls
    }

    /// The tabs opened, each as its `launch` arguments.
    fn tabs(&self) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|call| call.get(3).is_some_and(|command| command == "launch"))
            .collect()
    }

    /// The native IDs of the sessions whose tabs were opened.
    fn opened(&self) -> BTreeSet<String> {
        self.tabs()
            .iter()
            .map(|tab| {
                value(tab, "--var")
                    .trim_start_matches("tj_session=claude:")
                    .to_owned()
            })
            .collect()
    }
}

/// The argument after `flag`.
fn value<'a>(call: &'a [String], flag: &str) -> &'a str {
    let at = call.iter().position(|argument| argument == flag).unwrap();
    &call[at + 1]
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn succeeded(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    stdout(output)
}

/// What a command printed when it opened every tab it could and reported the rest.
fn reported(output: &Output) -> String {
    assert!(!output.status.success(), "{}", stdout(output));
    stdout(output)
}

fn set(ids: &[&String]) -> BTreeSet<String> {
    ids.iter().map(|id| (*id).clone()).collect()
}

#[test]
fn open_reopens_exactly_the_sessions_whose_tab_stopped_while_open() {
    let mut rig = Rig::new();
    let (hung_up_in, hung_up) = rig.in_worktree("hung-up", Launch::Ended("hangup"), None);
    let primary = rig.repo.clone();
    let terminated_in_primary = rig.session(&primary, Launch::Ended("terminated"), None);
    let (_, quit) = rig.in_worktree("quit", Launch::Ended("quit"), None);
    let (_, closed_tab) = rig.in_worktree("closed", Launch::Ended("tab-closed"), None);
    let (_, finished_by_tj) = rig.in_worktree("finished", Launch::Ended("finished"), None);
    let (_, running) = rig.in_worktree("running", Launch::Running, None);
    let (_, subagent) = rig.in_worktree("subagent", Launch::Ended("hangup"), Some(&hung_up));
    let (_, finished_work) = rig.in_worktree("done", Launch::Ended("hangup"), None);
    let (_, unknown_work) = rig.in_worktree("unknown", Launch::Ended("crashed"), None);
    let (lost_in, lost) = rig.in_worktree("lost", Launch::Lost, None);
    let (_, before_endings) = rig.in_worktree("old", Launch::Ended("closed"), None);
    rig.work(&finished_work, "finished");
    rig.work(&unknown_work, "unknown");
    // Another repository's stopped sessions are named, never opened.
    let other = init(&rig.bench.path("other"));
    let elsewhere = rig.session(&other, Launch::Ended("hangup"), None);

    let printed = succeeded(&rig.recover());

    assert_eq!(
        rig.opened(),
        set(&[&hung_up, &terminated_in_primary, &lost]),
        "{printed}"
    );
    for stays in [
        &quit,
        &closed_tab,
        &finished_by_tj,
        &subagent,
        &finished_work,
        &unknown_work,
        &before_endings,
        &elsewhere,
    ] {
        assert!(!rig.opened().contains(stays.as_str()), "{stays}: {printed}");
    }
    assert_eq!(printed.matches("Reopened ").count(), 3, "{printed}");
    assert!(printed.contains("its terminal hung up"), "{printed}");
    assert!(printed.contains("it was terminated"), "{printed}");
    assert!(printed.contains("its process is gone"), "{printed}");
    assert!(
        printed.contains(&format!("Already open   claude:{running}")),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", other.display())),
        "{printed}"
    );
    // Each tab is opened in the recorded folder of its session, with Kitty's window and no hold.
    let tabs = rig.tabs();
    assert_eq!(tabs.len(), 3);
    for tab in &tabs {
        let session = value(tab, "--var").trim_start_matches("tj_session=claude:");
        let folder = if session == hung_up {
            &hung_up_in
        } else if session == terminated_in_primary {
            &primary
        } else {
            &lost_in
        };
        assert_eq!(value(tab, "--cwd"), folder.to_str().unwrap());
        assert_eq!(value(tab, "--match"), "window_id:7");
        assert_eq!(
            &tab[..5],
            [
                "@",
                "--to",
                "unix:/nowhere/kitty.sock",
                "launch",
                "--type=tab"
            ]
        );
        assert!(tab.contains(&"--keep-focus".to_owned()));
        assert!(!tab.contains(&"--hold".to_owned()));
        let command = &tab[tab.iter().position(|argument| argument == "--").unwrap() + 1..];
        assert_eq!(
            command,
            [LAUNCHER, "recover", "--resume", session, "--pause-on-error"]
        );
    }
    // Every reopened session is picked up: its launch is recorded.
    for session in [&hung_up, &terminated_in_primary, &lost] {
        assert_eq!(
            rig.bench.count(&format!(
                "SELECT count(*) FROM launches l JOIN sessions s ON l.session = s.id \
                 WHERE s.native_id = '{session}'"
            )),
            2
        );
    }
}

#[test]
fn a_reopened_tab_forwards_the_scratch_state_it_was_opened_with() {
    let mut rig = Rig::new();
    let a = rig.worktree("a");
    rig.session(&a, Launch::Ended("hangup"), None);
    succeeded(&rig.recover());
    let tab = &rig.tabs()[0];
    let forwarded: BTreeSet<&str> = tab
        .iter()
        .enumerate()
        .filter(|(_, argument)| *argument == "--env")
        .map(|(at, _)| tab[at + 1].as_str())
        .collect();
    let scratch = |name: &str| rig.bench.path(name).display().to_string();
    for (variable, folder) in [
        ("XDG_STATE_HOME", "scratch-state"),
        ("CLAUDE_CONFIG_DIR", "scratch-claude"),
        ("CODEX_HOME", "scratch-codex"),
    ] {
        assert!(
            forwarded.contains(format!("{variable}={}", scratch(folder)).as_str()),
            "{forwarded:?}"
        );
    }
    assert!(forwarded.iter().any(|entry| entry.starts_with("PATH=")));
    // Variables the recovering TJ doesn't have are not made up, and are removed from the tab's
    // environment, so a value in Kitty's own never stands in for them: a bare name does that.
    for unset in ["LOCALAPPDATA", "APPDATA", "XDG_CONFIG_HOME"] {
        assert!(forwarded.contains(unset), "{forwarded:?}");
        assert!(
            !forwarded
                .iter()
                .any(|entry| entry.starts_with(&format!("{unset}="))),
            "{forwarded:?}"
        );
    }
}

#[test]
fn a_missing_worktree_is_made_only_where_git_registers_one_or_under_worktrees() {
    let mut rig = Rig::new();
    let clone = rig.bench.path("clone");
    git(&rig.repo, &["branch", "fix/42"]);
    git(&rig.repo, &["branch", "fix/43"]);
    git(
        rig.bench.root.path(),
        &[
            "clone",
            "--quiet",
            rig.repo.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let clone = clone.canonicalize().unwrap();
    // These folders are beside the checkout, not under `.worktrees/`.
    let mut sibling = |name: &str, branch: &str| {
        let folder = rig.bench.path(&format!("clone.worktrees/{name}"));
        git(
            &clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "--track",
                "-b",
                branch,
                folder.to_str().unwrap(),
                &format!("origin/{branch}"),
            ],
        );
        let folder = folder.canonicalize().unwrap();
        let session = rig.session(&folder, Launch::Ended("terminated"), None);
        (folder, session)
    };
    let (registered, kept) = sibling("fix-42", "fix/42");
    let (forgotten, pruned) = sibling("fix-43", "fix/43");
    // Git still registers the first folder, and has forgotten the second.
    fs::remove_dir_all(&forgotten).unwrap();
    git(&clone, &["worktree", "prune"]);
    git(&clone, &["branch", "--quiet", "-D", "fix/43"]);
    fs::remove_dir_all(&registered).unwrap();

    let printed = succeeded(&rig.recover_in(&clone, r#"{"id":7}"#, &[]));

    assert_eq!(rig.opened(), set(&[&kept]), "{printed}");
    // Git still registers it, so it is written again in place.
    assert!(
        printed.contains("written again where Git still registers it"),
        "{printed}"
    );
    assert_eq!(git(&registered, &["branch", "--show-current"]), "fix/42");
    assert!(!forgotten.exists());
    assert!(
        printed.contains(&format!("Not opened     claude:{pruned}")),
        "{printed}"
    );
    // Git has forgotten that folder.
    assert!(
        printed.contains("Git no longer registers it, so TJ can't restore it"),
        "{printed}"
    );
}

#[test]
fn a_registered_folder_deleted_on_another_branch_comes_back_on_it_and_is_refused() {
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    // The session moved on to `topic-2`, which TJ never recorded, and the folder was deleted.
    git(&folder, &["switch", "--quiet", "-c", "topic-2"]);
    fs::remove_dir_all(&folder).unwrap();
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    // Git's registration was kept, and the folder is back on what it held, not on `topic`.
    assert_eq!(git(&folder, &["branch", "--show-current"]), "topic-2");
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains("its worktree holds topic-2, not topic"),
        "{printed}"
    );
    assert!(
        printed.contains("written again where Git still registers it"),
        "{printed}"
    );
}

#[test]
fn a_detached_registered_folder_comes_back_detached_and_is_refused() {
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    git(&folder, &["switch", "--quiet", "--detach"]);
    fs::remove_dir_all(&folder).unwrap();
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains("its worktree holds a detached HEAD, not topic"),
        "{printed}"
    );
}

#[test]
fn two_registered_folders_outside_worktrees_are_both_restored_in_one_run() {
    let mut rig = Rig::new();
    let mut elsewhere = |name: &str| {
        let folder = rig.bench.path(name);
        git(
            &rig.repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                name,
                folder.to_str().unwrap(),
            ],
        );
        let folder = folder.canonicalize().unwrap();
        let session = rig.session(&folder, Launch::Ended("hangup"), None);
        (folder, session)
    };
    let (first, one) = elsewhere("first");
    let (second, two) = elsewhere("second");
    fs::remove_dir_all(&first).unwrap();
    fs::remove_dir_all(&second).unwrap();
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&one, &two]), "{printed}");
    assert_eq!(git(&first, &["branch", "--show-current"]), "first");
    assert_eq!(git(&second, &["branch", "--show-current"]), "second");
}

#[test]
fn a_deleted_nested_repository_is_not_a_worktree_of_this_one_and_not_this_repositorys_session() {
    let mut rig = Rig::new();
    git(&rig.repo, &["branch", "feature"]);
    let nested = rig.repo.join("vendor/lib");
    init(&nested);
    git(&nested, &["switch", "--quiet", "-c", "feature"]);
    let session = rig.session(&nested, Launch::Ended("hangup"), None);
    // The outer repository has a branch of the same name, and the nested one is deleted.
    fs::remove_dir_all(&nested).unwrap();
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(!nested.exists());
    // It was in no worktree of this repository, and in neither folder TJ places them in, so
    // its session is not this repository's to reopen or to list.
    assert!(!printed.contains(&session), "{printed}");
}

#[test]
fn a_deleted_clone_under_worktrees_is_never_replaced_by_a_worktree_of_the_outer_repository() {
    let mut rig = Rig::new();
    // The outer repository has a branch of the name the clone's session recorded, and no
    // worktree holds it.
    git(&rig.repo, &["branch", "feature"]);
    let clone = rig.repo.join(".worktrees/clone");
    init(&clone);
    git(&clone, &["switch", "--quiet", "-c", "feature"]);
    let session = rig.session(&clone, Launch::Ended("hangup"), None);
    fs::remove_dir_all(&clone).unwrap();
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(!clone.exists(), "{printed}");
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains("Git no longer registers it, so TJ can't restore it"),
        "{printed}"
    );
}

#[test]
fn a_directory_missing_from_a_present_or_recreated_worktree_is_reported_and_no_tab_opens() {
    let mut rig = Rig::new();
    let present = rig.worktree("present");
    let removed = rig.worktree("removed");
    let mut deeper = |folder: &Path| {
        let directory = folder.join("build/out");
        fs::create_dir_all(&directory).unwrap();
        let session = rig.session(&directory, Launch::Ended("hangup"), None);
        fs::remove_dir_all(folder.join("build")).unwrap();
        session
    };
    let in_present = deeper(&present);
    let in_removed = deeper(&removed);
    fs::remove_dir_all(&removed).unwrap();
    let intact = rig.worktree("intact");
    let kept = rig.session(&intact, Launch::Ended("hangup"), None);

    let printed = reported(&rig.recover());

    assert_eq!(rig.opened(), set(&[&kept]), "{printed}");
    for session in [&in_present, &in_removed] {
        assert!(
            printed.contains(&format!("Not opened     claude:{session}")),
            "{printed}"
        );
    }
    assert_eq!(
        printed.matches("is missing from its worktree").count(),
        2,
        "{printed}"
    );
    // The restored worktree is reported though its tab was not opened.
    assert!(removed.exists());
    assert!(
        printed.contains("its worktree was written again where Git still registers it"),
        "{printed}"
    );
}

#[test]
fn what_was_done_to_a_folder_is_reported_whether_or_not_its_tab_is_picked_up() {
    let mut rig = Rig::new();
    let gone = rig.worktree("gone");
    let on_gone = rig.session(&gone, Launch::Ended("hangup"), None);
    fs::remove_dir_all(&gone).unwrap();
    let repo = rig.repo.clone();
    let on_primary = rig.session(&repo, Launch::Ended("hangup"), None);
    git(&repo, &["switch", "--quiet", "-c", "later"]);
    // The tabs open and no launcher records a launch.
    rig.timeout = 1;
    let printed = reported(&rig.recover_in(&rig.repo, r#"{"id":7}"#, &[("FAKE_KITTEN_BIND", "")]));
    for session in [&on_gone, &on_primary] {
        assert!(
            printed.contains(&format!("Not opened     claude:{session}")),
            "{printed}"
        );
    }
    assert!(
        printed.contains("its worktree was written again where Git still registers it"),
        "{printed}"
    );
    assert!(
        printed.contains("its branch was main; it holds later now"),
        "{printed}"
    );
}

#[test]
fn a_worktree_with_no_recorded_branch_opens_as_it_is_and_says_so() {
    let mut rig = Rig::new();
    let folder = rig.detached_worktree("detached");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
    assert!(printed.contains("no branch was recorded"), "{printed}");
}

#[test]
fn a_folder_that_is_not_the_sessions_is_reported_and_nothing_is_opened_there() {
    let mut rig = Rig::new();
    let other_branch = rig.worktree("topic");
    let replaced = rig.worktree("replaced");
    let first = rig.session(&other_branch, Launch::Ended("hangup"), None);
    let second = rig.session(&replaced, Launch::Ended("hangup"), None);
    git(&other_branch, &["switch", "--quiet", "-c", "elsewhere"]);
    git(
        &rig.repo,
        &["worktree", "remove", "--force", replaced.to_str().unwrap()],
    );
    fs::create_dir_all(&replaced).unwrap();

    let printed = reported(&rig.recover());

    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(printed.contains(&format!("Not opened     claude:{first}")));
    assert!(printed.contains("holds elsewhere, not topic"), "{printed}");
    assert!(printed.contains(&format!("Not opened     claude:{second}")));
    assert!(
        printed.contains("no worktree of this repository now"),
        "{printed}"
    );
    assert!(!rig.repo.join(".worktrees/replaced/.git").exists());
}

#[test]
fn a_primary_checkout_that_switched_branch_opens_as_recorded_and_says_so() {
    let mut rig = Rig::new();
    let repo = rig.repo.clone();
    let session = rig.session(&repo, Launch::Ended("hangup"), None);
    git(&repo, &["switch", "--quiet", "-c", "later"]);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
    assert!(
        printed.contains("its branch was main; it holds later now"),
        "{printed}"
    );
}

#[test]
fn two_sessions_recorded_in_one_worktree_both_reopen_there() {
    let mut rig = Rig::new();
    let folder = rig.worktree("shared");
    let first = rig.session(&folder, Launch::Ended("hangup"), None);
    let second = rig.session(&folder, Launch::Lost, None);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&first, &second]), "{printed}");
    for tab in rig.tabs() {
        assert_eq!(value(&tab, "--cwd"), folder.to_str().unwrap());
    }
}

#[test]
fn a_reopen_cut_off_before_its_client_started_leaves_the_session_as_it_was_for_the_next_run() {
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    // The first run opens its tab, and a shutdown hangs the tab up before the client started:
    // its launch ends `not-started`.
    let cut_off = rig.recover_in(
        &rig.repo,
        r#"{"id":7}"#,
        &[
            ("FAKE_KITTEN_START", ""),
            ("FAKE_KITTEN_END", "not-started"),
        ],
    );
    assert!(!cut_off.status.success());
    assert_eq!(rig.opened(), set(&[&session]));
    // The launch that never started counts for nothing: the next run reopens the session.
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.tabs().len(), 2, "{printed}");
    assert!(
        printed.contains(&format!("Reopened       claude:{session}")),
        "{printed}"
    );
}

#[test]
fn a_session_whose_host_holds_no_conversation_to_resume_is_listed_and_not_opened() {
    let mut rig = Rig::new();
    let (_, resumable) = rig.in_worktree("resumable", Launch::Ended("hangup"), None);
    // A `tj claude` that stopped before its first prompt has bound a session and has no
    // transcript, and Claude may remove a transcript later.
    let (_, before_the_prompt) = rig.in_worktree("early", Launch::Ended("hangup"), None);
    rig.forget(&before_the_prompt);
    let (empty_in, no_turns) = rig.in_worktree("empty", Launch::Lost, None);
    rig.bench.transcript_without_turns(&no_turns, &empty_in);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&resumable]), "{printed}");
    for session in [&before_the_prompt, &no_turns] {
        assert!(
            printed.contains(&format!("Not opened     claude:{session}")),
            "{printed}"
        );
    }
    assert_eq!(
        printed
            .matches("nothing to resume: the host holds no conversation with a turn in it")
            .count(),
        2,
        "{printed}"
    );
    // Nothing failed to open, so the command succeeded, and the next run says the same.
    let again = succeeded(&rig.recover());
    assert!(again.contains("nothing to resume"), "{again}");
}

#[test]
fn a_codex_session_is_resumable_while_its_thread_and_rollout_are_there() {
    const THREAD: &str = "019b0000-0000-7000-8000-000000000001";
    let mut cases = Vec::new();
    for (name, listed, rollout) in [
        ("both", true, true),
        ("no rollout file", true, false),
        ("not listed", false, true),
    ] {
        let mut rig = Rig::new();
        let folder = rig.worktree("codex");
        let file = rig.bench.path("rollout.jsonl");
        fs::write(&file, "{}\n").unwrap();
        rig.bench
            .thread_with_rollout(THREAD, &folder, "Work", 1_800_000_000, Some(&file));
        let (wrapper, profiles) = (rig.bench.process().to_string(), rig.bench.profiles());
        let mut open = vec![
            "sessions",
            "open",
            "--launch-id",
            "019b0000-0000-7000-8000-000000009001",
            "--host",
            "codex",
            "--wrapper-pid",
            &wrapper,
            "--session",
            THREAD,
        ];
        open.extend(profiles.iter().map(String::as_str));
        rig.bench.ok(&open);
        let launch = ["--launch-id", "019b0000-0000-7000-8000-000000009001"];
        rig.bench
            .ok(&[&["sessions", "started"], &launch[..]].concat());
        rig.bench
            .ok(&[&["sessions", "end", "--reason", "hangup"], &launch[..]].concat());
        if !listed {
            fs::remove_file(rig.bench.path(&format!("find-{THREAD}.json"))).unwrap();
        }
        if !rollout {
            fs::remove_file(&file).unwrap();
        }
        // The tab opens, and no launcher records the session: only whether a tab opened matters.
        let output = rig.recover_in(&rig.repo, r#"{"id":7}"#, &[("FAKE_KITTEN_BIND", "")]);
        cases.push((name, rig.tabs().len(), stdout(&output)));
    }
    assert_eq!(cases[0].1, 1, "{}", cases[0].2);
    for (name, tabs, printed) in &cases[1..] {
        assert_eq!(*tabs, 0, "{name}: {printed}");
        assert!(printed.contains("nothing to resume"), "{name}: {printed}");
    }
}

#[test]
fn a_session_with_nothing_to_open_needs_no_kitty() {
    let mut rig = Rig::new();
    let (_, early) = rig.in_worktree("early", Launch::Ended("hangup"), None);
    rig.forget(&early);
    let output = rig.recover_in(&rig.repo, r#"{"id":3}"#, &[("KITTY_LISTEN_ON", "")]);
    let printed = succeeded(&output);
    assert!(printed.contains("nothing to resume"), "{printed}");
}

#[test]
fn the_recorded_branch_is_the_last_launchs_and_never_an_older_ones() {
    // Launched on `topic`, then on a detached `HEAD`: no branch is recorded, and the folder
    // opens as it is.
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let detached = rig.session(&folder, Launch::Ended("hangup"), None);
    git(&folder, &["switch", "--quiet", "--detach"]);
    rig.relaunch(&detached, 1, true, "hangup");
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&detached]), "{printed}");
    assert!(printed.contains("no branch was recorded"), "{printed}");
}

/// A session whose only launch has no start mark, as before TJ recorded one, and that ended as
/// `launch` says: it is refused on another branch, so its branch was recorded.
fn an_unmarked_launch_records_its_branch(launch: Launch) {
    let mut rig = Rig::new();
    rig.marks_started = false;
    let folder = rig.worktree("topic");
    rig.session(&folder, launch, None);
    git(&folder, &["switch", "--quiet", "-c", "elsewhere"]);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(printed.contains("holds elsewhere, not topic"), "{printed}");
}

#[test]
fn a_launch_from_before_the_mark_was_recorded_still_records_its_branch() {
    an_unmarked_launch_records_its_branch(Launch::Ended("hangup"));
}

#[test]
fn a_lost_launch_with_no_ending_and_no_mark_still_records_its_branch() {
    an_unmarked_launch_records_its_branch(Launch::Lost);
}

/// Record a process of Claude's own that has `session` open.
fn claude_has_open(rig: &mut Rig, session: &str) {
    // Claude announces the session in a record of its own process, which started before it.
    let process = rig.bench.process();
    let recorded = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
        + 5_000;
    let records = rig.bench.path("claude/sessions");
    fs::create_dir_all(&records).unwrap();
    fs::write(
        records.join(format!("{process}.json")),
        serde_json::json!({"pid": process, "sessionId": session, "startedAt": recorded})
            .to_string(),
    )
    .unwrap();
}

#[test]
fn a_session_a_process_outside_tj_has_open_is_listed_as_open_and_given_no_tab() {
    let mut rig = Rig::new();
    let (_, outside) = rig.in_worktree("outside", Launch::Ended("hangup"), None);
    let (_, other) = rig.in_worktree("other", Launch::Ended("hangup"), None);
    claude_has_open(&mut rig, &outside);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&other]), "{printed}");
    assert!(
        printed.contains(&format!("Already open   claude:{outside}")),
        "{printed}"
    );
}

#[test]
fn a_session_open_outside_tj_alone_is_not_followed_by_a_claim_that_none_stopped() {
    let mut rig = Rig::new();
    let (_, outside) = rig.in_worktree("outside", Launch::Ended("hangup"), None);
    claude_has_open(&mut rig, &outside);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(
        printed.contains(&format!("Already open   claude:{outside}")),
        "{printed}"
    );
    assert!(
        !printed.contains("No session of this repository"),
        "{printed}"
    );
}

#[test]
fn another_repositorys_sessions_are_counted_from_tjs_records_without_asking_their_hosts() {
    let mut rig = Rig::new();
    let a = rig.worktree("a");
    rig.session(&a, Launch::Ended("hangup"), None);
    let counted = init(&rig.bench.path("counted"));
    rig.session(&counted, Launch::Ended("hangup"), None);
    let other = init(&rig.bench.path("other"));
    let early = rig.session(&other, Launch::Ended("hangup"), None);
    rig.forget(&early);
    let printed = succeeded(&rig.recover());
    assert!(
        printed.contains(&format!(
            "1 session in {} may also reopen",
            counted.display()
        )),
        "{printed}"
    );
    // Whether its host still holds its conversation is not asked: it may reopen there.
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", other.display())),
        "{printed}"
    );
}

#[test]
fn another_repository_is_named_by_its_checkout_whose_git_folder_is_elsewhere() {
    let mut rig = Rig::new();
    let a = rig.worktree("a");
    rig.session(&a, Launch::Ended("hangup"), None);
    // As a submodule's is: its Git folder is not a `.git` inside its checkout.
    let other = rig.bench.path("other");
    fs::create_dir_all(&other).unwrap();
    let separate = rig.bench.path("separate-git-dir");
    git(
        &other,
        &[
            "init",
            "--quiet",
            "--separate-git-dir",
            separate.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    let other = other.canonicalize().unwrap();
    rig.session(&other, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", other.display())),
        "{printed}"
    );
    assert!(!printed.contains("separate-git-dir"), "{printed}");
}

#[test]
fn an_independent_repository_cloned_under_worktrees_is_its_own_and_is_named() {
    let mut rig = Rig::new();
    let clone = init(&rig.repo.join(".worktrees/independent"));
    rig.session(&clone, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", clone.display())),
        "{printed}"
    );
    assert!(!printed.contains("Not opened"), "{printed}");
}

#[test]
fn a_tab_that_never_binds_its_session_is_reported_with_what_tj_saw() {
    let mut rig = Rig::new();
    let (a, b) = (rig.worktree("a"), rig.worktree("b"));
    let never = rig.session(&a, Launch::Ended("hangup"), None);
    let also = rig.session(&b, Launch::Ended("hangup"), None);
    // The tabs open, but no launcher records a launch.
    rig.timeout = 1;
    let output = rig.recover_in(&rig.repo, r#"{"id":7}"#, &[("FAKE_KITTEN_BIND", "")]);
    let printed = stdout(&output);
    assert!(!output.status.success(), "{printed}");
    assert!(
        printed.contains(&format!("Not opened     claude:{never}")),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("Not opened     claude:{also}")),
        "{printed}"
    );
    assert!(
        printed.contains("no launch recorded the session in time"),
        "{printed}"
    );
    assert!(
        stderr(&output).contains("2 of 2 sessions were not opened"),
        "{}",
        stderr(&output)
    );
    assert!(!printed.contains("Reopened "), "{printed}");
}

#[test]
fn a_launch_whose_client_never_started_is_not_reported_reopened() {
    let mut rig = Rig::new();
    let (_, bound_only) = rig.in_worktree("bound-only", Launch::Ended("hangup"), None);
    // The launch binds the session and then ends, as one does when its client refuses to start.
    let output = rig.recover_in(
        &rig.repo,
        r#"{"id":7}"#,
        &[
            ("FAKE_KITTEN_START", ""),
            ("FAKE_KITTEN_END", "not-started"),
        ],
    );
    let printed = reported(&output);
    assert!(
        printed.contains(&format!("Not opened     claude:{bound_only}")),
        "{printed}"
    );
    assert!(printed.contains("the client never started"), "{printed}");
    assert!(!printed.contains("Reopened "), "{printed}");
}

#[test]
fn a_launch_that_binds_but_never_starts_its_client_is_reported_after_the_wait() {
    let mut rig = Rig::new();
    let (_, started) = rig.in_worktree("started", Launch::Ended("hangup"), None);
    // Long enough for a loaded machine to bind the launch before the wait ends.
    rig.timeout = 5;
    let output = rig.recover_in(&rig.repo, r#"{"id":7}"#, &[("FAKE_KITTEN_START", "")]);
    let printed = reported(&output);
    assert!(
        printed.contains(&format!("Not opened     claude:{started}")),
        "{printed}"
    );
    assert!(
        printed.contains("the client had not started in time"),
        "{printed}"
    );
}

#[test]
fn nothing_opens_unless_kitty_lists_the_window_and_the_refusal_says_what_it_found() {
    let mut rig = Rig::new();
    let a = rig.worktree("a");
    let session = rig.session(&a, Launch::Ended("hangup"), None);
    // A window Kitty doesn't list.
    let output = rig.recover_in(&rig.repo, r#"{"id":3}"#, &[]);
    assert!(!output.status.success());
    // What it found is shown before the refusal, so the session can be resumed by hand.
    assert!(
        stdout(&output).contains(&format!("Stopped        claude:{session}  {}", a.display())),
        "{}",
        stdout(&output)
    );
    assert!(
        stderr(&output).contains("Kitty lists no window 7"),
        "{}",
        stderr(&output)
    );
    assert_eq!(rig.opened(), BTreeSet::new());
    // Outside Kitty, and a window that isn't a number.
    for (variable, value, said) in [
        ("KITTY_LISTEN_ON", "", "KITTY_LISTEN_ON is not set"),
        (
            "KITTY_WINDOW_ID",
            "seven",
            "KITTY_WINDOW_ID is `seven`, not a window number",
        ),
    ] {
        let output = rig.recover_in(&rig.repo, r#"{"id":7}"#, &[(variable, value)]);
        assert!(!output.status.success());
        assert!(stderr(&output).contains(said), "{}", stderr(&output));
    }
    assert_eq!(rig.opened(), BTreeSet::new());
    // With nothing to reopen there is nothing to refuse.
    let quiet = Rig::new();
    let output = quiet.recover_in(&quiet.repo, r#"{"id":3}"#, &[("KITTY_LISTEN_ON", "")]);
    assert!(stdout(&output).contains("No session of this repository stopped while open"));
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn outside_a_repository_it_refuses_and_points_at_the_listing() {
    let rig = Rig::new();
    let plain = rig.bench.path("plain");
    fs::create_dir_all(&plain).unwrap();
    let output = rig.recover_in(&plain, r#"{"id":7}"#, &[]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("is not in a Git repository"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("tj recover"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn any_checkout_of_the_repository_finds_its_sessions() {
    let mut rig = Rig::new();
    let (a, b) = (rig.worktree("a"), rig.worktree("b"));
    let session = rig.session(&a, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover_in(&b, r#"{"id":7}"#, &[]));
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
}

#[test]
fn five_sessions_reopen_in_about_the_time_of_one() {
    let mut rig = Rig::new();
    for name in ["one", "two", "three", "four", "five"] {
        let folder = rig.worktree(name);
        rig.session(&folder, Launch::Ended("hangup"), None);
    }
    let started = Instant::now();
    // Each launcher takes two seconds to start, as a client does.
    let printed =
        succeeded(&rig.recover_in(&rig.repo, r#"{"id":7}"#, &[("FAKE_KITTEN_DELAY", "2")]));
    let took = started.elapsed();
    assert_eq!(printed.matches("Reopened ").count(), 5, "{printed}");
    assert!(took >= Duration::from_secs(2), "{took:?}");
    assert!(
        took < Duration::from_secs(8),
        "five sequential starts take 10 seconds: {took:?}"
    );
}

#[test]
fn listing_options_still_list_and_reopen_nothing() {
    let mut rig = Rig::new();
    let (_, stopped) = rig.in_worktree("stopped", Launch::Ended("hangup"), None);
    for options in [
        &["--list"][..],
        &["--limit", "5"],
        &["--all", "--json"],
        &[],
    ] {
        let output = rig.run_in(&rig.repo, r#"{"id":7}"#, options, &[]);
        let printed = succeeded(&output);
        assert!(printed.contains(&stopped), "{options:?}: {printed}");
        assert!(!printed.contains("Reopened"), "{options:?}: {printed}");
    }
    assert_eq!(rig.calls().len(), 0);
}

#[test]
fn open_cannot_be_combined_with_listing_options() {
    let rig = Rig::new();
    let output = rig.run_in(
        &rig.repo,
        r#"{"id":7}"#,
        &["--open", "--launcher", LAUNCHER, "--list"],
        &[],
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn a_restore_cut_off_while_it_writes_leaves_no_half_worktree_and_the_next_run_restores_it() {
    use std::os::unix::fs::PermissionsExt;

    let mut rig = Rig::new();
    fs::write(rig.repo.join("tracked"), "committed").unwrap();
    git(&rig.repo, &["add", "tracked"]);
    git(&rig.repo, &["commit", "--quiet", "-m", "Tracked"]);
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    fs::remove_dir_all(&folder).unwrap();
    // A `git` that stalls while the files are written, and says which process stalls.
    let real = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let stand_in = rig.bench.path("stand-in-git");
    fs::create_dir_all(&stand_in).unwrap();
    let stalled = rig.bench.path("stalled");
    let script = stand_in.join("git");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = checkout-index ]; then echo $$ > '{}'; exec sleep 60; fi\ndone\nexec {} \"$@\"\n",
            stalled.display(),
            real.trim()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}:{}",
        stand_in.display(),
        rig.kitten.display(),
        std::env::var("PATH").unwrap()
    );
    let mut command = rig.command_in(
        &rig.repo,
        r#"{"id":7}"#,
        &["--open", "--launcher", LAUNCHER],
        &[("PATH", &path)],
    );
    let mut running = command.spawn().unwrap();
    for _ in 0..400 {
        if stalled.exists() && !fs::read_to_string(&stalled).unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let stalled_pid = fs::read_to_string(&stalled).unwrap();
    // The run is cut off, as by a power cut or a kill, while the files are being written.
    running.kill().unwrap();
    running.wait().unwrap();
    Command::new("kill")
        .arg(stalled_pid.trim())
        .status()
        .unwrap();
    assert!(!folder.exists(), "half a worktree is in its place");
    assert!(
        rig.repo.join(".worktrees/topic.tj-restoring").exists(),
        "the leftover is beside it"
    );
    // The next run finds the registration as it was, and restores the whole worktree.
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
    assert_eq!(
        fs::read_to_string(folder.join("tracked")).unwrap(),
        "committed"
    );
    assert_eq!(git(&folder, &["ls-files", "--deleted"]), "");
    assert!(!rig.repo.join(".worktrees/topic.tj-restoring").exists());
}

#[cfg(unix)]
#[test]
fn a_codex_server_that_did_not_answer_is_not_asked_again_for_each_session() {
    use std::{ffi::OsString, os::unix::fs::PermissionsExt as _};

    use tj_listener::{
        domain::{
            owner::Host,
            session::{Handle, ports::Conversations},
        },
        history::{Hosts, claude},
    };

    let tmp = tempfile::tempdir().unwrap();
    let starts = tmp.path().join("starts");
    let script = tmp.path().join("codex.sh");
    fs::write(
        &script,
        format!("echo started >> '{}'\nexit 1\n", starts.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
    let command: Vec<OsString> = vec!["sh".into(), script.into_os_string()];
    let mut hosts = Hosts::new(
        claude::Profile::new(tmp.path().join("claude")),
        Some(command),
    );
    let sessions: Vec<Handle> = (1..=3)
        .map(|n| {
            Handle::new(
                Host::Codex,
                format!("019b0000-0000-7000-8000-{n:012}").parse().unwrap(),
            )
        })
        .collect();
    let mut said = Vec::new();
    for session in sessions {
        let error = hosts.is_resumable(session).unwrap_err();
        said.push(std::error::Error::source(&error).map(ToString::to_string));
    }
    // It was started for the first session, and the rest were told at once.
    assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 1);
    for later in &said[1..] {
        let later = later.as_deref().unwrap();
        assert!(later.starts_with("Codex didn't answer"), "{later}");
    }
}

#[test]
fn an_old_sibling_folder_that_now_holds_something_else_is_not_opened() {
    let mut rig = Rig::new();
    let clone = rig.bench.path("proj");
    git(&rig.repo, &["branch", "fix/1"]);
    git(&rig.repo, &["branch", "fix/2"]);
    git(
        rig.bench.root.path(),
        &[
            "clone",
            "--quiet",
            rig.repo.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let clone = clone.canonicalize().unwrap();
    let mut sibling = |name: &str, branch: &str| {
        let folder = rig.bench.path(&format!("proj.worktrees/{name}"));
        git(
            &clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "--track",
                "-b",
                branch,
                folder.to_str().unwrap(),
                &format!("origin/{branch}"),
            ],
        );
        let folder = folder.canonicalize().unwrap();
        let session = rig.session(&folder, Launch::Ended("hangup"), None);
        (folder, session)
    };
    let (unrelated, _) = sibling("fix-1", "fix/1");
    let (plain, two) = sibling("fix-2", "fix/2");
    // Git has forgotten both, and the paths hold another repository and a plain folder.
    fs::remove_dir_all(&unrelated).unwrap();
    fs::remove_dir_all(&plain).unwrap();
    git(&clone, &["worktree", "prune"]);
    init(&unrelated);
    fs::create_dir(&plain).unwrap();
    let printed = succeeded(&rig.recover_in(&clone, r#"{"id":7}"#, &[]));
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    // The other repository is another's, and named; the plain folder is in no repository, so
    // nothing opens there or is said of it.
    assert!(
        printed.contains(&format!(
            "1 session in {} may also reopen",
            unrelated.display()
        )),
        "{printed}"
    );
    assert!(!printed.contains(&two), "{printed}");
}

#[test]
fn a_session_below_a_pruned_sibling_worktree_is_still_this_repositorys() {
    let mut rig = Rig::new();
    let clone = rig.bench.path("proj");
    git(&rig.repo, &["branch", "fix"]);
    git(
        rig.bench.root.path(),
        &[
            "clone",
            "--quiet",
            rig.repo.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let clone = clone.canonicalize().unwrap();
    let folder = rig.bench.path("proj.worktrees/fix");
    git(
        &clone,
        &[
            "worktree",
            "add",
            "--quiet",
            "--track",
            "-b",
            "fix",
            folder.to_str().unwrap(),
            "origin/fix",
        ],
    );
    let directory = folder.canonicalize().unwrap().join("src");
    fs::create_dir(&directory).unwrap();
    let session = rig.session(&directory, Launch::Ended("hangup"), None);
    fs::remove_dir_all(&folder).unwrap();
    git(&clone, &["worktree", "prune"]);
    let printed = succeeded(&rig.recover_in(&clone, r#"{"id":7}"#, &[]));
    // It is listed, not dropped as another repository's.
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        !printed.contains("No session of this repository"),
        "{printed}"
    );
}

#[cfg(unix)]
#[test]
fn a_second_open_for_the_same_repository_refuses_and_opens_nothing_twice() {
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    // The first run opens its tab, and waits for a launch that never binds.
    let mut first = rig
        .command_in(
            &rig.repo,
            r#"{"id":7}"#,
            &["--open", "--launcher", LAUNCHER, "--start-timeout", "20"],
            &[("FAKE_KITTEN_BIND", "")],
        )
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if !rig.tabs().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(rig.opened(), set(&[&session]));
    let second = rig.recover();
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("another `tj recover --open` is running for this repository"),
        "{}",
        stderr(&second)
    );
    assert_eq!(rig.tabs().len(), 1, "a session was opened twice");
}

#[test]
fn a_worktree_moved_by_hand_is_reported_where_it_went_and_nothing_is_written_at_its_old_path() {
    let mut rig = Rig::new();
    let old = rig.worktree("a");
    let session = rig.session(&old, Launch::Ended("hangup"), None);
    // `mv .worktrees/a .worktrees/b`, with no `git worktree repair`.
    let new = old.with_file_name("b");
    fs::rename(&old, &new).unwrap();
    let printed = reported(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(!old.exists(), "{printed}");
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("it was moved to {}", new.display())),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("git worktree repair {}", new.display())),
        "{printed}"
    );
}

#[test]
fn a_session_recorded_before_work_was_tracked_is_tracked_once_a_resume_starts_and_then_reopened() {
    let mut rig = Rig::new();
    let folder = rig.worktree("topic");
    let session = rig.session(&folder, Launch::Ended("hangup"), None);
    // Upgraded: recorded before TJ recorded work, so its work is unknown.
    rig.work(&session, "unknown");
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    // A resume whose client never started, as when the standards check failed, tracks nothing.
    rig.relaunch(&session, 1, false, "not-started");
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    // `tj recover --resume` runs a launch whose client starts, and its tab is then lost to a
    // shutdown.
    rig.relaunch(&session, 2, true, "hangup");
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
}

#[test]
fn a_session_left_as_it_is_for_its_removed_worktree_or_other_branch_is_not_a_failure() {
    let mut rig = Rig::new();
    let (_, kept) = rig.in_worktree("kept", Launch::Ended("hangup"), None);
    let (removed, gone) = rig.in_worktree("removed", Launch::Ended("hangup"), None);
    let (moved_on, other) = rig.in_worktree("moved-on", Launch::Ended("hangup"), None);
    // The worktree was removed on purpose, so Git has forgotten it, and another is on a branch
    // the session never had.
    git(
        &rig.repo,
        &["worktree", "remove", "--force", removed.to_str().unwrap()],
    );
    git(&moved_on, &["switch", "--quiet", "-c", "elsewhere"]);
    let printed = succeeded(&rig.recover());
    assert_eq!(rig.opened(), set(&[&kept]), "{printed}");
    for session in [&gone, &other] {
        assert!(
            printed.contains(&format!("Not opened     claude:{session}")),
            "{printed}"
        );
    }
}

#[test]
fn a_client_that_started_and_exited_at_once_is_reported_as_started_and_then_exited() {
    let mut rig = Rig::new();
    let (_, session) = rig.in_worktree("topic", Launch::Ended("hangup"), None);
    // The launcher writes the start with the ending, in one call, a second after it bound the
    // session: polls in between see a launch that has not started, never one started and not
    // ended.
    let printed = reported(&rig.recover_in(
        &rig.repo,
        r#"{"id":7}"#,
        &[("FAKE_KITTEN_EXIT_AT_ONCE", "1"), ("FAKE_KITTEN_HOLD", "1")],
    ));
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains("its client started, and then exited"),
        "{printed}"
    );
}

#[cfg(unix)]
#[test]
fn ctrl_c_while_waiting_for_the_tabs_reports_what_was_done_and_exits_130() {
    use std::process::Stdio;

    let mut rig = Rig::new();
    let restored = rig.worktree("restored");
    let first = rig.session(&restored, Launch::Ended("hangup"), None);
    let (_, second) = rig.in_worktree("other", Launch::Ended("hangup"), None);
    fs::remove_dir_all(&restored).unwrap();
    // Its tabs open, and no launcher ever binds: TJ waits for them.
    let running = rig
        .command_in(
            &rig.repo,
            r#"{"id":7}"#,
            &["--open", "--launcher", LAUNCHER, "--start-timeout", "30"],
            &[("FAKE_KITTEN_BIND", "")],
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if rig.tabs().len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(rig.tabs().len(), 2);
    Command::new("kill")
        .args(["-INT", &running.id().to_string()])
        .status()
        .unwrap();
    let output = running.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130), "{}", stderr(&output));
    let printed = stdout(&output);
    // What was done is reported: the folder written again, and each tab not seen picked up.
    assert!(
        printed.contains(&format!("Not opened     claude:{first}")),
        "{printed}"
    );
    assert!(
        printed.contains("its worktree was written again where Git still registers it"),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("Not opened     claude:{second}")),
        "{printed}"
    );
    assert!(printed.contains("TJ was interrupted"), "{printed}");
}

#[test]
fn a_deleted_worktree_in_another_repositorys_sibling_folder_names_that_repository() {
    let mut rig = Rig::new();
    let a = rig.worktree("a");
    rig.session(&a, Launch::Ended("hangup"), None);
    // The folder holding everything is itself a repository, as a home folder can be.
    let root = rig.bench.root.path().to_path_buf();
    init(&root);
    let other = init(&rig.bench.path("other"));
    let beside = rig.bench.path("other.worktrees/fix");
    git(
        &other,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "fix",
            beside.to_str().unwrap(),
        ],
    );
    let beside = beside.canonicalize().unwrap();
    rig.session(&beside, Launch::Ended("hangup"), None);
    fs::remove_dir_all(&beside).unwrap();
    let printed = succeeded(&rig.recover());
    // The layout says whose it was, not the repository enclosing both.
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", other.display())),
        "{printed}"
    );
    assert!(
        !printed.contains(&format!(
            "in {} may",
            root.canonicalize().unwrap().display()
        )),
        "{printed}"
    );
}

#[test]
fn a_client_that_ran_for_the_confirm_period_and_then_quit_before_the_first_look_was_reopened() {
    use chrono::{Duration, SecondsFormat, Utc};

    let mut rig = Rig::new();
    let (_, session) = rig.in_worktree("topic", Launch::Ended("hangup"), None);
    // It started ten seconds ago, ran on, and was quit before TJ first looked: only a run
    // shorter than the few seconds that confirm a client is one that started and exited.
    let started = (Utc::now() - Duration::seconds(10)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let printed = succeeded(&rig.recover_in(
        &rig.repo,
        r#"{"id":7}"#,
        &[
            ("FAKE_KITTEN_EXIT_AT_ONCE", "1"),
            ("FAKE_KITTEN_STARTED_AT", &started),
        ],
    ));
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
    assert!(
        printed.contains(&format!("Reopened       claude:{session}")),
        "{printed}"
    );
}

#[cfg(unix)]
#[test]
fn an_interrupt_while_folders_are_restored_stops_before_the_next_session_and_exits_130() {
    use std::{
        os::unix::{fs::PermissionsExt, process::CommandExt as _},
        process::Stdio,
    };

    let mut rig = Rig::new();
    fs::write(rig.repo.join("tracked"), "committed").unwrap();
    git(&rig.repo, &["add", "tracked"]);
    git(&rig.repo, &["commit", "--quiet", "-m", "Tracked"]);
    let first_folder = rig.worktree("first");
    let first = rig.session(&first_folder, Launch::Ended("hangup"), None);
    let (_, second) = rig.in_worktree("second", Launch::Ended("hangup"), None);
    fs::remove_dir_all(&first_folder).unwrap();
    // A `git` that takes a while to write the files, and says when it has begun.
    let real = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let stand_in = rig.bench.path("slow-git");
    fs::create_dir_all(&stand_in).unwrap();
    let begun = rig.bench.path("begun");
    let script = stand_in.join("git");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = checkout-index ]; then touch '{}'; sleep 2; fi\ndone\nexec {} \"$@\"\n",
            begun.display(),
            real.trim()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}:{}",
        stand_in.display(),
        rig.kitten.display(),
        std::env::var("PATH").unwrap()
    );
    // As a program in the foreground of a terminal: the listener leads a process group, and the
    // terminal's Ctrl-C goes to every program in it.
    let running = rig
        .command_in(
            &rig.repo,
            r#"{"id":7}"#,
            &["--open", "--launcher", LAUNCHER, "--start-timeout", "30"],
            &[("PATH", &path), ("FAKE_KITTEN_BIND", "")],
        )
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if begun.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(begun.exists());
    Command::new("kill")
        .args(["-INT", "--", &format!("-{}", running.id())])
        .status()
        .unwrap();
    let output = running.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130), "{}", stderr(&output));
    let printed = stdout(&output);
    // The folder being written was finished, though the interrupt went to Git's group too, and
    // its tab opened, and the next session was left alone and listed.
    assert!(!printed.contains("cannot be written again"), "{printed}");
    assert!(
        printed.contains("its worktree was written again where Git still registers it"),
        "{printed}"
    );
    assert_eq!(rig.tabs().len(), 1, "{printed}");
    assert!(
        printed.contains(&format!("Not opened     claude:{first}")),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("Stopped        claude:{second}")),
        "{printed}"
    );
}

#[test]
fn a_submodules_session_is_reopened_from_inside_it_and_counted_from_another_repository() {
    let mut rig = Rig::new();
    let origin = init(&rig.bench.path("lib-origin"));
    let outer = init(&rig.bench.path("outer"));
    git(
        &outer,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            origin.to_str().unwrap(),
            "lib",
        ],
    );
    // Git lists the submodule's Git folder as its main worktree, and has no checkout there.
    let lib = outer.join("lib").canonicalize().unwrap();
    let session = rig.session(&lib, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    assert!(
        printed.contains(&format!("1 session in {} may also reopen", lib.display())),
        "{printed}"
    );
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    let printed = succeeded(&rig.recover_in(&lib, r#"{"id":7}"#, &[]));
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
}

#[test]
fn a_repository_with_its_git_folder_elsewhere_and_a_linked_worktree_is_reopened_from_inside() {
    let mut rig = Rig::new();
    let main = rig.bench.path("main");
    fs::create_dir_all(&main).unwrap();
    git(
        &main,
        &[
            "init",
            "--quiet",
            "--separate-git-dir",
            rig.bench.path("separate").to_str().unwrap(),
        ],
    );
    git(
        &main,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    let linked = rig.bench.path("linked");
    git(
        &main,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    let linked = linked.canonicalize().unwrap();
    let session = rig.session(&linked, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    assert!(
        printed.contains(&format!(
            "1 session in {} may also reopen",
            linked.display()
        )),
        "{printed}"
    );
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    // From the main checkout, whose Git folder Git lists in its place.
    let main = main.canonicalize().unwrap();
    let printed = succeeded(&rig.recover_in(&main, r#"{"id":7}"#, &[]));
    assert_eq!(rig.opened(), set(&[&session]), "{printed}");
}

#[test]
fn a_worktree_whose_registration_is_gone_is_reported_with_gits_words_and_counted() {
    let mut rig = Rig::new();
    let (folder, session) = rig.in_worktree("topic", Launch::Ended("hangup"), None);
    // Git pruned its registration, and the folder still holds the `.git` file that names it.
    fs::remove_dir_all(rig.repo.join(".git/worktrees/topic")).unwrap();
    let printed = reported(&rig.recover());
    assert_eq!(rig.opened(), BTreeSet::new(), "{printed}");
    assert!(
        printed.contains(&format!(
            "Not opened     claude:{session}  {}",
            folder.display()
        )),
        "{printed}"
    );
    assert!(
        printed.contains("cannot tell whether its folder is this repository's"),
        "{printed}"
    );
    assert!(
        printed.contains("gitfile does not point to a valid repository"),
        "{printed}"
    );
    assert!(
        !printed.contains("No session of this repository"),
        "{printed}"
    );
}

#[test]
fn another_repository_with_sessions_in_several_worktrees_is_counted_once() {
    let mut rig = Rig::new();
    let other = init(&rig.bench.path("other"));
    let beside = rig.bench.path("other-linked");
    git(
        &other,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "side",
            beside.to_str().unwrap(),
        ],
    );
    let beside = beside.canonicalize().unwrap();
    rig.session(&other, Launch::Ended("hangup"), None);
    rig.session(&beside, Launch::Ended("hangup"), None);
    let printed = succeeded(&rig.recover());
    // One line, labelled with its main checkout.
    assert!(
        printed.contains(&format!(
            "2 sessions in {} may also reopen",
            other.display()
        )),
        "{printed}"
    );
    assert_eq!(printed.matches("may also reopen").count(), 1, "{printed}");
}

#[cfg(unix)]
#[test]
fn an_interrupt_while_sessions_are_chosen_opens_nothing_and_exits_130() {
    use std::{
        os::unix::{fs::PermissionsExt, process::CommandExt as _},
        process::Stdio,
    };

    let mut rig = Rig::new();
    let (_, first) = rig.in_worktree("stall", Launch::Ended("hangup"), None);
    rig.in_worktree("other", Launch::Ended("hangup"), None);
    // A `git` that takes a while to say which repository the first session's folder is in.
    let real = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let stand_in = rig.bench.path("slow-git");
    fs::create_dir_all(&stand_in).unwrap();
    let begun = rig.bench.path("begun");
    let script = stand_in.join("git");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$2\" in */stall) touch '{}'; sleep 2;; esac\nexec {} \"$@\"\n",
            begun.display(),
            real.trim()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}:{}",
        stand_in.display(),
        rig.kitten.display(),
        std::env::var("PATH").unwrap()
    );
    let running = rig
        .command_in(
            &rig.repo,
            r#"{"id":7}"#,
            &["--open", "--launcher", LAUNCHER, "--start-timeout", "30"],
            &[("PATH", &path)],
        )
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if begun.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(begun.exists());
    Command::new("kill")
        .args(["-INT", "--", &format!("-{}", running.id())])
        .status()
        .unwrap();
    let output = running.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130), "{}", stderr(&output));
    // Nothing was restored or opened after it was asked to stop, and what was found is shown.
    assert_eq!(rig.tabs().len(), 0, "{}", stdout(&output));
    assert!(
        stdout(&output).contains(&format!("Stopped        claude:{first}")),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_client_that_exited_at_once_is_not_reopened_whatever_its_teardown_took() {
    use chrono::{Duration, SecondsFormat, Utc};

    let mut rig = Rig::new();
    let (_, session) = rig.in_worktree("topic", Launch::Ended("hangup"), None);
    // It started and exited a second later, and the launcher's teardown held the write of the
    // ending for four more: the client ran for a second, not five.
    let started = Utc::now();
    let exited = started + Duration::seconds(1);
    let printed = reported(&rig.recover_in(
        &rig.repo,
        r#"{"id":7}"#,
        &[
            ("FAKE_KITTEN_EXIT_AT_ONCE", "1"),
            ("FAKE_KITTEN_HOLD", "4"),
            (
                "FAKE_KITTEN_STARTED_AT",
                &started.to_rfc3339_opts(SecondsFormat::Millis, true),
            ),
            (
                "FAKE_KITTEN_ENDED_AT",
                &exited.to_rfc3339_opts(SecondsFormat::Millis, true),
            ),
        ],
    ));
    assert!(
        printed.contains(&format!("Not opened     claude:{session}")),
        "{printed}"
    );
    assert!(
        printed.contains("its client started, and then exited"),
        "{printed}"
    );
}
