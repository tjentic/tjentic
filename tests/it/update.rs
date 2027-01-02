//! The update check, through an installed copy of `tj`: Cargo's record beside it names a local
//! repository it follows, and a stand-in `cargo` on `PATH` records each build and installs a
//! stand-in new build, so no test builds, reaches the network or touches a real install.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::TempDir;
use url::Url;

/// The command the tests gate: `tj review` runs the check before anything else.
const REVIEW: [&str; 8] = [
    "review",
    "https://github.com/paper/widget/pull/17",
    "--host",
    "claude",
    "--lane",
    "L4",
    "--reason",
    "Ordinary",
];

/// The commit this `tj` was built from.
const BUILT: &str = env!("TJ_COMMIT");

/// The toolchain this `tj`'s source pins.
const TOOLCHAIN: &str = env!("TJ_TOOLCHAIN");

/// An install of `tj` in a scratch root, following `main` of a scratch repository, with
/// scratch folders for everything `tj` reads.
struct Install {
    folder: TempDir,
}

impl Install {
    /// An install built from commit A, the one this `tj` was built from, so it names it, with
    /// `main` at `behind` more commits.
    fn new(behind: usize) -> Self {
        let install = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(install.origin()).unwrap();
        install.git(&["init", "--quiet", "--bare"]);
        install.git(&[
            "fetch",
            "--quiet",
            "--depth=1",
            env!("CARGO_MANIFEST_DIR"),
            BUILT,
        ]);
        install.git(&["update-ref", "refs/heads/main", BUILT]);
        install.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
        for _ in 0..behind {
            let next = install.git(&["commit-tree", "main^{tree}", "-p", "main", "-m", "next"]);
            install.git(&["update-ref", "refs/heads/main", &next]);
        }
        for folder in ["root/bin", "home", "cache", "state", "config", "bin"] {
            fs::create_dir_all(install.path(folder)).unwrap();
        }
        let program = install.program();
        fs::hard_link(env!("CARGO_BIN_EXE_tj"), &program)
            .or_else(|_| fs::copy(env!("CARGO_BIN_EXE_tj"), &program).map(drop))
            .unwrap();
        let source = format!("git+{}?branch=main#{}", install.url(), BUILT);
        install.record(&source);
        install
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn origin(&self) -> PathBuf {
        self.path("origin")
    }

    fn url(&self) -> String {
        Url::from_directory_path(self.origin()).unwrap().into()
    }

    fn program(&self) -> PathBuf {
        self.path("root/bin")
            .join(if cfg!(windows) { "tj.exe" } else { "tj" })
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(self.origin())
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// The commit `main` names now.
    #[cfg(unix)]
    fn head(&self) -> String {
        self.git(&["rev-parse", "main"])
    }

    /// Write Cargo's record of `tj`, installed from the source ID `source`.
    fn record(&self, source: &str) {
        let record = serde_json::json!({
            "installs": {
                format!("tj 0.1.0 ({source})"): {
                    "version_req": null,
                    "bins": [self.program().file_name().unwrap().to_str().unwrap()],
                    "features": [], "all_features": false, "no_default_features": false,
                    "profile": "release",
                }
            }
        });
        fs::write(self.path("root/.crates2.json"), record.to_string()).unwrap();
    }

    /// Put a stand-in `name` first on `PATH`, a shell script with `body`.
    #[cfg(unix)]
    fn stand_in(&self, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let file = self.path("bin").join(name);
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A stand-in `cargo` that records its arguments, folder and build folders, then sleeps
    /// `pause` seconds and installs a stand-in `tj` at `main`'s commit, which records what it is
    /// run with, and answers an app's relay as this `tj` does; and a `rustup` that records what it
    /// installs. Both also print what the real ones do.
    #[cfg(unix)]
    fn builds(&self, pause: u32) {
        let new = self.head();
        let log = self.path("cargo.log");
        let record = self.path("root/.crates2.json");
        let first = BUILT;
        let started = self.path("started.log");
        let calls = self.path("calls.log");
        let answer = self.path("answer.json");
        fs::write(
            &answer,
            r#"{"content":[{"type":"text","text":"From the new build"}],"isError":false}"#,
        )
        .unwrap();
        let probe = self.path("rustup-probe.log");
        let program = self.program();
        // Outside a `bin`, this copy uses the install's folders and is never checked.
        let real = self.path("next");
        fs::create_dir(&real).unwrap();
        let real = real.join("tj");
        fs::hard_link(&program, &real).unwrap();
        let real = real.display();
        let program = program.display();
        let log = log.display();
        let record = record.display();
        let started = started.display();
        let calls = calls.display();
        let answer = answer.display();
        let probe = probe.display();
        self.stand_in(
            "cargo",
            &format!(
                "printf '%s|%s|%s|%s|%s\\n' \"$*\" \"$PWD\" \"$TMPDIR\" \"$CARGO_TARGET_DIR\" \"$TJ_EXPECTED_COMMIT\" >> '{log}'\n\
                 sleep {pause}\n\
                 printf '#!/bin/sh\\nif [ \"$1\" = --version ]; then echo \"tj 0.1.0 {new}\"; exit 0; fi\\nif [ \"$1\" = relay ]; then exec \"{real}\" \"$@\"; fi\\necho \"$*\" >> {started}\\ncase \"$*\" in *--call) head -n 1 >> {calls}; cat {answer}; exit 0;; esac\\nexit 7\\n' > '{program}.new'\n\
                 chmod +x '{program}.new' && mv '{program}.new' '{program}'\n\
                 sed 's/{first}/{new}/' '{record}' > '{record}.new' && mv '{record}.new' '{record}'\n\
                 echo 'cargo output'"
            ),
        );
        self.stand_in(
            "rustup",
            &format!(
                "if [ \"$1\" = --version ]; then printf '%s|%s\\n' \"$PWD\" \"$RUSTUP_AUTO_INSTALL\" >> '{probe}'; exit 0; fi\n\
                 echo \"rustup $*\" >> '{log}'\n\
                 if [ \"$1\" = run ]; then shift 2; exec \"$@\"; fi\n\
                 printf '\\n  {TOOLCHAIN}-aarch64-apple-darwin unchanged - rustc {TOOLCHAIN}\\n\\n'"
            ),
        );
    }

    /// Run the installed `tj` with `arguments`, in scratch folders, with the stand-ins first
    /// on `PATH`, and with the variables `extra`.
    fn run(&self, arguments: &[&str], extra: &[(&str, &str)]) -> Output {
        self.command(arguments, extra).output().unwrap()
    }

    fn command(&self, arguments: &[&str], extra: &[(&str, &str)]) -> Command {
        self.command_of(&self.program(), arguments, extra)
    }

    fn command_of(&self, program: &Path, arguments: &[&str], extra: &[(&str, &str)]) -> Command {
        let path = std::env::join_paths(
            std::iter::once(self.path("bin"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let mut command = Command::new(program);
        super::scratch(&mut command, self.folder.path())
            .current_dir(self.folder.path())
            .args(arguments)
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("CLAUDE_CONFIG_DIR", self.path("home/.claude"))
            .env("CODEX_HOME", self.path("home/.codex"));
        for (name, value) in extra {
            command.env(name, value);
        }
        command
    }

    /// Resume a Claude chat and send it `text`, as an app does, through the program beside the installed `tj`.
    #[cfg(unix)]
    fn resume_chat(&self, text: &str) -> Output {
        let relay = self.program().with_file_name("tj-claude");
        fs::copy(env!("CARGO_BIN_EXE_tj-agent"), &relay).unwrap();
        super::trust_every_project(&self.state());
        let input = self.path("input");
        let message = serde_json::json!({"type": "user", "message": {"content": text}});
        fs::write(&input, format!("{message}\n")).unwrap();
        let mut chat = self.command_of(
            &relay,
            &["--input-format", "stream-json", "--resume", super::THREAD],
            &[],
        );
        chat.current_dir(self.path("home"))
            .stdin(fs::File::open(input).unwrap());
        super::output_of_a_copy(&mut chat)
    }

    /// The lines the stand-in `cargo` and `rustup` recorded.
    fn builds_run(&self) -> Vec<String> {
        fs::read_to_string(self.path("cargo.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The folder and `RUSTUP_AUTO_INSTALL` of each `rustup --version` the update ran.
    #[cfg(unix)]
    fn rustup_probes(&self) -> Vec<String> {
        fs::read_to_string(self.path("rustup-probe.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The commands the stand-in new build ran.
    #[cfg(unix)]
    fn started(&self) -> Vec<String> {
        fs::read_to_string(self.path("started.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The tool calls the stand-in new build answered.
    #[cfg(unix)]
    fn calls(&self) -> Vec<serde_json::Value> {
        fs::read_to_string(self.path("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|call| serde_json::from_str(call).unwrap())
            .collect()
    }

    /// How many builds installed a new `tj`.
    #[cfg(unix)]
    fn installs(&self) -> usize {
        self.builds_run()
            .iter()
            .filter(|line| line.starts_with("install --locked "))
            .count()
    }

    /// A repository in the folder `tj` runs in, whose `[gates]` are `gates`.
    fn gates(&self, gates: &str) {
        let git = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(self.folder.path())
            .status();
        assert!(git.unwrap().success());
        fs::create_dir_all(self.path(".tjentic")).unwrap();
        fs::write(self.path(".tjentic/config.toml"), gates).unwrap();
    }

    /// The state folder `tj` uses here.
    fn state(&self) -> PathBuf {
        self.path("state/tjentic")
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A gate only a newer `tj` knows.
const NEW_GATE: &str = "[gates.reviews.stale]\nmode = \"refuse\"\n";

/// A session open since before an update starts another: the first call updates TJ, and the new
/// build answers it and every later one, for the conversation the client named.
#[cfg(unix)]
#[test]
fn a_tool_that_opens_a_session_is_answered_by_the_build_tj_updated_to() {
    use serde_json::json;
    use tj::domain::{
        client::Client,
        session::{Handle, Host},
    };

    let lane = json!({
        "judgement": uuid::Uuid::new_v4(), "place": "tab", "tab_title": "Verify", "lane": "L1",
        "reason": "Startup",
    });
    let mut create = super::mcp::item();
    let answer = lane.as_object().unwrap().clone();
    create.as_object_mut().unwrap().extend(answer);
    for (tool, arguments, app) in [
        ("lane", lane.clone(), false),
        ("create_item", create, false),
        ("lane", lane, true),
    ] {
        let install = Install::new(1);
        install.builds(0);
        let mut serve = vec!["mcp", "--host", "codex"];
        if app {
            serve.push("--app");
            let chat = Handle::new(Client::Codex, super::THREAD.parse().unwrap());
            let host = Host::new("t3", Some("chat")).unwrap();
            let mut store = tj::sqlite::Store::open(&install.state()).unwrap();
            store
                .register_in_host(chat, install.folder.path(), Some(&host), chrono::Utc::now())
                .unwrap();
        }
        let mut server = super::mcp::Server::start(&mut install.command(&serve, &[]));
        for _ in 0..2 {
            let caller = json!({"threadId": super::THREAD});
            let answer = server.call(tool, &arguments, Some(caller));
            assert_eq!(answer, (false, "From the new build".to_owned()), "{tool}");
        }

        assert_eq!(install.installs(), 1, "{tool}");
        serve.push("--call");
        assert_eq!(install.started(), vec![serve.join(" "); 2]);
        let calls = install.calls();
        assert_eq!(calls.len(), 2);
        for call in calls {
            assert_eq!(call["name"], tool);
            assert_eq!(call["arguments"], arguments);
            assert_eq!(call["_meta"]["threadId"], super::THREAD);
        }
    }
}

/// A gate this build doesn't know updates TJ before the tool or command that asks the gates, and
/// one that asks none leaves it alone.
#[cfg(unix)]
#[test]
fn a_gate_only_a_newer_tj_knows_updates_tj_first() {
    use serde_json::json;

    let watch = json!({"issue": super::ISSUE});
    for (tool, arguments) in [
        ("create_item", &super::mcp::item()),
        ("watch_pull_request", &watch),
    ] {
        let install = Install::new(1);
        install.builds(0);
        install.gates(NEW_GATE);
        let mut server =
            super::mcp::Server::start(&mut install.command(&["mcp", "--host", "codex"], &[]));

        let answer = server.call(tool, arguments, Some(json!({"threadId": super::THREAD})));

        assert_eq!(answer, (false, "From the new build".to_owned()), "{tool}");
        assert_eq!(install.calls()[0]["name"], tool);
        assert_eq!(install.installs(), 1, "{tool}");
    }

    let session = format!("claude:{}", super::THREAD);
    let link = ["sessions", "link", "--session", &session, "--item", "#1"];
    let register = ["register", "--host", "claude", "--thread", super::THREAD]
        .into_iter()
        .chain(["--item", "gadget", "--issue", super::ISSUE])
        .collect::<Vec<_>>();
    for command in [&["item", "create"][..], &link, &register] {
        let install = Install::new(1);
        install.builds(0);
        install.gates(NEW_GATE);

        let output = install.run(command, &[]);

        assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
        assert_eq!(install.started(), [command.join(" ")]);
    }

    let install = Install::new(1);
    install.builds(0);
    install.gates("[gates.items.ownership]\nmode = \"off\"\n");
    let mut server =
        super::mcp::Server::start(&mut install.command(&["mcp", "--host", "codex"], &[]));
    let (failed, text) = server.call("create_item", &super::mcp::item(), None);
    assert!(failed && !text.contains("new build"), "{text}");
    assert_eq!(install.installs(), 0);
}

/// Judging work asks no gate, so one this build doesn't know neither updates TJ nor stops it,
/// whether or not a newer build can be had.
#[cfg(unix)]
#[test]
fn a_lane_is_judged_whatever_gates_the_repository_sets() {
    use serde_json::json;

    for can_update in [true, false] {
        let install = Install::new(1);
        install.builds(0);
        if !can_update {
            let missing = Url::from_directory_path(install.path("missing")).unwrap();
            install.record(&format!("git+{missing}?branch=main#{BUILT}"));
        }
        install.gates(NEW_GATE);

        let listed = install.run(&["lane"], &[]);
        assert!(listed.status.success(), "{}", stderr(&listed));
        let session = [
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_SESSION_ID", super::THREAD),
        ];
        let asked = install.run(&["lane", "Parse"], &session);
        assert!(asked.status.success(), "{}", stderr(&asked));
        let mut server =
            super::mcp::Server::start(&mut install.command(&["mcp", "--host", "codex"], &[]));
        let caller = json!({"threadId": super::THREAD});
        let (failed, text) = server.call("lane", &json!({"work": "Parse"}), Some(caller));

        assert!(!failed, "{text}");
        assert!(text.contains("\"judgement\""), "{text}");
        assert_eq!(install.builds_run(), Vec::<String>::new());
    }
}

/// A command that asks no gate after all goes on where the newer build can't be had.
#[test]
fn a_person_s_link_needs_no_newer_tj() {
    let install = Install::new(1);
    let missing = Url::from_directory_path(install.path("missing")).unwrap();
    install.record(&format!("git+{missing}?branch=main#{BUILT}"));
    install.gates(NEW_GATE);
    let session = format!("claude:{}", super::THREAD);
    tj::sqlite::Store::open(&install.state())
        .unwrap()
        .register_in_host(
            tj::domain::session::Handle::parse(&session).unwrap(),
            install.folder.path(),
            None,
            chrono::Utc::now(),
        )
        .unwrap();

    let item = "https://github.com/paper/widget/issues/1";
    let output = install.run(
        &["sessions", "link", "--session", &session, "--item", item],
        &[],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("can't tell whether this build"));
}

/// A gate this build doesn't know is never skipped when a newer build can't be had.
#[test]
fn a_gate_whose_tj_can_not_be_had_refuses_the_tool() {
    let install = Install::new(1);
    let missing = Url::from_directory_path(install.path("missing")).unwrap();
    install.record(&format!("git+{missing}?branch=main#{BUILT}"));
    install.gates(NEW_GATE);
    let mut server =
        super::mcp::Server::start(&mut install.command(&["mcp", "--host", "codex"], &[]));

    let (failed, text) = server.call("create_item", &super::mcp::item(), None);

    assert!(failed, "{text}");
    assert!(text.contains("can't use the [gates]"), "{text}");
    assert!(text.contains("can't tell whether this build"), "{text}");
}

#[cfg(unix)]
#[test]
fn an_answer_that_opens_a_tab_is_taken_by_the_updated_build() {
    let answer = |place| {
        let judgement = "a3b8d1b6-0b3b-4b1a-9c1a-1a2b3c4d5e6f";
        let lane = ["--judgement", judgement, "--lane", "L1", "--reason", "Ours"];
        [&lane[..], &["--tab-title", "Verify", "--place", place]].concat()
    };
    for command in [
        &["lane"][..],
        &["item", "create", "--title", "Verify"],
        &[
            "sessions",
            "link",
            "--session",
            super::THREAD,
            "--item",
            "#1",
        ],
    ] {
        let install = Install::new(1);
        install.builds(0);
        let here = [command, &answer("here")].concat();
        install.run(&here, &[]);
        assert_eq!(install.builds_run(), Vec::<String>::new(), "{command:?}");
        let tab = [command, &answer("tab")].concat();
        let output = install.run(&tab, &[]);
        assert_eq!(install.started(), [tab.join(" ")], "{}", stderr(&output));
    }
}

#[cfg(unix)]
#[test]
fn a_build_behind_its_branch_updates_then_runs_the_command_again() {
    let install = Install::new(1);
    install.builds(0);
    let store = tj::sqlite::Store::open(&install.state()).unwrap();
    drop(store);
    let output = install.run(&REVIEW, &[]);

    let build = install.path("cache/tjentic/build");
    // A shell gives its folder without links, and macOS's temporary folder is behind one.
    let real = |folder: &std::path::Path| fs::canonicalize(folder).unwrap();
    let (first, head) = (BUILT, install.head());
    let cargo = format!(
        "install --locked --root {} --git {} --branch main tj",
        install.path("root").display(),
        install.url(),
    );
    assert_eq!(
        install.builds_run(),
        [
            format!("rustup toolchain install {TOOLCHAIN} --profile minimal"),
            format!("rustup run {TOOLCHAIN} cargo {cargo}"),
            format!(
                "{cargo}|{}|{}|{}|{head}",
                real(&build).display(),
                build.join("tmp").display(),
                build.join("target").display(),
            ),
        ],
        "{}",
        stderr(&output)
    );
    // rustup was asked only in TJ's cache folder, never the caller's, which may pin a toolchain
    // rustup would install, and with installs off.
    let cache = format!("{}|0", real(&install.path("cache/tjentic")).display());
    let probes = install.rustup_probes();
    assert_eq!(probes, vec![cache; probes.len().max(1)]);
    // The new build ran the command, in this process's place, with its arguments.
    assert_eq!(install.started(), [REVIEW.join(" ")]);
    assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(
        said.contains(&format!(
            "this build ({}) is behind main at {} ({}). Updating before tj review starts",
            &first[..7],
            install.url(),
            &head[..7]
        )),
        "{said}"
    );
    assert!(said.contains(&format!("updated to {}. Starting tj review.", &head[..7])));
    let copies: Vec<String> = fs::read_dir(install.state())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(&format!(".{}.bak", &first[..12])))
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
}

#[cfg(unix)]
#[test]
fn a_chat_in_an_app_reopens_through_an_update() {
    let install = Install::new(1);
    install.builds(0);
    let opened = install.path("opened");
    install.stand_in(
        "claude",
        &format!("cat >/dev/null; touch '{}'", opened.display()),
    );

    let output = install.resume_chat("hello");

    assert!(output.status.success() && opened.exists(), "{output:?}");
    assert!(
        stderr(&output).contains(&format!("updated to {}", &install.head()[..7])),
        "{output:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_chat_that_cant_read_tjs_answer_says_what_it_was_reading() {
    let handoff = format!("TJ handoff {}", super::THREAD);
    for (unreadable, text) in [("Prepare", "hello"), ("Handoff", &handoff)] {
        let install = Install::new(0);
        let program = install.program();
        let real = install.path("next");
        fs::create_dir(&real).unwrap();
        fs::rename(&program, real.join("tj")).unwrap();
        install.stand_in(
            "tj",
            &format!(
                "cat > '{0}/request'\n\
                 if grep -q '\"{unreadable}\"' '{0}/request'; then printf '\\n  1.101.0 unchanged\\n{{}}'; exit; fi\n\
                 exec '{0}/tj' \"$@\" < '{0}/request'",
                real.display()
            ),
        );
        fs::rename(install.path("bin/tj"), &program).unwrap();
        install.stand_in("claude", "cat >/dev/null");

        let output = install.resume_chat(text);

        let said = String::from_utf8_lossy(&output.stdout);
        let answer = format!("can't read the answer {} relay gave", program.display());
        assert!(
            said.contains(&answer) && said.contains("line 2 column 8"),
            "{unreadable}: {output:?}"
        );
    }
}

/// Cargo had replaced `tj` when the update stopped, so nothing but the next check can tell.
#[cfg(unix)]
#[test]
fn a_current_build_finishes_an_update_that_left_the_app_programs_behind() {
    let install = Install::new(0);
    install.builds(0);
    let beside = |name| install.program().with_file_name(name);
    fs::copy(env!("CARGO_BIN_EXE_tj-agent"), beside("tj-agent")).unwrap();

    install.run(&REVIEW, &[]);

    for name in ["tj-claude", "tj-codex"] {
        assert!(beside(name).is_file(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn a_current_build_goes_on_without_building() {
    let install = Install::new(0);
    install.builds(0);
    let output = install.run(&REVIEW, &[]);

    assert_eq!(install.builds_run(), Vec::<String>::new());
    assert_eq!(install.started(), Vec::<String>::new());
    // The review itself goes on, and fails here for want of a clone.
    assert!(
        !stderr(&output).contains("Nothing started"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn a_program_that_doesnt_name_the_recorded_commit_never_starts() {
    // As after an update the check rejected: the record names `main`, the program doesn't.
    let install = Install::new(1);
    install.builds(0);
    install.record(&format!(
        "git+{}?branch=main#{}",
        install.url(),
        install.head()
    ));
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    let said = stderr(&output);
    assert!(
        said.contains(&format!("doesn't name {} in its --version", install.head())),
        "{said}"
    );
    // Without --force, Cargo would see nothing new to install.
    assert!(
        said.contains(&format!(
            "Install it again over this one with: rustup run {TOOLCHAIN} cargo install --locked \
             --root {} --git {} --branch main tj --force",
            install.path("root").display(),
            install.url()
        )),
        "{said}"
    );
    assert_eq!(install.builds_run(), Vec::<String>::new());
}

#[test]
fn an_unreachable_source_refuses_and_starts_nothing() {
    let install = Install::new(1);
    #[cfg(unix)]
    install.builds(0);
    let missing = Url::from_directory_path(install.path("missing")).unwrap();
    install.record(&format!("git+{missing}?branch=main#{BUILT}"));
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    let said = stderr(&output);
    assert!(
        said.starts_with(&format!(
            "tj: can't tell whether this build ({}) is current: git ls-remote",
            &BUILT[..7]
        )),
        "{said}"
    );
    assert!(said.contains("Check the network"), "{said}");
    assert!(
        said.ends_with("claude and codex still run on their own.\n"),
        "{said}"
    );
    assert_eq!(install.builds_run(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_source_url_holding_a_credential_is_refused_and_reaches_neither_git_nor_cargo() {
    let install = Install::new(1);
    install.builds(0);
    let log = install.path("git.log");
    install.stand_in(
        "git",
        &format!("echo \"$*\" >> '{}'; exit 1", log.display()),
    );
    let credential = "the source's URL holds a credential\nNothing started. Install tj again \
                      from the URL without the credential";
    // A lock that can't be taken doesn't hide a refusal it can't change.
    fs::create_dir(install.path("root/.tj-update.lock")).unwrap();
    for (url, refusal) in [
        ("https://me:s3cret@git.example/tj.git", credential),
        ("https://s3cret@git.example/tj.git", credential),
        ("ssh://me:s3cret@git.example/tj.git", credential),
        ("ssh+git://me:s3cret@git.example/tj.git", credential),
        (
            "https://me:s3cret@git.example:port/tj.git",
            "text that may hold a credential, which isn't a URL",
        ),
    ] {
        install.record(&format!("git+{url}?branch=main#{BUILT}"));
        let output = install.run(&REVIEW, &[]);

        let said = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{said}");
        assert!(said.contains(refusal), "{said}");
        assert!(!said.contains("s3cret"), "{said}");
    }
    let git = fs::read_to_string(&log).unwrap_or_default();
    assert!(!git.contains("git.example"), "{git}");
    assert_eq!(install.builds_run(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_source_url_holding_a_credential_tells_an_agent_only_to_report_it() {
    let install = Install::new(1);
    install.record(&format!(
        "git+https://me:s3cret@git.example/tj.git?branch=main#{BUILT}"
    ));
    let output = install.run(&REVIEW, &[("CLAUDECODE", "1")]);

    let said = stderr(&output);
    assert!(
        said.ends_with(
            "the source's URL holds a credential\nNothing started. Report this to the user. \
             Don't start claude or codex directly or reinstall tj to get round it.\n"
        ),
        "{said}"
    );
    assert!(!said.contains("Install tj again"), "{said}");
}

#[cfg(unix)]
#[test]
fn a_failed_git_command_is_shown_without_a_credential_git_added() {
    let install = Install::new(1);
    install.record(&format!(
        "git+ssh://me@git.example/tj.git?branch=main#{BUILT}"
    ));
    // As Git repeats an address the user's own settings rewrote.
    install.stand_in(
        "ssh",
        "echo \"could not read Password for 'https://s3cret@git.example'\" >&2\n\
         echo 'Their offer: umac-64@openssh.com' >&2; exit 255",
    );
    let output = install.run(&REVIEW, &[("GIT_SSH_COMMAND", "ssh")]);

    let said = stderr(&output);
    assert!(!said.contains("s3cret"), "{said}");
    for expected in [
        "git ls-remote -- ssh://me@git.example/tj.git refs/heads/main",
        "could not read Password for 'https://git.example'",
        "Their offer: umac-64@openssh.com",
    ] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[cfg(unix)]
#[test]
fn a_failed_build_refuses_naming_the_pinned_install() {
    let install = Install::new(1);
    install.builds(0);
    install.stand_in("cargo", "exit 101");
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    let said = stderr(&output);
    let (first, head) = (BUILT, install.head());
    assert!(
        said.contains(&format!(
            "tj: the update from {} to {} failed, and {} is still installed: cargo exited with exit status: 101",
            &first[..7],
            &head[..7],
            &first[..7]
        )),
        "{said}"
    );
    assert!(said.contains(&format!(
        "keep this build with: rustup run {TOOLCHAIN} cargo install --locked --root {} --git {} --rev {first} tj",
        install.path("root").display(),
        install.url()
    )));
    assert_eq!(install.started(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_build_that_installs_nothing_new_refuses() {
    let install = Install::new(1);
    install.builds(0);
    install.stand_in("cargo", "exit 0");
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cargo finished, but tj is still at"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn a_new_build_that_cannot_run_is_refused_with_the_cause() {
    let install = Install::new(1);
    install.builds(0);
    let program = install.program();
    let program = program.display();
    let record = install.path("root/.crates2.json");
    let record = record.display();
    install.stand_in(
        "cargo",
        &format!(
            "printf '#!/missing/interpreter\\n' > '{program}.new'\n\
             chmod +x '{program}.new' && mv '{program}.new' '{program}'\n\
             sed 's/{BUILT}/{}/' '{record}' > '{record}.new' && mv '{record}.new' '{record}'",
            install.head()
        ),
    );
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    let said = stderr(&output);
    assert!(
        said.contains(&format!(
            "can't ask {program} for its --version: it couldn't be run: "
        )),
        "{said}"
    );
    assert!(
        said.contains("Install it again over this one with: "),
        "{said}"
    );
}

#[cfg(unix)]
#[test]
fn a_refusal_in_a_session_tells_the_agent_to_report_it() {
    let install = Install::new(1);
    install.builds(0);
    install.stand_in("cargo", "exit 101");
    let output = install.run(&REVIEW, &[("CLAUDECODE", "1")]);

    let said = stderr(&output);
    assert!(said.ends_with("Report this to the user. Don't start claude or codex directly or reinstall tj to get round it.\n"), "{said}");
    assert!(!said.contains("keep this build"), "{said}");
    assert!(!said.contains("still run on their own"), "{said}");
}

#[cfg(unix)]
#[test]
fn a_copy_that_fails_stops_the_update() {
    use std::os::unix::fs::PermissionsExt;

    let install = Install::new(1);
    install.builds(0);
    drop(tj::sqlite::Store::open(&install.state()).unwrap());
    fs::set_permissions(install.state(), fs::Permissions::from_mode(0o500)).unwrap();
    let output = install.run(&REVIEW, &[]);
    fs::set_permissions(install.state(), fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("can't copy TJ's store before updating"),
        "{}",
        stderr(&output)
    );
    assert_eq!(install.builds_run(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn two_at_once_build_once() {
    use std::process::Stdio;

    let install = Install::new(1);
    install.builds(2);
    let first = install
        .command(&REVIEW, &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A second state folder: the lock belongs to the install, not the state.
    let second = install
        .command(
            &REVIEW,
            &[("XDG_STATE_HOME", install.path("other").to_str().unwrap())],
        )
        .output()
        .unwrap();
    let first = first.wait_with_output().unwrap();

    let cargo: Vec<String> = install
        .builds_run()
        .into_iter()
        .filter(|line| !line.starts_with("rustup "))
        .collect();
    assert_eq!(cargo.len(), 1, "{cargo:?}");
    assert_eq!(install.started().len(), 2);
    for output in [first, second] {
        assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn another_session_s_agent_can_t_end_an_update_and_is_told_whose_it_is() {
    use std::process::Stdio;

    use tj::{domain::session::Handle, sqlite::Store};

    use super::claude::eventually;

    const OWN: &str = "019a0000-0000-7000-8000-00000000000a";
    const OTHER: &str = "019a0000-0000-7000-8000-00000000000b";

    let install = Install::new(1);
    install.builds(3);
    let marks = |id| [("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", id)];
    let update = install
        .command(&REVIEW, &marks(OWN))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    eventually("the build never started", || {
        install
            .builds_run()
            .iter()
            .any(|line| !line.starts_with("rustup "))
    });

    // In the background of a shell that has gone, so what runs this test isn't above both.
    let asked = Command::new("sh")
        .args(["-c", "(sleep 0.3; kill \"$0\"; sleep 0.5) & exit 0"])
        .arg(update.id().to_string())
        .envs(marks(OTHER))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(asked.success());

    let output = update.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
    let other = Handle::parse(&format!("claude:{OTHER}")).unwrap();
    let told = Store::open(&install.state())
        .unwrap()
        .pending_messages(other)
        .unwrap();
    let [message] = told.as_slice() else {
        panic!("{told:?}");
    };
    let text = message.body().as_str();
    assert!(text.contains(&format!("claude:{OWN}")), "{text}");
}

#[test]
fn builds_that_follow_no_branch_start_with_a_notice() {
    let install = Install::new(1);
    // Neither `git` nor `cargo` gets these installs' URLs, so one holding a credential starts too.
    install.record(&format!(
        "git+https://me:s3cret@git.example/tj.git?rev={}#{BUILT}",
        &BUILT[..7]
    ));
    let pinned = stderr(&install.run(&REVIEW, &[]));
    install.record("registry+https://me:s3cret@git.example/index");
    let registry = stderr(&install.run(&REVIEW, &[]));
    install.record("path+file:///home/me/tjentic");
    let folder = stderr(&install.run(&REVIEW, &[]));
    fs::remove_file(install.path("root/.crates2.json")).unwrap();
    let unrecorded = stderr(&install.run(&REVIEW, &[]));

    assert!(
        pinned.starts_with(&format!(
            "tj: this build is pinned to {}, so it isn't updated.",
            &BUILT[..7]
        )),
        "{pinned}"
    );
    assert!(
        folder.starts_with(
            "tj: this build was installed from file:///home/me/tjentic, so it isn't kept up to date."
        ),
        "{folder}"
    );
    assert!(
        registry.starts_with("tj: this build was installed from https://git.example/index,"),
        "{registry}"
    );
    assert!(!unrecorded.starts_with("tj: this build"), "{unrecorded}");
    for said in [pinned, registry, folder, unrecorded] {
        assert!(!said.contains("Nothing started"), "{said}");
        assert!(!said.contains("s3cret"), "{said}");
    }
}

#[test]
fn commands_that_start_no_session_never_check() {
    let install = Install::new(1);
    let missing = Url::from_directory_path(install.path("missing")).unwrap();
    install.record(&format!("git+{missing}?branch=main#{BUILT}"));
    let output = install.run(&["lanes"], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
}

#[cfg(windows)]
#[test]
fn windows_refuses_a_build_that_is_behind_with_the_command() {
    let install = Install::new(1);
    let output = install.run(&REVIEW, &[]);

    assert_eq!(output.status.code(), Some(2));
    let said = stderr(&output);
    assert!(
        said.contains("and Windows can't replace tj while it runs. Close every tj, including chats in apps, then run "),
        "{said}"
    );
    // The toolchain the source pins, when rustup is there to provide it.
    let rustup = Command::new("rustup").arg("--version").output().is_ok();
    assert_eq!(
        said.contains(&format!(
            "then run rustup run {TOOLCHAIN} cargo install --locked --root "
        )),
        rustup,
        "{said}"
    );
    assert!(said.contains("--branch main tj"), "{said}");
    assert!(said.contains("and then tj agents"), "{said}");
}

#[test]
fn version_names_the_commit_built_from() {
    let folder = tempfile::tempdir().unwrap();
    let output = super::tj(folder.path()).arg("--version").output().unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    let commit = Command::new("git")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let commit = String::from_utf8(commit.stdout).unwrap();
    assert_eq!(printed, format!("tj 0.1.0 {}\n", commit.trim()));
}
