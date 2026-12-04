//! A session's work, finished and unfinished, against real Git, a stand-in GitHub CLI that
//! checks its queries as GitHub does, and the installed `tj-listener`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::Duration,
};

use diesel::{
    RunQueryDsl, dsl, sql_query,
    sql_types::{BigInt, Text},
};
use tempfile::TempDir;

const REPOSITORY: &str = "R_widget";
const FORK: &str = "R_fork";
const ISSUE: &str = "https://github.com/paper/widget/issues/7";
const SECOND_ISSUE: &str = "https://github.com/paper/widget/issues/8";

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

fn compile(source: &str, output: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/it/fixtures")
        .join(source);
    assert!(
        Command::new("rustc")
            .args(["--edition", "2024", "-O"])
            .arg(source)
            .arg("-o")
            .arg(output)
            .status()
            .unwrap()
            .success()
    );
}

/// Run `git` in `folder` and return what it printed.
fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository on a stand-in GitHub, its primary checkout, TJ's state and a stand-in `gh`.
struct World {
    root: TempDir,
    bin: PathBuf,
    children: Vec<Child>,
}

impl World {
    fn new() -> Self {
        let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("work");
        fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        compile("work_gh.rs", &bin.join(executable("gh")));
        compile("app_server.rs", &bin.join(executable("app-server")));
        fs::write(bin.join("repo"), format!("{REPOSITORY} paper/widget")).unwrap();
        let github = root.path().join("github.git");
        git(
            root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "-b",
                "main",
                github.to_str().unwrap(),
            ],
        );
        let seed = root.path().join("seed");
        git(
            root.path(),
            &[
                "clone",
                "--quiet",
                github.to_str().unwrap(),
                seed.to_str().unwrap(),
            ],
        );
        fs::write(seed.join("README.md"), "widget\n").unwrap();
        fs::write(seed.join(".gitignore"), ".worktrees/\n").unwrap();
        git(&seed, &["add", "."]);
        git(&seed, &["commit", "--quiet", "-m", "start"]);
        git(&seed, &["push", "--quiet", "origin", "main"]);
        let world = Self {
            root,
            bin,
            children: Vec::new(),
        };
        git(
            world.root.path(),
            &[
                "clone",
                "--quiet",
                github.to_str().unwrap(),
                world.checkout().to_str().unwrap(),
            ],
        );
        world
    }

    fn checkout(&self) -> PathBuf {
        self.root.path().join("widget")
    }

    fn github(&self) -> PathBuf {
        self.root.path().join("github.git")
    }

    /// A new worktree `.worktrees/<name>` on a new branch from the fetched default branch.
    fn worktree(&self, name: &str, branch: &str) -> PathBuf {
        let path = self.checkout().join(".worktrees").join(name);
        git(&self.checkout(), &["fetch", "--quiet", "origin"]);
        git(
            &self.checkout(),
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                branch,
                path.to_str().unwrap(),
                "origin/main",
            ],
        );
        // Git reports the real path, as TJ records it.
        PathBuf::from(git(&path, &["rev-parse", "--show-toplevel"]))
    }

    /// Commit a new file in `folder`, returning the commit.
    fn commit(folder: &Path, file: &str) -> String {
        fs::write(folder.join(file), format!("{file}\n")).unwrap();
        git(folder, &["add", file]);
        git(folder, &["commit", "--quiet", "-m", file]);
        git(folder, &["rev-parse", "HEAD"])
    }

    /// Push `branch` of `folder` and publish it as pull request `number`'s head.
    fn publish(folder: &Path, branch: &str, number: u32) -> String {
        git(
            folder,
            &["push", "--quiet", "origin", &format!("{branch}:{branch}")],
        );
        git(
            folder,
            &[
                "push",
                "--quiet",
                "--force",
                "origin",
                &format!("{branch}:refs/pull/{number}/head"),
            ],
        );
        git(folder, &["rev-parse", branch])
    }

    /// The default branch on GitHub now.
    fn main(&self) -> String {
        git(&self.github(), &["rev-parse", "main"])
    }

    /// Merge `head` into GitHub's `main` as `how` does, returning the merge commit.
    fn merge(&self, head: &str, how: &str) -> String {
        let (merger, merge) = self.merged_unpushed(head, how);
        git(&merger, &["push", "--quiet", "origin", "HEAD:main"]);
        merge
    }

    /// Merge `head` as GitHub would, in a clone of it, not yet pushed: the clone, and the
    /// commit its `HEAD` is.
    fn merged_unpushed(&self, head: &str, how: &str) -> (PathBuf, String) {
        let merger = self.root.path().join(format!("merger-{}", &head[..7]));
        if !merger.exists() {
            git(
                self.root.path(),
                &[
                    "clone",
                    "--quiet",
                    self.github().to_str().unwrap(),
                    merger.to_str().unwrap(),
                ],
            );
        }
        git(
            &merger,
            &[
                "fetch",
                "--quiet",
                "origin",
                "+refs/pull/*:refs/remotes/pull/*",
                "main",
            ],
        );
        git(&merger, &["reset", "--quiet", "--hard", "origin/main"]);
        match how {
            "squash" => {
                git(&merger, &["merge", "--quiet", "--squash", head]);
                git(&merger, &["commit", "--quiet", "-m", "squashed"]);
            }
            "merge" => {
                git(
                    &merger,
                    &["merge", "--quiet", "--no-ff", "-m", "merged", head],
                );
            }
            "rebase" => {
                let base = git(&merger, &["merge-base", "HEAD", head]);
                git(&merger, &["cherry-pick", &format!("{base}..{head}")]);
            }
            _ => unreachable!("the tests merge only by squash, merge commit or rebase"),
        }
        let merge = git(&merger, &["rev-parse", "HEAD"]);
        (merger, merge)
    }

    /// Replace what GitHub knows.
    fn world(&self, lines: &[String]) {
        fs::write(self.bin.join("world"), lines.join("\n")).unwrap();
    }

    fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }

    /// `tj-listener` with `args` in `cwd`, finding the stand-ins first on `PATH`.
    fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        let path = env::join_paths(
            std::iter::once(self.bin.clone())
                .chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_tj-listener"));
        command
            .arg("--state")
            .arg(self.state())
            .args(args)
            .current_dir(cwd)
            .env("PATH", path)
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    fn tj(&self, cwd: &Path, args: &[&str]) -> Output {
        self.command(cwd, args).output().unwrap()
    }

    fn ok(&self, cwd: &Path, args: &[&str]) -> String {
        let output = self.tj(cwd, args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// `tj-listener status` from the primary checkout.
    fn status(&self) -> String {
        self.ok(&self.checkout(), &["status"])
    }

    /// A running process standing in for a launcher.
    fn wrapper(&mut self) -> u32 {
        let child = Command::new(self.bin.join(executable("app-server")))
            .arg("wait")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        self.children.push(child);
        pid
    }

    /// Launch session `id` (a UUID) in `folder`, with `item` linked if given. Returns the
    /// launch's id.
    /// A launch of `id` in `folder` whose launcher is this test's process, as if `tj finish`
    /// ran in its tab.
    fn launch_here(&self, id: &str, folder: &Path) {
        let pid = std::process::id().to_string();
        let profile = self.root.path().join("claude");
        self.ok(
            self.root.path(),
            &[
                "sessions",
                "open",
                "--launch-id",
                "019a0000-0000-7000-8000-0000000000c1",
                "--host",
                "claude",
                "--wrapper-pid",
                &pid,
                "--cwd",
                folder.to_str().unwrap(),
                "--claude-profile",
                profile.to_str().unwrap(),
                "--session",
                id,
            ],
        );
    }

    fn launch(&mut self, id: &str, folder: &Path, item: Option<&str>) -> String {
        self.open(Some(id), folder, item)
    }

    /// Open a launch in `folder` of session `id`, or of none yet, as a new Codex session's is
    /// until it binds, with `item` linked if given. Returns the launch's id.
    fn open(&mut self, id: Option<&str>, folder: &Path, item: Option<&str>) -> String {
        let pid = self.wrapper().to_string();
        let launch = uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            format!("{}/{}", id.unwrap_or("new"), self.children.len()).as_bytes(),
        )
        .to_string();
        let mut args = vec![
            "sessions",
            "open",
            "--launch-id",
            &launch,
            "--host",
            "claude",
            "--wrapper-pid",
            &pid,
            "--cwd",
            folder.to_str().unwrap(),
            "--claude-profile",
        ];
        let profile = self.root.path().join("claude");
        let profile = profile.to_str().unwrap().to_owned();
        args.push(&profile);
        if let Some(id) = id {
            args.extend(["--session", id]);
        }
        if let Some(item) = item {
            args.extend(["--item", item]);
        }
        self.ok(self.root.path(), &args);
        // A HEAD log entry has whole seconds: start the session's work in a later one.
        thread::sleep(Duration::from_millis(1100));
        launch
    }

    /// Bind a launch to session `id`, as `tj codex` does once Codex has made the conversation.
    fn bind(&self, launch: &str, id: &str) {
        self.ok(
            self.root.path(),
            &["sessions", "bind", "--launch-id", launch, "--session", id],
        );
    }

    /// End a launch, as its launcher does when you quit.
    fn end(&self, launch: &str) {
        thread::sleep(Duration::from_millis(1100));
        self.ok(
            self.root.path(),
            &["sessions", "end", "--launch-id", launch, "--reason", "quit"],
        );
        thread::sleep(Duration::from_millis(1100));
    }

    fn work(&self, id: &str) -> String {
        let mut db = super::open(&self.state().join("workflows.sqlite3"));
        dsl::sql::<Text>("SELECT work FROM sessions WHERE native_id = ")
            .bind::<Text, _>(id)
            .get_result(&mut db)
            .unwrap()
    }

    fn events(&self, id: &str) -> Vec<(String, Option<String>)> {
        #[derive(diesel::QueryableByName)]
        struct Row {
            #[diesel(sql_type = Text)]
            kind: String,
            #[diesel(sql_type = diesel::sql_types::Nullable<Text>)]
            session_received_at: Option<String>,
        }
        let mut db = super::open(&self.state().join("workflows.sqlite3"));
        sql_query(
            "SELECT kind, session_received_at FROM work_events JOIN sessions s ON s.id = session \
             WHERE s.native_id = ?1 ORDER BY work_events.id",
        )
        .bind::<Text, _>(id)
        .load::<Row>(&mut db)
        .unwrap()
        .into_iter()
        .map(|r| (r.kind, r.session_received_at))
        .collect()
    }

    /// Record that session `id` waits for pull request `url`, as `watch_pull_request` does, for
    /// workflow item `item`.
    fn watch(&self, id: &str, url: &str, item: &str) {
        let mut db = super::open(&self.state().join("workflows.sqlite3"));
        sql_query("INSERT INTO items(id,name,thread,directory,worktree,git_dir,command,phase,host) VALUES(?1,?1,?2,'/x','/x','/x/.git','[]','assigned','claude')")
            .bind::<Text, _>(item)
            .bind::<Text, _>(id)
            .execute(&mut db)
            .unwrap();
        sql_query("INSERT INTO pr_waits(item,issue,pr,revision,host,profile,thread) VALUES(?1,?2,?3,?4,'claude','/p',?5)")
            .bind::<Text, _>(item)
            .bind::<Text, _>(ISSUE)
            .bind::<Text, _>(url)
            .bind::<Text, _>("a".repeat(40))
            .bind::<Text, _>(id)
            .execute(&mut db)
            .unwrap();
    }

    /// `tj-listener finish` for session `id`.
    /// `finish` with `--abandon`, from this test, which no TJ launcher runs.
    fn abandon(&self, id: &str, summary: Option<&str>) -> Output {
        let handle = format!("claude:{id}");
        let mut args = vec!["finish", handle.as_str(), "--abandon"];
        if let Some(summary) = summary {
            args.extend(["--summary", summary]);
        }
        self.tj(self.root.path(), &args)
    }

    fn finish(&self, id: &str, summary: Option<&str>) -> Output {
        let handle = format!("claude:{id}");
        let mut args = vec!["finish", handle.as_str()];
        if let Some(summary) = summary {
            args.extend(["--summary", summary]);
        }
        self.tj(self.root.path(), &args)
    }

    /// How many times GitHub was asked about the branch or commit `value`.
    fn asked(&self, value: &str) -> usize {
        fs::read_to_string(self.bin.join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|l| l.strip_prefix("asked ") == Some(value))
            .count()
    }

    /// Stop the newest launch's wrapper without an ending, as a power cut does. On Linux its
    /// wrapper's boot becomes an earlier one, as after the restart.
    fn cut(&mut self) {
        let wrapper = self.children.last_mut().unwrap();
        wrapper.kill().unwrap();
        wrapper.wait().unwrap();
        let pid = i64::from(wrapper.id());
        let mut db = super::open(&self.state().join("workflows.sqlite3"));
        sql_query(
            "UPDATE launches SET wrapper_boot_id = '00000000-0000-0000-0000-000000000001' \
             WHERE wrapper_pid = ?1 AND wrapper_boot_id IS NOT NULL",
        )
        .bind::<BigInt, _>(pid)
        .execute(&mut db)
        .unwrap();
    }

    /// Another clone of the repository, beside the primary checkout.
    fn clone(&self, name: &str) -> PathBuf {
        let path = self.root.path().join(name);
        git(
            self.root.path(),
            &[
                "clone",
                "--quiet",
                self.github().to_str().unwrap(),
                path.to_str().unwrap(),
            ],
        );
        PathBuf::from(git(&path, &["rev-parse", "--show-toplevel"]))
    }

    fn graphql_calls(&self) -> usize {
        fs::read_to_string(self.bin.join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|l| *l == "api")
            .count()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

const ONE: &str = "019a0000-0000-7000-8000-00000000f001";
const TWO: &str = "019a0000-0000-7000-8000-00000000f002";

/// A pull request of the repository's own branch, for the stand-in GitHub.
fn pull(
    number: u32,
    state: &str,
    branch: &str,
    head: &str,
    base: &str,
    merge: &str,
    commits: &[&str],
) -> String {
    let commits = if commits.is_empty() {
        "-".to_owned()
    } else {
        commits.join(",")
    };
    format!("pull {number} {state} {branch} {head} {REPOSITORY} {base} {merge} {commits}")
}

/// The same pull request from a fork's branch.
fn forked(line: &str) -> String {
    line.replacen(&format!(" {REPOSITORY} "), &format!(" {FORK} "), 1)
}

#[test]
fn a_squash_merge_of_its_pull_request_finishes_the_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.world(&[pull(5, "OPEN", "feature/x", &head, &base, "-", &[&commit])]);
    let status = world.status();
    assert!(status.contains("Unfinished"), "{status}");
    assert!(
        status.contains("https://github.com/paper/widget/pull/5 is open"),
        "{status}"
    );
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains(&format!(
            "https://github.com/paper/widget/pull/5 linked by its commit {}",
            &commit[..7]
        )),
        "{status}"
    );
    // Its launch had ended, so nothing will end it for this finish.
    let events = world.events(ONE);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "finished");
    assert!(events[0].1.is_some(), "taken at once while no launch runs");
}

#[test]
fn each_merge_method_finishes_it_and_a_new_commit_reopens_it() {
    for how in ["merge", "rebase", "squash"] {
        let mut world = World::new();
        let tree = world.worktree("x", "feature/x");
        let base = world.main();
        world.launch(ONE, &tree, None);
        let first = World::commit(&tree, "a.txt");
        let second = World::commit(&tree, "b.txt");
        let head = World::publish(&tree, "feature/x", 5);
        let merge = world.merge(&head, how);
        world.world(&[pull(
            5,
            "MERGED",
            "feature/x",
            &head,
            &base,
            &merge,
            &[&first, &second],
        )]);
        let status = world.status();
        assert_eq!(world.work(ONE), "finished", "{how}: {status}");
        // A running finished session that commits again is unfinished again.
        World::commit(&tree, "c.txt");
        let status = world.status();
        assert_eq!(world.work(ONE), "unfinished", "{how}: {status}");
        let kinds: Vec<String> = world.events(ONE).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, ["finished", "reopened"], "{how}");
    }
}

#[test]
fn a_pull_request_merged_before_the_session_is_not_its_own() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let earlier = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    let merge = world.merge(&head, "merge");
    world.launch(ONE, &tree, None);
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&earlier],
    )]);
    let status = world.status();
    assert_eq!(
        world.work(ONE),
        "unfinished",
        "the starter of a worktree has work: {status}"
    );
    assert!(!status.contains("pull/5"), "{status}");
}

#[test]
fn stacked_and_forked_pull_requests_are_not_its_own() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    // Another session's pull request stacked on this branch, and a fork's of the same name.
    let stacked = world.worktree("y", "feature/y");
    git(&stacked, &["reset", "--quiet", "--hard", &head]);
    let stacked_head = World::commit(&stacked, "y.txt");
    World::publish(&stacked, "feature/y", 6);
    world.world(&[
        pull(
            6,
            "MERGED",
            "feature/y",
            &stacked_head,
            &base,
            &world.merge(&stacked_head, "squash"),
            &[&commit],
        ),
        forked(&pull(
            7,
            "MERGED",
            "feature/x",
            &head,
            &base,
            &world.main(),
            &[&commit],
        )),
    ]);
    let status = world.status();
    assert!(
        !status.contains("pull/6 linked") && !status.contains("pull/7 linked"),
        "{status}"
    );
    // Its commit is merged by the stacked pull request, but no pull request of its own merged.
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_pull_request_whose_base_already_held_its_commit_is_not_its_own() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    // The session's commit reaches main by a merge commit.
    let head = World::publish(&tree, "feature/x", 4);
    let merged = world.merge(&head, "merge");
    // A colleague's branch cut from main afterwards is checked out in the session's worktree.
    git(&tree, &["fetch", "--quiet", "origin"]);
    git(
        &tree,
        &["checkout", "--quiet", "-b", "colleague", "origin/main"],
    );
    world.end(&launch);
    let theirs = World::commit(&tree, "theirs.txt");
    World::publish(&tree, "colleague", 9);
    let merge = world.merge(&theirs, "merge");
    world.world(&[pull(
        9,
        "MERGED",
        "colleague",
        &theirs,
        &merged,
        &merge,
        &[&commit, &theirs],
    )]);
    let status = world.status();
    assert!(
        !status.contains("pull/9"),
        "its base already held the commit: {status}"
    );
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_watched_pull_request_merging_finishes_the_session() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), None);
    world.end(&launch);
    world.watch(ONE, "https://github.com/paper/widget/pull/3", "w");
    let base = World::publish(&world.checkout(), "main", 3);
    world.world(&[pull(3, "MERGED", "other", &base, &base, &base, &[])]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains("https://github.com/paper/widget/pull/3 recorded by TJ"),
        "{status}"
    );
}

#[test]
fn in_your_checkout_commits_link_nothing_and_must_reach_a_remote() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, Some(ISSUE));
    let commit = World::commit(&checkout, "a.txt");
    git(&checkout, &["checkout", "--quiet", "-b", "feature/z"]);
    world.end(&launch);
    git(
        &checkout,
        &[
            "push",
            "--quiet",
            "origin",
            &format!("{commit}:refs/pull/5/head"),
        ],
    );
    let base = world.main();
    world.world(&[
        pull(5, "OPEN", "feature/z", &commit, &base, "-", &[&commit]),
        "issue 7 OPEN".to_owned(),
    ]);
    let status = world.status();
    assert!(
        !status.contains("pull/5"),
        "a commit links nothing outside .worktrees/: {status}"
    );
    assert_eq!(world.work(ONE), "unfinished", "its item is work");
    // Left in your checkout, tab closed: the item closes while the commit is on no remote.
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 commit on no remote"), "{status}");
    git(&checkout, &["push", "--quiet", "origin", "feature/z"]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn an_unpushed_commit_left_in_your_checkout_holds_a_closed_item() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    World::commit(&checkout, "a.txt");
    world.end(&launch);
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn only_the_starter_of_a_worktree_has_work_there() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let first = world.launch(ONE, &tree, None);
    world.end(&first);
    world.launch(TWO, &tree, None);
    world.world(&[]);
    world.status();
    assert_eq!(world.work(ONE), "unfinished", "the starter");
    assert_eq!(world.work(TWO), "untracked");
}

#[test]
fn a_commit_two_sessions_shared_is_work_for_both_and_links_nothing() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    world.launch(ONE, &tree, None);
    world.launch(TWO, &tree, None);
    let shared = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.world(&[pull(5, "OPEN", "feature/x", &head, &base, "-", &[&shared])]);
    let status = world.status();
    assert!(
        !status.contains("linked by"),
        "a shared commit links nothing: {status}"
    );
    assert_eq!(world.work(ONE), "unfinished");
    assert_eq!(
        world.work(TWO),
        "unfinished",
        "a shared commit is work: {status}"
    );
}

#[test]
fn an_item_closed_after_a_look_saw_it_open_finishes_the_session() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    assert_eq!(world.work(ONE), "unfinished");
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(status.contains("Item closed"), "{status}");

    // Linked to an item already closed: the first look sees it closed, so nothing finishes.
    let launch = world.launch(TWO, &world.checkout(), Some(SECOND_ISSUE));
    world.end(&launch);
    world.world(&["issue 8 CLOSED".to_owned()]);
    world.status();
    world.status();
    assert_eq!(world.work(TWO), "unfinished");
    // Reopened for a follow-up and closed again, it finishes.
    world.world(&["issue 8 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 8 CLOSED".to_owned()]);
    world.status();
    assert_eq!(world.work(TWO), "finished");
}

#[test]
fn every_linked_item_must_close() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.ok(
        world.root.path(),
        &[
            "sessions",
            "link",
            "--session",
            &format!("claude:{ONE}"),
            "--item",
            SECOND_ISSUE,
            "--claude-profile",
            "/nowhere",
        ],
    );
    world.world(&["issue 7 OPEN".to_owned(), "issue 8 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 OPEN".to_owned()]);
    world.status();
    assert_eq!(world.work(ONE), "unfinished");
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 CLOSED".to_owned()]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
}

#[test]
fn a_change_after_the_merge_reopens_the_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
    fs::write(tree.join("a.txt"), "changed\n").unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

#[test]
fn another_sessions_change_after_the_merge_reopens_nothing() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    world.status();
    world.launch(TWO, &tree, None);
    fs::write(tree.join("a.txt"), "changed\n").unwrap();
    world.status();
    assert_eq!(world.work(ONE), "finished");
}

#[test]
fn a_worktree_tidied_up_after_the_merge_finishes() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    let merge = world.merge(&head, "squash");
    git(&tree, &["fetch", "--quiet", "origin"]);
    git(&tree, &["checkout", "--quiet", "--detach", "origin/main"]);
    git(&tree, &["branch", "--quiet", "-D", "feature/x"]);
    world.end(&launch);
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn an_unmerged_second_branch_holds_the_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    git(&tree, &["checkout", "--quiet", "-b", "feature/second"]);
    World::commit(&tree, "b.txt");
    git(&tree, &["checkout", "--quiet", "feature/x"]);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    git(&tree, &["branch", "--quiet", "-D", "feature/second"]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn you_declare_work_finished_with_a_summary() {
    let mut world = World::new();
    let checkout = world.checkout();
    world.launch(ONE, &checkout, None);
    world.world(&[]);
    let said = world.ok(
        world.root.path(),
        &[
            "finish",
            &format!("claude:{ONE}"),
            "--summary",
            "Nothing more to do",
        ],
    );
    assert!(said.contains("declared by you"), "{said}");
    assert_eq!(world.work(ONE), "finished");
    let status = world.status();
    assert!(
        status.contains("Declared by you: \"Nothing more to do\""),
        "{status}"
    );
    // Its launch still runs, so its session process takes the event.
    assert_eq!(world.events(ONE)[0].1, None);
    let again = world.finish(ONE, None);
    assert!(again.status.success());
    assert!(String::from_utf8_lossy(&again.stdout).contains("is already finished"));
    assert_eq!(world.events(ONE).len(), 1);
}

#[test]
fn a_session_without_work_is_untracked_and_unknown_work_stays_unknown() {
    let mut world = World::new();
    world.launch(ONE, &world.checkout(), None);
    world.world(&[]);
    world.status();
    assert_eq!(world.work(ONE), "untracked");
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    sql_query("UPDATE sessions SET work = 'unknown'")
        .execute(&mut db)
        .unwrap();
    World::commit(&world.checkout(), "a.txt");
    world.status();
    assert_eq!(world.work(ONE), "unknown");
}

#[test]
fn one_look_asks_github_once() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let mut lines = Vec::new();
    for n in 0..10_u8 {
        let id = format!("019a0000-0000-7000-8000-00000000e{n:03}");
        world.launch(&id, &tree, Some(ISSUE));
    }
    World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    lines.push(pull(5, "OPEN", "feature/x", &head, &base, "-", &[]));
    lines.push("issue 7 OPEN".to_owned());
    world.world(&lines);
    world.status();
    assert_eq!(world.graphql_calls(), 1);
}

#[test]
fn a_merge_made_while_signed_out_finishes_at_the_next_look() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    fs::write(world.bin.join("signed-out"), "").unwrap();
    let status = world.status();
    assert!(status.contains("Couldn't ask GitHub"), "{status}");
    assert_eq!(world.work(ONE), "unfinished");
    // The merge made while TJ couldn't ask is found at the next look.
    fs::remove_file(world.bin.join("signed-out")).unwrap();
    world.status();
    assert_eq!(world.work(ONE), "finished");
}

#[test]
fn an_open_item_whose_sessions_all_finished_is_listed() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    let output = world.finish(ONE, None);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}");
    assert!(
        said.contains(
            "Open items whose sessions have all finished\n  github:github.com/paper/widget:7"
        ),
        "{said}"
    );
}

#[test]
fn an_item_another_unfinished_session_shares_is_not_left_open() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let one = world.launch(ONE, &tree, Some(ISSUE));
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&one);
    // The other session shares the item but ran only in another repository's checkout.
    let other = world.clone("other");
    let two = world.launch(TWO, &other, Some(ISSUE));
    World::commit(&other, "b.txt");
    world.end(&two);
    let merge = world.merge(&head, "squash");
    world.world(&[
        pull(5, "MERGED", "feature/x", &head, &base, &merge, &[&commit]),
        "issue 7 OPEN".to_owned(),
    ]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(!status.contains("Open items"), "{status}");
}

#[test]
fn the_starter_survives_an_expired_head_log() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, None);
    world.world(&[]);
    world.status();
    git(
        &world.checkout(),
        &["reflog", "expire", "--expire=now", "--all"],
    );
    world.launch(TWO, &tree, None);
    world.status();
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    let starters: i64 = dsl::sql::<BigInt>(
        "SELECT count(*) FROM worktrees w JOIN sessions s ON s.id = w.starter WHERE s.native_id = ",
    )
    .bind::<Text, _>(ONE)
    .get_result(&mut db)
    .unwrap();
    assert_eq!(starters, 1);
}

#[test]
fn a_look_that_asks_only_about_issues_is_answered() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
}

#[test]
fn a_pruned_commit_or_an_unborn_head_never_stops_the_look() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.world(&[]);
    world.status();
    // The recorded commit is amended away, so no branch reaches it, and Git asks each
    // worktree's HEAD. Another worktree, before its first commit, lists a HEAD of zeros.
    git(&tree, &["commit", "--quiet", "--amend", "-m", "amended"]);
    let checkout = world.checkout();
    let empty = checkout.join(".worktrees").join("empty");
    git(
        &checkout,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            empty.to_str().unwrap(),
        ],
    );
    git(&empty, &["checkout", "--quiet", "--orphan", "empty"]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert!(!status.contains("unknown"), "{status}");
    // Garbage collection then prunes it.
    git(&checkout, &["reflog", "expire", "--expire=now", "--all"]);
    git(&checkout, &["gc", "--quiet", "--prune=now"]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert!(!status.contains("unknown"), "{status}");
}

#[test]
fn an_issue_or_pull_request_github_has_no_record_of_holds_only_its_own_session() {
    let mut world = World::new();
    let one = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&one);
    let two = world.launch(TWO, &world.checkout(), Some(SECOND_ISSUE));
    world.end(&two);
    world.watch(TWO, "https://github.com/paper/widget/pull/9", "w");
    // GitHub has neither issue 8 nor pull request 9.
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert_eq!(world.work(TWO), "unfinished", "{status}");
    assert!(
        status.contains("GitHub has no pull request 9 in paper/widget"),
        "{status}"
    );
}

#[test]
fn work_declared_finished_with_a_change_it_already_had_stays_finished() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    fs::write(tree.join("draft.txt"), "draft\n").unwrap();
    world.world(&[]);
    assert!(world.abandon(ONE, None).status.success());
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    // A change made after the declaration is new work.
    fs::write(tree.join("draft.txt"), "more\n").unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    let kinds: Vec<String> = world.events(ONE).into_iter().map(|e| e.0).collect();
    assert_eq!(kinds, ["finished", "reopened"]);
}

#[test]
fn an_unreadable_checkout_of_another_repository_holds_nothing_here() {
    let mut world = World::new();
    let other = world.root.path().join("other");
    git(
        world.root.path(),
        &[
            "clone",
            "--quiet",
            world.github().to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    world.launch(TWO, &other, None);
    fs::write(other.join(".git").join("index"), "not an index").unwrap();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn a_checkout_git_cant_read_never_reopens_merged_work() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
    let git_dir = git(&tree, &["rev-parse", "--absolute-git-dir"]);
    fs::write(Path::new(&git_dir).join("index"), "not an index").unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert_eq!(world.events(ONE).len(), 1, "{status}");
}

#[test]
fn a_finish_recorded_while_a_look_ran_wins_over_the_look() {
    use tj_listener::domain::session::work::{
        Declarer, Left, Outcome,
        ports::{Basis, Store as _},
    };
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.world(&[]);
    world.status();
    let mut store =
        tj_listener::sqlite::Store::open(&world.state(), &tj_listener::processes::Table).unwrap();
    // A look read the session, then `finish` recorded it while the look waited on GitHub.
    let records = store.records().unwrap();
    let mut looked = records
        .sessions
        .into_iter()
        .find(|s| s.id().native_id().to_string() == ONE)
        .unwrap();
    let read = Basis::of(&looked, &[], &records.launches);
    assert!(world.abandon(ONE, Some("Done")).status.success());
    // The look finishes it too, from what it read, and its write is dropped.
    let now = chrono::Utc::now();
    looked
        .finish(
            Outcome::Declared {
                by: Declarer::Agent,
                summary: None,
            },
            &Left::default(),
            now,
        )
        .unwrap();
    assert!(!store.save_work(&mut looked, &[], &read, true, now).unwrap());
    let status = world.status();
    assert!(status.contains("Declared by you: \"Done\""), "{status}");
    assert_eq!(world.events(ONE).len(), 1, "one finish is recorded");
}

#[test]
fn a_watched_pull_request_in_another_repository_holds_the_session() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.watch(ONE, "https://github.com/paper/gadget/pull/3", "w");
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains("https://github.com/paper/gadget/pull/3 is in another repository"),
        "{status}"
    );
}

#[test]
fn a_pull_request_into_another_repository_of_the_fork_network_is_ignored() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    // Upstream's pull request 812 carries the commit too. This repository has no 812.
    world.world(&[format!(
        "pull 812 MERGED feature/x {commit} {REPOSITORY} {base} {base} {commit} R_upstream"
    )]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert!(!status.contains("812"), "{status}");
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_branch_with_more_pull_requests_than_one_answer_lists_holds_the_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 500);
    world.merge(&head, "merge");
    world.end(&launch);
    // Forks' pull requests from branches of the same name, each with a head GitHub holds.
    let refspecs: Vec<String> = (1..=101)
        .map(|n| format!("{base}:refs/pull/{n}/head"))
        .collect();
    let mut push = vec!["push", "--quiet", "origin"];
    push.extend(refspecs.iter().map(String::as_str));
    git(&world.checkout(), &push);
    let forks: Vec<String> = (1..=101)
        .map(|n| forked(&pull(n, "CLOSED", "feature/x", &base, &base, "-", &[])))
        .collect();
    let mut open = forks.clone();
    open.push("issue 7 OPEN".to_owned());
    world.world(&open);
    world.status();
    let mut closed = forks;
    closed.push("issue 7 CLOSED".to_owned());
    world.world(&closed);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains("too many pull requests from branch feature/x"),
        "{status}"
    );
    // With every pull request from the branch listed, nothing is left.
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn a_worktree_made_again_at_the_same_path_has_none_of_the_old_sessions() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
    git(
        &world.checkout(),
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    thread::sleep(Duration::from_millis(1100));
    let again = world.worktree("x", "feature/again");
    assert_eq!(again, tree);
    fs::write(again.join("yours.txt"), "yours\n").unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn a_change_made_alone_in_your_checkout_between_launch_and_end_holds_the_session() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, Some(ISSUE));
    fs::write(checkout.join("notes.txt"), "notes\n").unwrap();
    world.end(&launch);
    // A change you make once it ended is yours.
    fs::write(checkout.join("yours.txt"), "yours\n").unwrap();
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

#[test]
fn a_declared_session_that_ran_again_and_committed_is_unfinished() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let first = world.launch(ONE, &tree, None);
    world.end(&first);
    world.world(&[]);
    assert!(world.finish(ONE, None).status.success());
    let again = world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[cfg(unix)]
#[test]
fn a_link_retargeted_after_a_finish_is_new_work() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    fs::create_dir(tree.join("a")).unwrap();
    fs::create_dir(tree.join("b")).unwrap();
    fs::write(tree.join("a/keep"), "a\n").unwrap();
    fs::write(tree.join("b/keep"), "b\n").unwrap();
    git(&tree, &["add", "a", "b"]);
    git(&tree, &["commit", "--quiet", "-m", "folders"]);
    let first = world.launch(ONE, &tree, None);
    std::os::unix::fs::symlink("a", tree.join("current")).unwrap();
    world.end(&first);
    world.world(&[]);
    assert!(world.abandon(ONE, None).status.success());
    let again = world.launch(ONE, &tree, None);
    fs::remove_file(tree.join("current")).unwrap();
    std::os::unix::fs::symlink("b", tree.join("current")).unwrap();
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_repository_inside_a_worktree_changed_after_a_finish_is_new_work() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let inner = tree.join("inner");
    git(&tree, &["init", "--quiet", "inner"]);
    let first = world.launch(ONE, &tree, None);
    fs::write(inner.join("notes.txt"), "one\n").unwrap();
    world.end(&first);
    world.world(&[]);
    assert!(world.abandon(ONE, None).status.success());
    let again = world.launch(ONE, &tree, None);
    fs::write(inner.join("notes.txt"), "one\ntwo\n").unwrap();
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_pull_request_merged_while_a_look_asks_github_is_linked_by_its_merge_commit() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    // It merges after the look fetched the default branch, while it asks GitHub.
    let (merger, merge) = world.merged_unpushed(&head, "merge");
    fs::write(
        world.bin.join("during"),
        format!(
            "git\n-C\n{}\npush\n--quiet\norigin\nHEAD:main\n",
            merger.display()
        ),
    )
    .unwrap();
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(status.contains("Merged at"), "{status}");
}

#[test]
fn a_pull_request_whose_merge_commit_cant_be_fetched_holds_its_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    // GitHub names a merge commit the remote doesn't give.
    let (_, merge) = world.merged_unpushed(&head, "merge");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!(
            "unknown: pull request #5 merged as {merge}, which couldn't be fetched"
        )),
        "{status}"
    );
}

#[test]
fn a_checkout_where_an_unbound_launch_runs_is_read_once_it_binds() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    // A new Codex session's launch has no session until its terminal exits.
    let launch = world.open(None, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    world.world(&[]);
    // Whose the commit is can't be told yet, so the look records nothing of the worktree.
    let status = world.status();
    assert_eq!(commit_rows(&world, &commit), [], "{status}");
    world.bind(&launch, ONE);
    world.end(&launch);
    let status = world.status();
    assert_eq!(
        commit_rows(&world, &commit),
        [(ONE.to_owned(), false)],
        "{status}"
    );
}

/// A repository inside `tree`, with a commit, staged in `tree` as a gitlink and committed.
fn embedded(tree: &Path) -> PathBuf {
    let inner = tree.join("inner");
    git(tree, &["init", "--quiet", "inner"]);
    World::commit(&inner, "one.txt");
    git(tree, &["add", "inner"]);
    git(tree, &["commit", "--quiet", "-m", "inner"]);
    inner
}

#[cfg(unix)]
#[test]
fn git_never_runs_in_a_repository_staged_inside_a_worktree() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let inner = embedded(&tree);
    let launch = world.launch(ONE, &tree, None);
    World::commit(&inner, "two.txt");
    fs::write(inner.join("notes.txt"), "edited\n").unwrap();
    world.end(&launch);
    world.world(&[]);
    // Its configuration is anyone's: Git would run this on `git status` there.
    let marker = world.root.path().join("ran");
    git(
        &inner,
        &[
            "config",
            "core.fsmonitor",
            &format!("touch '{}'; false", marker.display()),
        ],
    );
    let status = world.status();
    assert!(!marker.exists(), "{status}");
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn a_commit_inside_a_changed_submodule_after_a_finish_is_new_work() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let inner = embedded(&tree);
    let first = world.launch(ONE, &tree, None);
    World::commit(&inner, "two.txt");
    world.end(&first);
    world.world(&[]);
    assert!(world.abandon(ONE, None).status.success());
    // It is already at another commit than the worktree records; another commit is new.
    let again = world.launch(ONE, &tree, None);
    World::commit(&inner, "three.txt");
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn finishing_a_subagents_session_names_its_main_session_and_writes_nothing() {
    let mut world = World::new();
    let checkout = world.checkout();
    let main = world.launch(ONE, &checkout, None);
    let helper = subagent(&mut world, &checkout, None);
    world.end(&helper);
    world.end(&main);
    let before = (world.work(ONE), world.work(TWO));
    let output = world.finish(TWO, Some("Done"));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains(&format!(
            "claude:{TWO} is a subagent of claude:{ONE}: finish claude:{ONE}"
        )),
        "{said}"
    );
    assert_eq!((world.work(ONE), world.work(TWO)), before, "{said}");
    assert!(world.events(TWO).is_empty(), "{said}");
}

#[test]
fn finish_with_no_session_finishes_the_one_whose_launcher_runs_it() {
    let mut world = World::new();
    let checkout = world.checkout();
    world.launch_here(ONE, &checkout);
    let other = world.launch(TWO, &checkout, None);
    world.end(&other);
    world.world(&[]);
    let before = world.work(TWO);
    let output = world.tj(&checkout, &["finish", "--summary", "Done"]);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        said.contains(&format!("Finished claude:{ONE}: declared by you")),
        "{said}"
    );
    assert_eq!(world.work(TWO), before, "{said}");
    // A named session is finished instead, wherever it runs.
    assert!(world.finish(TWO, None).status.success());
    assert_eq!(world.work(TWO), "finished");
}

#[test]
fn a_bare_finish_with_unpushed_commits_is_refused_and_lists_them() {
    let world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch_here(ONE, &tree);
    let commit = World::commit(&tree, "a.txt");
    world.world(&[]);
    let output = world.tj(&tree, &["finish"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains(&format!("commit {} is not merged", &commit[..7])),
        "{said}"
    );
    assert!(
        said.contains(&format!("tj finish claude:{ONE} --abandon")),
        "{said}"
    );
    assert_eq!(world.work(ONE), "unfinished", "{said}");
}

#[test]
fn abandoning_under_a_tj_launcher_is_refused() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.end(&launch);
    // Another session's launcher runs this, as an agent's shell would.
    world.launch_here(TWO, &world.checkout());
    world.world(&[]);
    let handle = format!("claude:{ONE}");
    let output = world.tj(world.root.path(), &["finish", &handle, "--abandon"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("a TJ session runs this"), "{said}");
    assert_eq!(world.work(ONE), "unfinished", "{said}");
}

#[test]
fn abandoning_a_named_session_from_outside_tj_finishes_it_with_its_work_left() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    world.end(&launch);
    world.world(&[]);
    let handle = format!("claude:{ONE}");
    let said = world.ok(world.root.path(), &["finish", &handle, "--abandon"]);
    assert!(
        said.contains(&format!("Finished {handle}: declared by you, abandoned")),
        "{said}"
    );
    assert!(
        said.contains(&format!("commit {} is not merged", &commit[..7])),
        "{said}"
    );
    assert_eq!(world.work(ONE), "finished", "{said}");
}

#[test]
fn abandoning_needs_a_named_session() {
    let world = World::new();
    world.launch_here(ONE, &world.checkout());
    let output = world.tj(&world.checkout(), &["finish", "--abandon"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert_ne!(world.work(ONE), "finished", "{said}");
}

#[test]
fn finishing_a_primary_checkout_session_with_a_changed_file_lists_it() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, None);
    fs::write(checkout.join("notes.txt"), "notes\n").unwrap();
    world.end(&launch);
    world.world(&[]);
    let output = world.finish(ONE, None);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("1 change not committed: notes.txt"), "{said}");
    assert_eq!(world.work(ONE), "finished", "{said}");
}

#[test]
fn finishing_a_finished_session_says_so_and_records_nothing() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, None);
    world.end(&launch);
    world.world(&[]);
    assert!(world.finish(ONE, Some("First")).status.success());
    let output = world.finish(ONE, Some("Second"));
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(
        said.contains(&format!("claude:{ONE} is already finished")),
        "{said}"
    );
}

#[test]
fn finish_with_no_session_outside_a_tj_launch_refuses() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, None);
    world.end(&launch);
    world.world(&[]);
    let output = world.tj(&checkout, &["finish"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("this runs in no TJ session"), "{said}");
    assert_ne!(world.work(ONE), "finished", "{said}");
}

#[cfg(unix)]
#[test]
fn a_path_status_shows_cant_drive_the_terminal() {
    let mut world = World::new();
    let tree = world.worktree("x\u{1b}[2J", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    fs::write(tree.join("a.txt"), "unsaved\n").unwrap();
    world.end(&launch);
    world.world(&[]);
    let status = world.status();
    assert!(!status.contains('\u{1b}'), "{status:?}");
    assert!(status.contains("x\\u{1b}[2J"), "{status}");
}

#[cfg(unix)]
#[test]
fn git_never_runs_in_a_repository_inside_a_worktree() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let inner = tree.join("inner");
    git(&tree, &["init", "--quiet", "inner"]);
    // Its configuration is anyone's: Git would run this on `git status` there.
    let marker = world.root.path().join("ran");
    git(
        &inner,
        &[
            "config",
            "core.fsmonitor",
            &format!("touch '{}'; false", marker.display()),
        ],
    );
    fs::write(inner.join("notes.txt"), "one\n").unwrap();
    let launch = world.launch(ONE, &tree, None);
    fs::write(inner.join("notes.txt"), "one\ntwo\n").unwrap();
    world.end(&launch);
    world.world(&[]);
    let status = world.status();
    assert!(!marker.exists(), "{status}");
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

#[test]
fn finishing_a_session_whose_pull_request_just_merged_reports_the_merge() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let output = world.finish(ONE, Some("Shipped"));
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("Merged at"), "{said}");
    assert!(said.contains("the summary wasn't recorded"), "{said}");
}

#[test]
fn a_branch_the_remote_deleted_no_longer_puts_a_commit_on_a_remote() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(ONE, &checkout, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    git(&checkout, &["checkout", "--quiet", "-b", "feature/z"]);
    World::commit(&checkout, "a.txt");
    git(&checkout, &["push", "--quiet", "origin", "feature/z"]);
    world.end(&launch);
    git(&world.github(), &["branch", "--quiet", "-D", "feature/z"]);
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 commit on no remote"), "{status}");
}

#[test]
fn a_merge_outcome_names_the_pull_request_that_merged_last() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), None);
    world.end(&launch);
    world.watch(ONE, "https://github.com/paper/widget/pull/3", "w3");
    world.watch(ONE, "https://github.com/paper/widget/pull/4", "w4");
    let seed = world.root.path().join("seed");
    let earlier = World::commit(&seed, "four.txt");
    git(
        &seed,
        &["push", "--quiet", "origin", "HEAD:refs/pull/4/head"],
    );
    let later = World::publish(&world.checkout(), "main", 3);
    world.world(&[
        format!(
            "{} {REPOSITORY} 2026-12-03T12:05:00Z",
            pull(3, "MERGED", "three", &later, &later, &later, &[])
        ),
        format!(
            "{} {REPOSITORY} 2026-12-03T12:00:00Z",
            pull(4, "MERGED", "four", &earlier, &later, &later, &[])
        ),
    ]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains(&format!("Merged at {}", &later[..7])),
        "{status}"
    );
}

#[test]
fn a_session_finished_with_its_tab_open_that_commits_before_it_quits_is_unfinished() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    world.world(&[]);
    assert!(world.finish(ONE, None).status.success());
    thread::sleep(Duration::from_millis(1100));
    let commit = World::commit(&tree, "a.txt");
    world.end(&launch);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("commit {} is not merged", &commit[..7])),
        "{status}"
    );
}

#[test]
fn a_session_resumed_after_a_power_cut_has_its_changes_dated_again() {
    let mut world = World::new();
    let checkout = world.checkout();
    world.launch(ONE, &checkout, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.cut();
    let resumed = world.launch(ONE, &checkout, None);
    fs::write(checkout.join("notes.txt"), "notes\n").unwrap();
    world.end(&resumed);
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

#[test]
fn a_change_made_after_another_session_ended_is_dated_to_the_one_still_there() {
    let mut world = World::new();
    let checkout = world.checkout();
    let first = world.launch(ONE, &checkout, None);
    let second = world.launch(TWO, &checkout, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.end(&first);
    fs::write(checkout.join("notes.txt"), "notes\n").unwrap();
    world.end(&second);
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(TWO), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

/// A path as TJ prints it: Git's `/` separators become the platform's.
fn shown(path: &Path) -> String {
    path.components().collect::<PathBuf>().display().to_string()
}

#[test]
fn a_worktree_whose_git_file_broke_holds_its_session_as_unknown() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    fs::write(tree.join("draft.txt"), "draft\n").unwrap();
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    fs::write(tree.join(".git"), "gitdir: /nowhere\n").unwrap();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("unknown: Git couldn't read {}", shown(&tree))),
        "{status}"
    );
}

#[test]
fn a_commit_in_a_removed_worktree_of_another_repository_holds_its_session() {
    let mut world = World::new();
    let one = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&one);
    let other = world.clone("other");
    let path = other.join(".worktrees").join("y");
    git(
        &other,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature/y",
            path.to_str().unwrap(),
        ],
    );
    let tree = PathBuf::from(git(&path, &["rev-parse", "--show-toplevel"]));
    let again = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "y.txt");
    world.end(&again);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    // The branch stays, unpushed, in the other repository.
    git(
        &other,
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("commit {} in {}", &commit[..7], shown(&tree))),
        "{status}"
    );
    // With the other repository gone, its commit is still unknown.
    fs::remove_dir_all(&other).unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("is gone"), "{status}");
}

#[test]
fn changes_left_in_another_repository_hold_a_session_its_merge_would_finish() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let other = world.clone("other");
    let elsewhere = world.launch(ONE, &other, None);
    fs::write(other.join("notes.txt"), "notes\n").unwrap();
    world.end(&elsewhere);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("{}: 1 change not committed", shown(&other))),
        "{status}"
    );
}

#[test]
fn github_is_asked_in_requests_of_at_most_50_questions() {
    let mut world = World::new();
    let base = world.main();
    let launch = world.launch(ONE, &world.checkout(), None);
    world.end(&launch);
    let refspecs: Vec<String> = (1..=60)
        .map(|n| format!("{base}:refs/pull/{n}/head"))
        .collect();
    let mut push = vec!["push", "--quiet", "origin"];
    push.extend(refspecs.iter().map(String::as_str));
    git(&world.checkout(), &push);
    let mut lines = Vec::new();
    for n in 1..=60 {
        world.watch(
            ONE,
            &format!("https://github.com/paper/widget/pull/{n}"),
            &format!("w{n}"),
        );
        lines.push(pull(n, "OPEN", &format!("b{n}"), &base, &base, "-", &[]));
    }
    world.world(&lines);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert!(
        status.contains("https://github.com/paper/widget/pull/60 is open"),
        "{status}"
    );
    assert_eq!(world.graphql_calls(), 2);
}

#[test]
fn github_is_never_asked_again_about_a_merged_commit_or_finished_work() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    git(&tree, &["checkout", "--quiet", "-b", "feature/second"]);
    let second = World::commit(&tree, "b.txt");
    git(&tree, &["checkout", "--quiet", "feature/x"]);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    world.status();
    world.status();
    assert_eq!(world.work(ONE), "unfinished");
    assert_eq!(world.asked(&commit), 1, "recorded merged after the first");
    assert_eq!(world.asked(&second), 2, "not merged, so asked each time");
    git(&tree, &["branch", "--quiet", "-D", "feature/second"]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
    let calls = world.graphql_calls();
    world.status();
    assert_eq!(
        world.graphql_calls(),
        calls,
        "finished work that didn't run again"
    );
}

#[test]
fn a_session_bound_after_its_launch_ran_has_its_changes_dated_to_it() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.open(None, &checkout, Some(ISSUE));
    fs::write(checkout.join("notes.txt"), "notes\n").unwrap();
    thread::sleep(Duration::from_millis(1100));
    world.bind(&launch, ONE);
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

#[test]
fn a_launch_that_never_bound_takes_nothing_from_the_session_before() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let one = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    fs::write(tree.join("draft.txt"), "draft\n").unwrap();
    world.end(&one);
    // A new Codex session quit before it made a conversation.
    let quit = world.open(None, &tree, None);
    world.end(&quit);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("{}: 1 change not committed", shown(&tree))),
        "{status}"
    );
}

#[test]
fn a_removed_checkout_outside_worktrees_still_holds_its_unpushed_commits() {
    let mut world = World::new();
    let checkout = world.checkout();
    let path = world.root.path().join("widget-fix");
    git(
        &checkout,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "fix",
            path.to_str().unwrap(),
        ],
    );
    let fix = PathBuf::from(git(&path, &["rev-parse", "--show-toplevel"]));
    let launch = world.launch(ONE, &fix, Some(ISSUE));
    World::commit(&fix, "fix.txt");
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    // The branch stays, unpushed.
    git(
        &checkout,
        &["worktree", "remove", "--force", fix.to_str().unwrap()],
    );
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!(
            "{}: 1 commit on no remote and not merged",
            shown(&fix)
        )),
        "{status}"
    );
}

#[test]
fn an_open_item_whose_sessions_all_finished_stays_listed_until_it_closes() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    assert!(world.finish(ONE, None).status.success());
    let listed = "Open items whose sessions have all finished\n  github:github.com/paper/widget:7";
    let status = world.status();
    assert!(status.contains(listed), "{status}");
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert!(!status.contains("Open items"), "{status}");
    // Known closed, it isn't asked about again.
    let asked = world.graphql_calls();
    world.status();
    assert_eq!(world.graphql_calls(), asked);
}

#[test]
fn finish_lists_open_items_when_its_own_look_finished_the_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let one = world.launch(ONE, &tree, Some(ISSUE));
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&one);
    let merge = world.merge(&head, "squash");
    world.world(&[
        pull(5, "MERGED", "feature/x", &head, &base, &merge, &[&commit]),
        "issue 7 OPEN".to_owned(),
    ]);
    let output = world.finish(ONE, None);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}");
    assert!(said.contains("Merged at"), "{said}");
    assert!(
        said.contains(
            "Open items whose sessions have all finished\n  github:github.com/paper/widget:7"
        ),
        "{said}"
    );
}

#[test]
fn an_ending_is_recorded_when_its_snapshot_fails_and_the_failure_is_logged() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    fs::write(tree.join(".git"), "gitdir: /nowhere\n").unwrap();
    world.end(&launch);
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    let ended: Option<String> = dsl::sql::<diesel::sql_types::Nullable<Text>>(
        "SELECT ended_at FROM launches WHERE launch_id = ",
    )
    .bind::<Text, _>(&launch)
    .get_result(&mut db)
    .unwrap();
    assert!(ended.is_some());
    let log = fs::read_to_string(world.state().join("runtime.log")).unwrap();
    assert!(
        log.contains(&format!(
            "Couldn't snapshot the changes in {}",
            shown(&tree)
        )),
        "{log}"
    );
}

#[test]
fn a_worktree_removed_before_any_look_still_holds_its_unpushed_commit() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    let commit = World::commit(&tree, "a.txt");
    world.end(&launch);
    // Tidied up before any look, with its branch kept.
    git(
        &world.checkout(),
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!("commit {} is not merged", &commit[..7])),
        "{status}"
    );
}

/// The session that started the worktree at `path`, if TJ decided one.
fn starter(world: &World, path: &Path) -> Option<String> {
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    let rows: Vec<(String, Option<String>)> =
        dsl::sql::<(Text, diesel::sql_types::Nullable<Text>)>(
            "SELECT w.path, s.native_id FROM worktrees w LEFT JOIN sessions s ON s.id = w.starter",
        )
        .load(&mut db)
        .unwrap();
    // Git names the path with `/` on Windows too, and TJ records it as the file system does.
    rows.into_iter()
        .find(|(recorded, _)| shown(Path::new(recorded)) == shown(path))
        .unwrap_or_else(|| panic!("no worktree is recorded at {}", path.display()))
        .1
}

#[test]
fn a_merge_finished_sessions_item_seen_closed_is_not_asked_about_again() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    let merged = pull(5, "MERGED", "feature/x", &head, &base, &merge, &[&commit]);
    world.world(&[merged.clone(), "issue 7 OPEN".to_owned()]);
    world.status();
    assert_eq!(world.work(ONE), "finished");
    // Checked again only for changes, it still records that its item closed.
    world.world(&[merged, "issue 7 CLOSED".to_owned()]);
    world.status();
    let asked = world.asked("issue 7");
    world.status();
    assert_eq!(world.asked("issue 7"), asked);
}

#[cfg(unix)]
#[test]
fn every_changed_file_is_hashed_by_one_git_process() {
    use std::os::unix::fs::PermissionsExt as _;

    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let real = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let hashes = world.bin.join("hashes");
    let wrapper = world.bin.join("git");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ncase \"$*\" in *hash-object*) echo >> '{}';; esac\nexec '{}' \"$@\"\n",
            hashes.display(),
            real.trim()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    for n in 0..300 {
        fs::write(tree.join(format!("draft-{n}.txt")), format!("{n}\n")).unwrap();
    }
    fs::write(tree.join("line\nbreak.txt"), "apart\n").unwrap();
    fs::write(tree.join("\"out.txt\""), "quoted\n").unwrap();
    fs::write(tree.join("trail\r"), "carriage\n").unwrap();
    let launch = world.launch(ONE, &tree, None);
    world.end(&launch);
    let status = world.status();
    assert!(status.contains("303 changes not committed"), "{status}");
    // One process for each of three readings.
    let processes = fs::read_to_string(&hashes).unwrap().lines().count();
    assert!(processes <= 3, "{processes} hash-object processes");
    let log = fs::read_to_string(world.state().join("runtime.log")).unwrap_or_default();
    assert!(!log.contains("Couldn't snapshot"), "{log}");
}

#[test]
fn finish_looks_through_the_recorded_repository_when_the_worktree_is_gone() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    git(
        &world.checkout(),
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    world.world(&[
        pull(5, "MERGED", "feature/x", &head, &base, &merge, &[&commit]),
        "issue 7 OPEN".to_owned(),
    ]);
    let output = world.finish(ONE, None);
    let said = String::from_utf8(output.stdout).unwrap();
    let warned = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{warned}");
    assert!(said.contains("Merged at"), "{said}{warned}");
    assert!(
        said.contains(
            "Open items whose sessions have all finished\n  github:github.com/paper/widget:7"
        ),
        "{said}"
    );

    // Its whole repository gone too, no look runs, and it says why.
    let other = world.clone("other");
    let launch = world.launch(TWO, &other, Some(SECOND_ISSUE));
    world.end(&launch);
    fs::remove_dir_all(&other).unwrap();
    // Unchecked, it doesn't finish; abandoned, it does.
    let output = world.finish(TWO, None);
    let warned = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success(), "{warned}");
    assert!(warned.contains("No look ran first"), "{warned}");
    assert!(warned.contains("TJ couldn't check"), "{warned}");
    let output = world.abandon(TWO, None);
    let said = String::from_utf8(output.stdout).unwrap();
    let warned = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{warned}");
    assert!(said.contains("declared by you, abandoned"), "{said}");
    assert!(
        said.contains(
            "Open items whose sessions have all finished\n  github:github.com/paper/widget:8"
        ),
        "{said}"
    );
    assert_eq!(world.work(TWO), "finished");
}

#[test]
fn a_remote_github_names_differently_is_skipped_and_an_alias_is_used() {
    let mut world = World::new();
    let checkout = world.checkout();
    let github = world.github();
    // `origin` is an SSH host alias Git rewrites to the repository, and `upstream` is another
    // repository on GitHub.
    git(
        &checkout,
        &[
            "config",
            &format!("url.{}.insteadOf", github.display()),
            "widget-alias:paper/widget",
        ],
    );
    git(
        &checkout,
        &["remote", "set-url", "origin", "widget-alias:paper/widget"],
    );
    git(
        &checkout,
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/acme/widget",
        ],
    );
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[cfg(unix)]
#[test]
fn a_remote_naming_the_repository_before_a_rename_is_fetched() {
    let mut world = World::new();
    let checkout = world.checkout();
    let github = world.github();
    // `origin` names the repository as it was before a rename, which GitHub follows. Git
    // fetches it over SSH, here from the stand-in repository, and pushes there directly.
    git(
        &checkout,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:paper/old-widget.git",
        ],
    );
    git(
        &checkout,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            github.to_str().unwrap(),
        ],
    );
    git(&checkout, &["config", "ssh.variant", "simple"]);
    git(
        &checkout,
        &[
            "config",
            "core.sshCommand",
            &format!("git upload-pack '{}' #", github.display()),
        ],
    );
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    // Until GitHub says the old name is this repository, no remote is.
    let status = world.status();
    assert!(
        status.contains("no remote to fetch paper/widget from"),
        "{status}"
    );
    fs::write(
        world.bin.join("renamed"),
        format!("paper/old-widget {REPOSITORY}\n"),
    )
    .unwrap();
    let status = world.status();
    assert!(!status.contains("Couldn't ask GitHub"), "{status}");
    assert_eq!(world.work(ONE), "finished", "{status}");
    let calls = fs::read_to_string(world.bin.join("calls")).unwrap();
    assert!(
        calls.contains("asked repository paper/old-widget"),
        "{calls}"
    );
}

#[test]
fn a_launch_naming_an_unrecorded_parent_is_refused_and_a_stored_one_is_left_out() {
    let mut world = World::new();
    let checkout = world.checkout();
    let pid = world.wrapper().to_string();
    let profile = world.root.path().join("claude");
    let unrecorded = format!("codex:{TWO}");
    let output = world.tj(
        world.root.path(),
        &[
            "sessions",
            "open",
            "--launch-id",
            "019a0000-0000-7000-8000-0000000000aa",
            "--host",
            "claude",
            "--wrapper-pid",
            &pid,
            "--cwd",
            checkout.to_str().unwrap(),
            "--claude-profile",
            profile.to_str().unwrap(),
            "--parent",
            &unrecorded,
        ],
    );
    assert!(!output.status.success());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("is not recorded"), "{said}");

    // One recorded before TJ refused them never fails a look.
    let launch = world.open(None, &checkout, None);
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    sql_query("UPDATE launches SET parent = ?1 WHERE launch_id = ?2")
        .bind::<Text, _>(&unrecorded)
        .bind::<Text, _>(&launch)
        .execute(&mut db)
        .unwrap();
    let output = world.tj(&checkout, &["status"]);
    let warned = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{warned}");
    assert!(
        warned.contains(&format!(
            "Left out launches credited to session {unrecorded}"
        )),
        "{warned}"
    );
}

#[test]
fn without_the_remotes_head_the_default_branch_is_the_one_github_names() {
    let mut world = World::new();
    git(&world.checkout(), &["remote", "set-head", "origin", "-d"]);
    // Git 2.48 and later would otherwise set it again at the next fetch.
    git(
        &world.checkout(),
        &["config", "remote.origin.followRemoteHEAD", "never"],
    );
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    let merge = world.merge(&head, "squash");
    git(&tree, &["fetch", "--quiet", "origin"]);
    git(&tree, &["checkout", "--quiet", "--detach", "origin/main"]);
    git(&tree, &["branch", "--quiet", "-D", "feature/x"]);
    world.end(&launch);
    world.world(&[
        pull(5, "MERGED", "feature/x", &head, &base, &merge, &[&commit]),
        format!("default {}", world.main()),
    ]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(world.asked("default") >= 1);
}

#[test]
fn a_running_first_launch_that_hasnt_bound_leaves_the_starter_undecided() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    // A new Codex session, unbound until its first conversation, then Claude.
    let codex = world.open(None, &tree, None);
    world.launch(ONE, &tree, None);
    world.status();
    assert_eq!(starter(&world, &tree), None);
    world.bind(&codex, TWO);
    world.status();
    assert_eq!(starter(&world, &tree).as_deref(), Some(TWO));
}

#[test]
fn the_launch_that_opens_a_new_worktree_starts_it_once_its_client_runs() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, None);
    // Recorded with its snapshot before its client starts, it starts nothing yet.
    assert_eq!(starter(&world, &tree), None);
    world.status();
    assert_eq!(starter(&world, &tree).as_deref(), Some(ONE));
}

#[cfg(target_os = "linux")]
#[test]
fn paths_that_arent_utf8_are_each_recorded_apart() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    for name in [b"caf\xe8".as_slice(), b"caf\xe9"] {
        fs::write(tree.join(OsStr::from_bytes(name)), "").unwrap();
    }
    let launch = world.launch(ONE, &tree, None);
    world.end(&launch);
    let log = fs::read_to_string(world.state().join("runtime.log")).unwrap_or_default();
    assert!(!log.contains("Couldn't snapshot"), "{log}");
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    let paths: Vec<String> = dsl::sql::<Text>("SELECT path FROM checkout_changes ORDER BY path")
        .load(&mut db)
        .unwrap();
    assert_eq!(paths, ["/caf%E8", "/caf%E9"]);
}

#[test]
fn a_worktree_removed_before_its_session_quit_leaves_its_work_unknown() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    let merge = world.merge(&head, "squash");
    // Committed, merged and tidied up before quitting: what it did since the last snapshot is
    // unknown.
    git(
        &world.checkout(),
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    world.end(&launch);
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_ne!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains(&format!("{} is gone", shown(&tree))),
        "{status}"
    );
}

/// End `launch` as a launcher does when its client never started.
fn never_started(world: &World, launch: &str) {
    world.ok(
        world.root.path(),
        &[
            "sessions",
            "end",
            "--launch-id",
            launch,
            "--reason",
            "not-started",
        ],
    );
}

#[test]
fn a_launch_whose_client_never_started_is_no_visit_and_starts_nothing() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let failed = world.launch(TWO, &tree, None);
    never_started(&world, &failed);
    world.launch(ONE, &tree, None);
    world.status();
    assert_eq!(starter(&world, &tree).as_deref(), Some(ONE));

    // A resume that never started doesn't take the worktree's changes from the session there.
    let mut world = World::new();
    let tree = world.worktree("y", "feature/y");
    let base = world.main();
    let one = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/y", 5);
    fs::write(tree.join("draft.txt"), "draft\n").unwrap();
    world.end(&one);
    let failed = world.launch(TWO, &tree, None);
    never_started(&world, &failed);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/y",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("1 change not committed"), "{status}");
}

impl World {
    /// Run `tj-listener` with `args` while the next look waits on GitHub.
    fn during(&self, args: &[&str]) {
        let mut lines = vec![
            env!("CARGO_BIN_EXE_tj-listener").to_owned(),
            "--state".to_owned(),
            self.state().to_str().unwrap().to_owned(),
        ];
        lines.extend(args.iter().map(|a| (*a).to_owned()));
        fs::write(self.bin.join("during"), lines.join("\n")).unwrap();
    }
}

#[test]
fn an_item_linked_while_a_look_waits_on_github_stops_it_finishing() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 OPEN".to_owned()]);
    let handle = format!("claude:{ONE}");
    world.during(&[
        "sessions",
        "link",
        "--session",
        &handle,
        "--item",
        SECOND_ISSUE,
        "--claude-profile",
        "/nowhere",
    ]);
    let status = world.status();
    assert!(
        !world.bin.join("during").exists(),
        "the link ran during the look"
    );
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    world.status();
    assert_eq!(world.work(ONE), "unfinished", "its new item is open");
}

#[test]
fn a_session_resumed_while_a_look_waits_on_github_is_left_for_the_next_look() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let pid = world.wrapper().to_string();
    let profile = world.root.path().join("claude");
    world.during(&[
        "sessions",
        "open",
        "--launch-id",
        "019a0000-0000-7000-8000-0000000000bb",
        "--host",
        "claude",
        "--wrapper-pid",
        &pid,
        "--cwd",
        tree.to_str().unwrap(),
        "--claude-profile",
        profile.to_str().unwrap(),
        "--session",
        ONE,
    ]);
    world.status();
    assert!(
        !world.bin.join("during").exists(),
        "the resume ran during the look"
    );
    assert_ne!(world.work(ONE), "finished");
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    let events = world.events(ONE);
    assert_eq!(events.len(), 1);
    assert!(events[0].1.is_none(), "its running session takes it");
}

#[test]
fn a_pull_request_watched_before_an_offline_finish_reopens_nothing() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    // Its tab stays open throughout.
    world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.watch(ONE, "https://github.com/paper/widget/pull/5", "watch-5");
    world.world(&[pull(5, "OPEN", "feature/x", &head, &base, "-", &[])]);
    fs::write(world.bin.join("signed-out"), "").unwrap();
    let output = world.abandon(ONE, None);
    assert!(output.status.success());
    fs::remove_file(world.bin.join("signed-out")).unwrap();
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        world.events(ONE).iter().all(|(kind, _)| kind != "reopened"),
        "{:?}",
        world.events(ONE)
    );
}

#[test]
fn a_checkout_git_stalls_on_is_unknown_once_its_reading_runs_out_of_time() {
    let mut world = World::new();
    let tree = world.worktree("stalled", "feature/stalled");
    let launch = world.launch(ONE, &tree, Some(ISSUE));
    world.end(&launch);
    compile("stall_git.rs", &world.bin.join(executable("git")));
    fs::write(world.bin.join("stall"), "stalled").unwrap();
    world.world(&["issue 7 OPEN".to_owned()]);
    let started = std::time::Instant::now();
    let status = world.status();
    assert!(started.elapsed() < Duration::from_mins(1), "{status}");
    assert!(status.contains("Git took too long to read"), "{status}");
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

/// Each session recorded with commit `oid`, by its native ID, and whether the commit is shared.
fn commit_rows(world: &World, oid: &str) -> Vec<(String, bool)> {
    #[derive(diesel::QueryableByName)]
    struct Row {
        #[diesel(sql_type = Text)]
        native_id: String,
        #[diesel(sql_type = diesel::sql_types::Bool)]
        shared: bool,
    }
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    sql_query(
        "SELECT s.native_id, c.shared FROM session_commits c JOIN sessions s ON s.id = c.session \
         WHERE c.oid = ?1 ORDER BY s.native_id",
    )
    .bind::<Text, _>(oid)
    .load::<Row>(&mut db)
    .unwrap()
    .into_iter()
    .map(|r| (r.native_id, r.shared))
    .collect()
}

#[test]
fn a_checkout_a_session_came_to_while_the_look_read_it_is_left_for_the_next_look() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    world.launch(ONE, &tree, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    compile("stall_git.rs", &world.bin.join(executable("git")));
    // As the look starts reading the worktree, a second session opens there and commits.
    let pid = world.wrapper().to_string();
    let profile = world.root.path().join("claude");
    let state = world.state();
    let during = [
        "--absolute-git-dir",
        env!("CARGO_BIN_EXE_tj-listener"),
        "--state",
        state.to_str().unwrap(),
        "sessions",
        "open",
        "--launch-id",
        "019a0000-0000-7000-8000-0000000000cc",
        "--host",
        "claude",
        "--wrapper-pid",
        &pid,
        "--cwd",
        tree.to_str().unwrap(),
        "--claude-profile",
        profile.to_str().unwrap(),
        "--session",
        TWO,
        "",
        "git",
        "-C",
        tree.to_str().unwrap(),
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "b",
    ];
    fs::write(world.bin.join("git-during"), during.join("\n")).unwrap();
    let status = world.status();
    assert!(
        !world.bin.join("git-during").exists(),
        "the second session came during the look"
    );
    let commit = git(&tree, &["rev-parse", "HEAD"]);
    assert_eq!(commit_rows(&world, &commit), [], "{status}");
    assert!(
        status.contains(&format!(
            "launches came to or left {} while the look read it",
            shown(&tree)
        )),
        "{status}"
    );
    let status = world.status();
    assert_eq!(
        commit_rows(&world, &commit),
        [(ONE.to_owned(), true), (TWO.to_owned(), true)],
        "{status}"
    );
}

#[test]
fn a_worktree_made_again_at_its_path_leaves_what_was_done_in_the_old_one_unknown() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    world.world(&[pull(5, "OPEN", "feature/x", &head, &base, "-", &[&commit])]);
    world.status();
    // It commits again after the last snapshot, then makes the worktree again before quitting.
    World::commit(&tree, "b.txt");
    let path = tree.to_str().unwrap();
    git(&world.checkout(), &["worktree", "remove", "--force", path]);
    thread::sleep(Duration::from_millis(1100));
    git(
        &world.checkout(),
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "other",
            path,
            "origin/main",
        ],
    );
    world.end(&launch);
    let merge = world.merge(&head, "squash");
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_ne!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains(&format!(
            "the worktree TJ read at {} was removed and another made there",
            shown(&tree)
        )),
        "{status}"
    );
}

#[test]
fn a_refused_resume_in_a_broken_checkout_holds_nothing() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    let tree = world.worktree("y", "feature/y");
    let refused = world.launch(ONE, &tree, None);
    never_started(&world, &refused);
    fs::write(tree.join(".git"), "gitdir: /nowhere\n").unwrap();
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(!status.contains(&shown(&tree)), "{status}");
}

#[test]
fn a_refused_resume_after_a_finish_reopens_nothing() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.end(&launch);
    assert!(world.abandon(ONE, Some("done")).status.success());
    fs::write(tree.join("later.txt"), "later\n").unwrap();
    let refused = world.launch(ONE, &tree, None);
    never_started(&world, &refused);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    let kinds: Vec<String> = world.events(ONE).into_iter().map(|e| e.0).collect();
    assert_eq!(kinds, ["finished"]);
}

#[cfg(unix)]
#[test]
fn ctrl_c_stops_status_with_the_github_cli_it_waits_on() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    let before = world.work(ONE);
    fs::write(world.bin.join("hang"), "").unwrap();
    let mut status = world
        .command(&world.checkout(), &["status"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    let hung = loop {
        if let Ok(pid) = fs::read_to_string(world.bin.join("hung"))
            && !pid.is_empty()
        {
            break pid;
        }
        assert!(started.elapsed() < Duration::from_mins(1), "gh never ran");
        thread::sleep(Duration::from_millis(50));
    };
    let signal = |name: &str, pid: &str| {
        Command::new("kill")
            .args([name, pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(signal("-INT", &status.id().to_string()));
    let stopped = std::time::Instant::now();
    let exit = loop {
        if let Some(exit) = status.try_wait().unwrap() {
            break exit;
        }
        assert!(
            stopped.elapsed() < Duration::from_secs(30),
            "status ignored Ctrl-C"
        );
        thread::sleep(Duration::from_millis(50));
    };
    assert!(!exit.success());
    assert!(!signal("-0", hung.trim()), "the stand-in gh still runs");
    assert_eq!(world.work(ONE), before);
}

#[test]
fn a_subagent_sessions_item_is_asked_about_and_listed_through_its_parent() {
    let mut world = World::new();
    let checkout = world.checkout();
    let parent = world.launch(ONE, &checkout, None);
    let child = subagent(&mut world, &checkout, Some(ISSUE));
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    assert!(world.asked("issue 7") > 0, "{status}");
    let listed = "Open items whose sessions have all finished\n  github:github.com/paper/widget:7";
    assert!(
        !status.contains(listed),
        "its parent hasn't finished: {status}"
    );
    world.end(&parent);
    // Its subagent still runs, so it can't finish yet.
    let output = world.finish(ONE, None);
    let warned = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success(), "{warned}");
    assert!(
        warned.contains(&format!(
            "claude:{TWO}, a subagent of claude:{ONE}, still runs"
        )),
        "{warned}"
    );
    world.end(&child);
    let output = world.finish(ONE, None);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}");
    assert!(said.contains(listed), "{said}");
    let status = world.status();
    assert!(status.contains(listed), "{status}");
}

/// Open session `TWO` in `folder` as a subagent of session `ONE`, with `item` linked if given.
/// Returns its launch's id.
fn subagent(world: &mut World, folder: &Path, item: Option<&str>) -> String {
    opened_by(
        world,
        ONE,
        TWO,
        "019a0000-0000-7000-8000-0000000000dd",
        folder,
        item,
    )
}

/// Open session `id` in `folder` with launch `launch`, as a subagent of session `parent`, with
/// `item` linked if given. Returns its launch's id.
fn opened_by(
    world: &mut World,
    parent: &str,
    id: &str,
    launch: &str,
    folder: &Path,
    item: Option<&str>,
) -> String {
    let pid = world.wrapper().to_string();
    let profile = world.root.path().join("claude");
    let parent = format!("claude:{parent}");
    let mut args = vec![
        "sessions",
        "open",
        "--launch-id",
        launch,
        "--host",
        "claude",
        "--wrapper-pid",
        &pid,
        "--cwd",
        folder.to_str().unwrap(),
        "--claude-profile",
        profile.to_str().unwrap(),
        "--parent",
        &parent,
        "--session",
        id,
    ];
    if let Some(item) = item {
        args.extend(["--item", item]);
    }
    world.ok(world.root.path(), &args);
    launch.to_owned()
}

#[test]
fn a_subagent_of_a_subagent_counts_toward_the_main_session() {
    let mut world = World::new();
    let checkout = world.checkout();
    let tree = world.worktree("x", "feature/x");
    let main = world.launch(ONE, &checkout, None);
    let helper = subagent(&mut world, &checkout, Some(ISSUE));
    let grandchild = GRANDCHILD;
    let deeper = opened_by(
        &mut world,
        TWO,
        grandchild,
        "019a0000-0000-7000-8000-0000000000ee",
        &tree,
        None,
    );
    world.end(&deeper);
    world.end(&helper);
    world.end(&main);
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(!status.contains(TWO), "{status}");
    assert!(!status.contains(grandchild), "{status}");
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains("Item closed: github:github.com/paper/widget:7"),
        "{status}"
    );
    // It runs again and commits: new work reopens it.
    let again = world.launch(ONE, &tree, None);
    World::commit(&tree, "a.txt");
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

const GRANDCHILD: &str = "019a0000-0000-7000-8000-00000000f003";

#[test]
fn a_subagent_of_a_subagent_running_again_has_the_main_session_checked() {
    let mut world = World::new();
    let checkout = world.checkout();
    let tree = world.worktree("x", "feature/x");
    let main = world.launch(ONE, &checkout, None);
    let helper = subagent(&mut world, &checkout, None);
    let deeper = opened_by(
        &mut world,
        TWO,
        GRANDCHILD,
        "019a0000-0000-7000-8000-0000000000ee",
        &tree,
        None,
    );
    world.end(&deeper);
    world.end(&helper);
    world.end(&main);
    world.world(&[]);
    assert!(world.finish(ONE, None).status.success());
    // Only the subagent's subagent runs again, and commits.
    let again = opened_by(
        &mut world,
        TWO,
        GRANDCHILD,
        "019a0000-0000-7000-8000-0000000000ef",
        &tree,
        None,
    );
    World::commit(&tree, "a.txt");
    world.end(&again);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
}

/// Whether each item `native_id`'s session links was seen open, as recorded.
fn seen_open(world: &World, native_id: &str) -> Vec<Option<bool>> {
    #[derive(diesel::QueryableByName)]
    struct Row {
        #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Bool>)]
        item_was_open: Option<bool>,
    }
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    sql_query(
        "SELECT l.item_was_open FROM session_links l JOIN sessions s ON s.id = l.session \
         WHERE s.native_id = ?1",
    )
    .bind::<Text, _>(native_id)
    .load::<Row>(&mut db)
    .unwrap()
    .into_iter()
    .map(|r| r.item_was_open)
    .collect()
}

#[test]
fn a_subagents_items_are_recorded_with_its_main_sessions_however_deep() {
    let mut world = World::new();
    let checkout = world.checkout();
    let main = world.launch(ONE, &checkout, None);
    let helper = subagent(&mut world, &checkout, Some(ISSUE));
    let deeper = opened_by(
        &mut world,
        TWO,
        GRANDCHILD,
        "019a0000-0000-7000-8000-0000000000ee",
        &checkout,
        Some(SECOND_ISSUE),
    );
    world.end(&deeper);
    world.end(&helper);
    world.end(&main);
    world.world(&["issue 7 OPEN".to_owned(), "issue 8 OPEN".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert_eq!(seen_open(&world, TWO), [Some(true)], "{status}");
    assert_eq!(seen_open(&world, GRANDCHILD), [Some(true)], "{status}");
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn a_session_whose_parent_isnt_recorded_is_its_own_main_session() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let launch = world.launch(ONE, &tree, None);
    // An earlier build recorded any `--parent`.
    let unrecorded = format!("codex:{TWO}");
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    sql_query("UPDATE sessions SET parent = ?1 WHERE native_id = ?2")
        .bind::<Text, _>(&unrecorded)
        .bind::<Text, _>(ONE)
        .execute(&mut db)
        .unwrap();
    sql_query("UPDATE launches SET parent = ?1 WHERE launch_id = ?2")
        .bind::<Text, _>(&unrecorded)
        .bind::<Text, _>(&launch)
        .execute(&mut db)
        .unwrap();
    let commit = World::commit(&tree, "a.txt");
    world.end(&launch);
    world.world(&[]);
    let output = world.tj(&tree, &["status"]);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(world.work(ONE), "unfinished", "{said}");
    assert_eq!(
        commit_rows(&world, &commit),
        [(ONE.to_owned(), false)],
        "{said}"
    );
}

#[test]
fn an_issue_linked_under_the_repositorys_name_before_a_rename_finishes_its_session() {
    let mut world = World::new();
    let checkout = world.checkout();
    let launch = world.launch(
        ONE,
        &checkout,
        Some("https://github.com/paper/old-widget/issues/7"),
    );
    world.end(&launch);
    fs::write(
        world.bin.join("renamed"),
        format!("paper/old-widget {REPOSITORY}\n"),
    )
    .unwrap();
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(status.contains("not closed"), "{status}");
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(status.contains("Item closed"), "{status}");
    let calls = fs::read_to_string(world.bin.join("calls")).unwrap();
    assert!(
        calls.contains("asked repository paper/old-widget"),
        "{calls}"
    );
}

#[test]
fn an_open_item_a_subagent_links_keeps_its_parent_unfinished() {
    let mut world = World::new();
    let checkout = world.checkout();
    let parent = world.launch(ONE, &checkout, Some(ISSUE));
    let helper = subagent(&mut world, &checkout, Some(SECOND_ISSUE));
    world.end(&helper);
    world.end(&parent);
    world.world(&["issue 7 OPEN".to_owned(), "issue 8 OPEN".to_owned()]);
    world.status();
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 OPEN".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains("github:github.com/paper/widget:8 not closed"),
        "{status}"
    );
    world.world(&["issue 7 CLOSED".to_owned(), "issue 8 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
}

#[test]
fn a_pull_request_a_subagent_watches_holds_its_parent_until_it_merges() {
    let mut world = World::new();
    let checkout = world.checkout();
    let parent = world.launch(ONE, &checkout, None);
    let helper = subagent(&mut world, &checkout, None);
    world.end(&helper);
    world.end(&parent);
    world.watch(TWO, "https://github.com/paper/widget/pull/3", "w");
    let base = World::publish(&checkout, "main", 3);
    world.world(&[pull(3, "OPEN", "other", &base, &base, "-", &[])]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains("https://github.com/paper/widget/pull/3 is open"),
        "{status}"
    );
    world.world(&[pull(3, "MERGED", "other", &base, &base, &base, &[])]);
    let status = world.status();
    assert_eq!(world.work(ONE), "finished", "{status}");
    assert!(
        status.contains("https://github.com/paper/widget/pull/3 recorded by TJ"),
        "{status}"
    );
}

#[test]
fn finish_asks_about_a_session_tj_never_launched() {
    let world = World::new();
    let checkout = world.checkout();
    let found = "019a0000-0000-7000-8000-00000000f003";
    let transcript = world
        .root
        .path()
        .join(format!("claude/projects/fixture/{found}.jsonl"));
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    let record = serde_json::json!({
        "type": "user",
        "sessionId": found,
        "cwd": checkout,
        "message": {"content": "hello"},
    });
    fs::write(&transcript, format!("{record}\n")).unwrap();
    let profile = world.root.path().join("claude");
    world.ok(
        world.root.path(),
        &[
            "sessions",
            "link",
            "--session",
            &format!("claude:{found}"),
            "--item",
            ISSUE,
            "--claude-profile",
            profile.to_str().unwrap(),
        ],
    );
    world.world(&["issue 7 OPEN".to_owned()]);
    let output = world.finish(found, None);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}");
    assert!(world.asked("issue 7") > 0, "{said}");
    assert!(
        said.contains(
            "Open items whose sessions have all finished\n  github:github.com/paper/widget:7"
        ),
        "{said}"
    );
}

#[test]
fn a_session_whose_worktree_moved_is_left_unknown() {
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let base = world.main();
    let launch = world.launch(ONE, &tree, None);
    let commit = World::commit(&tree, "a.txt");
    let head = World::publish(&tree, "feature/x", 5);
    let merge = world.merge(&head, "squash");
    world.end(&launch);
    // Moved after the session quit, with no launch since, and edited at its new path.
    let moved = tree.with_file_name("y");
    move_worktree(&world, &tree, &moved);
    fs::write(moved.join("a.txt"), "edited\n").unwrap();
    world.world(&[pull(
        5,
        "MERGED",
        "feature/x",
        &head,
        &base,
        &merge,
        &[&commit],
    )]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!(
            "unknown: the worktree TJ read at {} moved to {}",
            shown(&tree),
            shown(&moved)
        )),
        "{status}"
    );
}

#[test]
fn a_session_launched_in_a_moved_worktree_is_left_unknown_and_nothing_is_recorded() {
    #[derive(diesel::QueryableByName)]
    struct Row {
        #[diesel(sql_type = Text)]
        path: String,
    }
    let mut world = World::new();
    let tree = world.worktree("x", "feature/x");
    let first = world.launch(ONE, &tree, Some(ISSUE));
    world.end(&first);
    world.world(&["issue 7 OPEN".to_owned()]);
    world.status();
    let moved = tree.with_file_name("y");
    move_worktree(&world, &tree, &moved);
    world.launch(TWO, &moved, Some(ISSUE));
    let commit = World::commit(&moved, "b.txt");
    let status = world.status();
    let unknown = format!(
        "unknown: the worktree TJ read at {} moved to {}",
        shown(&tree),
        shown(&moved)
    );
    assert_eq!(status.matches(&unknown).count(), 2, "{status}");
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert_eq!(world.work(TWO), "unfinished", "{status}");
    assert_eq!(commit_rows(&world, &commit), [], "{status}");
    let mut db = super::open(&world.state().join("workflows.sqlite3"));
    let paths: Vec<String> = sql_query("SELECT path FROM worktrees WHERE path LIKE '%worktrees%'")
        .load::<Row>(&mut db)
        .unwrap()
        .into_iter()
        .map(|r| r.path)
        .collect();
    // Git names it in its own form, so by its folder's name.
    let names: Vec<_> = paths.iter().map(|p| Path::new(p).file_name()).collect();
    assert_eq!(names, [tree.file_name()], "{status}");
}

/// Move the worktree at `from` to `to` as `git worktree move` does.
fn move_worktree(world: &World, from: &Path, to: &Path) {
    git(
        &world.checkout(),
        &[
            "worktree",
            "move",
            from.to_str().unwrap(),
            to.to_str().unwrap(),
        ],
    );
}

#[test]
fn the_github_cli_runs_in_the_checkout_without_variables_naming_another_repository() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    let other = world.clone("other");
    world.world(&["issue 7 OPEN".to_owned()]);
    let output = world
        .command(&world.checkout(), &["status"])
        .env("GIT_DIR", other.join(".git"))
        .env("GH_REPO", "paper/other")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(world.bin.join("calls")).unwrap();
    assert!(!calls.contains("env "), "{calls}");
    let top = PathBuf::from(git(&world.checkout(), &["rev-parse", "--show-toplevel"]));
    assert!(calls.contains(&format!("cwd {}", shown(&top))), "{calls}");
}

#[test]
fn status_says_why_unfinished_work_with_nothing_left_has_not_finished() {
    let mut world = World::new();
    let launch = world.launch(ONE, &world.checkout(), Some(ISSUE));
    world.end(&launch);
    world.world(&["issue 7 OPEN".to_owned()]);
    let status = world.status();
    let declare = format!("run `tj finish claude:{ONE} --summary \"…\"` if its work is done");
    assert!(
        status.contains(&format!(
            "nothing is left, but github:github.com/paper/widget:7 not closed: it finishes once \
             every item it links has been seen open and closed, or {declare}"
        )),
        "{status}"
    );

    // An item TJ can't ask about holds it, and says so.
    world.ok(
        world.root.path(),
        &[
            "sessions",
            "link",
            "--session",
            &format!("claude:{ONE}"),
            "--item",
            "https://tracker.example/tickets/9",
            "--claude-profile",
            "/nowhere",
        ],
    );
    world.world(&["issue 7 CLOSED".to_owned()]);
    let status = world.status();
    assert_eq!(world.work(ONE), "unfinished", "{status}");
    assert!(
        status.contains(&format!(
            "nothing is left, but url:https://tracker.example/tickets/9 can't be checked: not a \
             GitHub issue of this repository: {declare}"
        )),
        "{status}"
    );

    let mut world = World::new();
    let base = world.main();
    let launch = world.launch(ONE, &world.checkout(), None);
    world.end(&launch);
    world.watch(ONE, "https://github.com/paper/widget/pull/5", "watch-5");
    git(
        &world.checkout(),
        &["push", "--quiet", "origin", "HEAD:refs/pull/5/head"],
    );
    world.world(&[pull(5, "CLOSED", "feature/x", &base, &base, "-", &[])]);
    let status = world.status();
    assert!(
        status.contains(&format!(
            "nothing is left, but its pull requests closed without merging: {declare}"
        )),
        "{status}"
    );
}
