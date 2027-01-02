//! `tj mcp`, TJ's tools served over MCP to each client's session, driven through its standard
//! input and output as the clients drive it.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::{ISSUE, THREAD};

/// The markers Claude Code gives the servers it starts.
const CLAUDE: &[(&str, &str)] = &[("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", THREAD)];

/// How long a test waits for one reply.
const REPLY: Duration = Duration::from_mins(1);

/// A running `tj mcp`, past MCP's handshake.
pub(super) struct Server {
    /// Its process, where the test started it.
    child: Option<Child>,
    input: Box<dyn Write>,
    replies: mpsc::Receiver<Value>,
    next: u64,
}

impl Server {
    /// Start `command` as a client starts its server, and initialize the session.
    pub(super) fn start(command: &mut Command) -> Self {
        // Its errors go to the test's own output, so a full pipe never stops it.
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let mut server = Self::over(input, output);
        server.child = Some(child);
        server
    }

    /// The one that reads `input` and writes `output`, whoever started it.
    pub(super) fn over(input: impl Write + 'static, output: impl Read + Send + 'static) -> Self {
        let (sender, replies) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if sender.send(serde_json::from_str(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            child: None,
            input: Box::new(input),
            replies,
            next: 0,
        };
        let initialized = server.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"},
            }),
        );
        assert_eq!(
            initialized["result"]["serverInfo"]["name"], "tj",
            "{initialized}"
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        server
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }

    /// Send a request, and its ID.
    fn send_request(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    /// The reply to a request.
    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.send_request(method, params);
        loop {
            let reply = self.replies.recv_timeout(REPLY).expect("a reply in time");
            if reply["id"] == id {
                return reply;
            }
        }
    }

    /// Call `tool`: whether it failed, and its text.
    pub(super) fn call(
        &mut self,
        tool: &str,
        arguments: &Value,
        meta: Option<Value>,
    ) -> (bool, String) {
        let mut params = json!({"name": tool, "arguments": arguments});
        if let Some(meta) = meta {
            params["_meta"] = meta;
        }
        let reply = self.request("tools/call", &params);
        let result = &reply["result"];
        assert!(result.is_object(), "{reply}");
        (
            result["isError"] == true,
            result["content"][0]["text"].as_str().unwrap().to_owned(),
        )
    }
}

/// How a client leaves a call without waiting for its answer, for a server the test started.
#[cfg(unix)]
impl Server {
    /// Call `tool` without waiting for its answer: the call's ID.
    pub(super) fn begin(&mut self, tool: &str, arguments: &Value) -> u64 {
        self.send_request("tools/call", &json!({"name": tool, "arguments": arguments}))
    }

    /// Cancel the call `id`.
    pub(super) fn cancel(&mut self, id: u64) {
        let params = json!({"requestId": id});
        self.send(
            &json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": params}),
        );
    }

    /// Close its input, as a session that ends does.
    pub(super) fn close(&mut self) {
        self.input = Box::new(std::io::sink());
    }

    /// Whether it still runs.
    pub(super) fn is_running(&mut self) -> bool {
        self.child.as_mut().unwrap().try_wait().unwrap().is_none()
    }

    /// Whether a program answers a call for it.
    pub(super) fn is_answering(&self) -> bool {
        let pid = self.child.as_ref().unwrap().id().to_string();
        let children = Command::new("pgrep").args(["-P", &pid]).status();
        children.unwrap().success()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// `tj mcp` with `arguments`, from `directory`, on scratch folders under `root`.
pub(super) fn mcp(root: &Path, directory: &Path, arguments: &[&str]) -> Command {
    let mut command = super::tj(root);
    command
        .arg("mcp")
        .args(arguments)
        .current_dir(directory)
        .stderr(Stdio::piped());
    command
}

/// `create_item`'s arguments with every field.
pub(super) fn item() -> Value {
    json!({
        "title": "Fix the login",
        "type": "Bug",
        "priority": "P2",
        "affects": ["review"],
        "needs": ["none"],
        "problem": "Steps: sign in",
        "done_when": ["It signs in"],
        "owner": "none",
    })
}

/// [`item`] with `value` as its `key`.
fn item_with(key: &str, value: Value) -> Value {
    let mut arguments = item();
    arguments[key] = value;
    arguments
}

/// A Git repository with one commit, and its head.
fn repository(path: &Path) -> String {
    std::fs::create_dir_all(path).unwrap();
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(arguments)
            .current_dir(path)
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
    git(&["rev-parse", "HEAD"]).trim().to_owned()
}

/// The `PATH` with a `gh` first that answers any issue's closing links with one open pull request
/// at `head`.
#[cfg(unix)]
fn forge(root: &Path, head: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let fixtures = root.join("bin");
    std::fs::create_dir_all(&fixtures).unwrap();
    let links = json!({"totalCount": 1, "nodes": [
        {"url": super::PR, "headRefOid": head, "state": "OPEN", "mergeCommit": null}
    ]});
    let forge =
        json!({"data": {"repository": {"issue": {"closedByPullRequestsReferences": links}}}});
    std::fs::write(fixtures.join("forge.json"), forge.to_string()).unwrap();
    let gh = fixtures.join("gh");
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\ncat '{}'\n",
            fixtures.join("forge.json").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:{}", fixtures.display(), std::env::var("PATH").unwrap())
}

#[test]
fn both_clients_are_offered_the_same_tools() {
    let root = TempDir::new().unwrap();
    for (arguments, markers) in [(&[][..], CLAUDE), (&["--host", "codex"][..], &[][..])] {
        let mut server =
            Server::start(mcp(root.path(), root.path(), arguments).envs(markers.iter().copied()));

        let listed = server.request("tools/list", &json!({}));

        let tools = listed["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "lane",
                "wait",
                "stop",
                "watch_pull_request",
                "create_item",
                "write_note",
                "usage"
            ],
            "{arguments:?}"
        );
        for agents in [&tools[1], &tools[2]] {
            assert_eq!(agents["inputSchema"]["required"], json!(["agent"]));
        }
        assert_eq!(tools[3]["inputSchema"]["required"], json!(["issue"]));
        assert_eq!(
            tools[4]["inputSchema"]["required"],
            json!([
                "title",
                "type",
                "priority",
                "affects",
                "needs",
                "problem",
                "done_when"
            ])
        );
        for tool in tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        // With no parts to list, each list of parts is free text, `needs` as well as `affects`.
        let properties = &tools[4]["inputSchema"]["properties"];
        for list in ["affects", "needs"] {
            assert_eq!(
                properties[list]["items"],
                json!({"type": "string"}),
                "{list}"
            );
        }
    }
}

#[test]
fn a_server_that_cant_tell_its_client_fails_before_serving() {
    let root = TempDir::new().unwrap();

    let output = mcp(root.path(), root.path(), &[])
        .stdin(Stdio::null())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("no client's session runs tj, so pass --host"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_item_needs_no_session_but_a_wait_does_and_each_tool_says_why() {
    let root = TempDir::new().unwrap();
    let project = root.path().join("project");
    repository(&project);
    for (arguments, markers) in [
        (&[][..], &[("CLAUDECODE", "1")][..]),
        (&["--host", "codex"][..], &[][..]),
    ] {
        let mut server =
            Server::start(mcp(root.path(), &project, arguments).envs(markers.iter().copied()));
        if arguments.is_empty() {
            // A Claude server Claude gave no conversation can't tell whose wait it is.
            let (failed, text) = server.call("watch_pull_request", &json!({"issue": ISSUE}), None);
            assert!(failed, "{text}");
            assert!(text.contains("no conversation ID"), "{text}");
        }

        let (failed, text) = server.call("create_item", &item(), None);

        assert!(failed, "{text}");
        assert!(text.contains("this project selects no tracker"), "{text}");
        let (failed, text) = server.call("create_item", &item_with("session", json!("me")), None);
        assert!(failed, "{text}");
        assert!(text.contains("unknown field `session`"), "{text}");
    }
}

#[test]
fn an_items_description_fields_and_parent_reach_its_tracker() {
    let root = TempDir::new().unwrap();
    let project = root.path().join("project");
    repository(&project);
    std::fs::create_dir(project.join(".tjentic")).unwrap();
    std::fs::write(
        project.join(".tjentic/tracker.toml"),
        "[trackers.issues]\nprovider = \"github\"\nrepository = \"paper/widget\"\ncreate = \"allow\"\n",
    )
    .unwrap();
    // The parts are read from the main branch.
    std::fs::write(
        project.join(".tjentic/config.toml"),
        "parts = [\"review\", \"ci\"]\n",
    )
    .unwrap();
    for arguments in [
        &["add", ".tjentic"][..],
        &["commit", "-q", "-m", "settings"][..],
    ] {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(arguments)
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(status.success(), "{arguments:?}");
    }
    // A server reused by an app must not freeze this project's enums
    // into the schema for future projects.
    {
        let mut server = Server::start(&mut mcp(
            root.path(),
            &project,
            &["--app", "--host", "codex"],
        ));
        let listed = server.request("tools/list", &json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        let names: Vec<_> = tools.iter().map(|tool| &tool["name"]).collect();
        assert_eq!(
            names,
            [
                "lane",
                "wait",
                "stop",
                "watch_pull_request",
                "create_item",
                "write_note",
                "usage"
            ]
        );
        let properties = &tools[4]["inputSchema"]["properties"];
        assert_eq!(properties["differs"]["type"], "object");
        for field in ["affects", "needs"] {
            assert_eq!(properties[field]["items"], json!({"type":"string"}));
        }
    }
    // The GitHub CLI stand-in, holding issue 7 to be the parent.
    let fixtures = root.path().join("bin");
    std::fs::create_dir_all(fixtures.join("issues")).unwrap();
    super::stand_in(
        "gh",
        &fixtures.join(format!("gh{}", std::env::consts::EXE_SUFFIX)),
    );
    std::fs::write(
        fixtures.join("issues/7.json"),
        r#"{"number":7,"id":1007,"html_url":"https://github.com/paper/widget/issues/7","title":"Parent","body":null,"created_at":"2026-11-27T12:00:00Z"}"#,
    )
    .unwrap();
    let mut path = vec![fixtures.clone()];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut server = Server::start(
        mcp(root.path(), &project, &["--host", "codex"])
            .env("PATH", std::env::join_paths(path).unwrap()),
    );

    let listed = server.request("tools/list", &json!({}));
    let properties = &listed["result"]["tools"][4]["inputSchema"]["properties"];
    assert_eq!(
        properties["affects"]["items"]["enum"],
        json!(["ci", "review"])
    );
    assert_eq!(
        properties["needs"]["items"]["enum"],
        json!(["ci", "review", "none"])
    );
    let mut unaffected = item();
    unaffected.as_object_mut().unwrap().remove("affects");
    let (failed, text) = server.call("create_item", &unaffected, None);
    assert!(failed, "{text}");
    assert!(text.contains("`affects`"), "{text}");
    let (failed, text) = server.call("create_item", &item_with("affects", json!(["pins"])), None);
    assert!(failed, "{text}");
    assert!(
        text.contains("`pins` is not one of this repository's parts: ci, review"),
        "{text}"
    );
    // GitHub declares no fields, so a field that reaches the request is refused by name.
    let (failed, text) = server.call(
        "create_item",
        &item_with("fields", json!({"area": "web"})),
        None,
    );
    assert!(failed, "{text}");
    assert!(text.contains("GitHub declares no field area"), "{text}");
    let (failed, text) = server.call("create_item", &item_with("parent", json!("#7")), None);

    assert!(!failed, "{text}");
    let record: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(record["parent"], "github:github.com/paper/widget:7");
    let issue: Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures.join("issues/8.json")).unwrap())
            .unwrap();
    assert_eq!(
        issue["body"],
        "## Problem\n\nSteps: sign in\n\n## Done when\n\n- It signs in\n"
    );
    assert_eq!(issue["type"]["name"], "Bug");
    assert_eq!(
        std::fs::read_to_string(fixtures.join("subs-7")).unwrap(),
        "1008\n"
    );
    // `self` is the thread Codex says calls, and there is none without it.
    let own = item_with("owner", json!("self"));
    let (failed, text) = server.call("create_item", &own, None);
    assert!(failed, "{text}");
    assert!(text.contains("`owner` can't be `self`"), "{text}");
    let (failed, text) = server.call("create_item", &own, Some(json!({"threadId": THREAD})));
    assert!(!failed, "{text}");
    let asked: Value = serde_json::from_str(&text).unwrap();
    assert!(asked["judgement"].is_string(), "{asked}");
    assert!(
        asked["next"]
            .as_str()
            .unwrap()
            .contains("Nothing was created"),
        "{asked}"
    );
    let early = item_with("judgement", asked["judgement"].clone());
    let (failed, text) = server.call("create_item", &early, None);
    assert!(failed, "{text}");
    assert!(
        text.contains("only an item this session would own"),
        "{text}"
    );
    let mut unnamed = item();
    unnamed.as_object_mut().unwrap().remove("owner");
    let (failed, text) = server.call("create_item", &unnamed, None);
    assert!(failed, "{text}");
    assert!(text.contains("nothing was created"), "{text}");
}

/// A note's file and line are written only when what replaces it is open, whichever client asks,
/// in a repository that selects no plugin and no tracker.
#[test]
fn a_note_is_saved_only_with_an_open_replacement() {
    let root = TempDir::new().unwrap();
    let project = root.path().join("project");
    repository(&project);
    let fixtures = root.path().join("bin");
    std::fs::create_dir_all(fixtures.join("issues")).unwrap();
    super::stand_in(
        "gh",
        &fixtures.join(format!("gh{}", std::env::consts::EXE_SUFFIX)),
    );
    for (number, issue) in [
        (1, r#"{"state":"open"}"#),
        (2, r#"{"state":"closed","state_reason":"completed"}"#),
        (3, r#"{"state":"closed","state_reason":"not_planned"}"#),
    ] {
        std::fs::write(fixtures.join(format!("issues/{number}.json")), issue).unwrap();
    }
    let mut path = vec![fixtures.clone()];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path).unwrap();
    let notes = project.join(".git/tjentic/memory/notes");
    let note = |name: &str, replaced_by: Option<&str>| {
        let mut note = json!({
            "name": name,
            "type": "feedback",
            "description": "Use tabs",
            "text": "Indent with tabs.",
        });
        if let Some(url) = replaced_by {
            note["replaced_by"] = json!(url);
        }
        note
    };
    let clients = [
        ("claude", &[][..], CLAUDE),
        ("codex", &["--host", "codex"][..], &[][..]),
    ];
    // Where you haven't trusted the folder, nothing there is made or written.
    let tabs = note("tabs", Some("https://github.com/other/place/issues/1"));
    for (_, arguments, markers) in clients {
        let mut server = Server::start(
            mcp(root.path(), &project, arguments)
                .envs(markers.iter().copied())
                .env("PATH", &path),
        );
        let (failed, text) = server.call("write_note", &tabs, None);
        assert!(failed, "{text}");
        let folder = dunce::canonicalize(&project).unwrap();
        let named = format!("you haven't trusted {},", folder.display());
        assert!(text.contains(&named), "{text}");
        assert!(text.contains("run in a terminal: tj trust "), "{text}");
        assert!(!project.join(".git/tjentic").exists());
    }
    super::trust_every_project(&super::state(root.path()));

    for (client, arguments, markers) in clients {
        let mut server = Server::start(
            mcp(root.path(), &project, arguments)
                .envs(markers.iter().copied())
                .env("PATH", &path),
        );
        for (replaced_by, why) in [
            (None, "missing field `replaced_by`"),
            (Some("the naming skill"), "is not the URL"),
            (
                Some("https://github.com/other/place/issues/2"),
                "already shipped",
            ),
            (
                Some("https://github.com/other/place/issues/3"),
                "closed without shipping",
            ),
            (
                Some("https://github.com/other/place/issues/4"),
                "can't read it",
            ),
        ] {
            let (failed, text) = server.call("write_note", &note(client, replaced_by), None);

            assert!(failed, "{replaced_by:?}: {text}");
            assert!(text.contains(why), "{replaced_by:?}: {text}");
            assert!(!notes.join(format!("{client}.md")).exists());
        }

        let open = Some("https://github.com/other/place/issues/1");
        let (failed, text) = server.call("write_note", &note(client, open), None);

        assert!(!failed, "{text}");
        let saved = std::fs::read_to_string(notes.join(format!("{client}.md"))).unwrap();
        assert!(
            saved.contains("  replaced_by: https://github.com/other/place/issues/1\n")
                && saved.ends_with("Indent with tabs.\n"),
            "{saved}"
        );
        let index = std::fs::read_to_string(notes.join("MEMORY.md")).unwrap();
        assert!(
            index.contains(&format!("- [{client}]({client}.md) — Use tabs\n")),
            "{index}"
        );
    }

    // GitHub can't be asked: the note is kept, and the answer says it is unchecked.
    std::fs::write(fixtures.join("signed-out"), "").unwrap();
    let mut server =
        Server::start(mcp(root.path(), &project, &["--host", "codex"]).env("PATH", &path));
    let (failed, text) = server.call(
        "write_note",
        &note("later", Some("https://github.com/other/place/issues/9")),
        None,
    );
    assert!(!failed, "{text}");
    assert!(text.contains("couldn't check"), "{text}");
    assert!(notes.join("later.md").exists());
}

#[test]
fn a_codex_wait_needs_the_calling_thread_and_records_nothing_without_it() {
    let root = TempDir::new().unwrap();
    let mut server = Server::start(&mut mcp(root.path(), root.path(), &["--host", "codex"]));

    let (failed, text) = server.call("watch_pull_request", &json!({"issue": ISSUE}), None);

    assert!(failed, "{text}");
    assert_eq!(text, "Codex did not supply the calling thread ID");
    assert!(!super::store_file(&super::state(root.path())).exists());
}

#[test]
fn an_unknown_tool_is_refused() {
    let root = TempDir::new().unwrap();
    let mut server = Server::start(mcp(root.path(), root.path(), &[]).envs(CLAUDE.iter().copied()));

    let reply = server.request("tools/call", &json!({"name": "register", "arguments": {}}));

    assert_eq!(reply["error"]["code"], -32602, "{reply}");
}

/// A wait is registered for the session its client names, Codex in each call's `_meta` and
/// Claude in the server's environment, and never for one a model names. Codex passes its
/// servers only the variables it is told to: the Codex server here gets only those.
#[cfg(unix)]
#[test]
fn a_wait_is_for_the_calling_session_and_never_one_the_arguments_name() {
    use std::os::unix::fs::PermissionsExt;
    use tj::folders::Folders;

    let root = TempDir::new().unwrap();
    let _reaper = super::Reaper(root.path());
    let project = root.path().join("project");
    let path = forge(root.path(), &repository(&project));
    let run = root.path().join("run");
    std::fs::create_dir(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
    let waits = || -> Vec<(String, String, String)> {
        use diesel::{RunQueryDsl, dsl, sql_types::Text};
        dsl::sql::<(Text, Text, Text)>("SELECT item, host, thread FROM pr_waits ORDER BY item")
            .load(&mut super::sql(&super::state(root.path())))
            .unwrap()
    };

    let mut codex = mcp(root.path(), &project, &["--host", "codex"]);
    codex.env_clear();
    super::scratch(&mut codex, root.path())
        .env("PATH", &path)
        .env("XDG_RUNTIME_DIR", &run);
    for (name, value) in codex.get_envs() {
        let name = name.to_str().unwrap();
        assert!(
            value.is_none()
                || Folders::VARIABLES.contains(&name)
                || ["PATH", "XDG_RUNTIME_DIR", "SSH_CONNECTION", "TMUX_TMPDIR"].contains(&name),
            "{name}"
        );
    }
    let mut codex = Server::start(&mut codex);
    let (failed, text) = codex.call(
        "watch_pull_request",
        &json!({"issue": ISSUE, "item": "gadget", "thread": super::NEXT}),
        Some(json!({"threadId": THREAD})),
    );
    assert!(failed, "{text}");
    assert!(text.contains("unknown field `thread`"), "{text}");
    let (failed, text) = codex.call(
        "watch_pull_request",
        &json!({"issue": ISSUE, "item": "gadget"}),
        Some(json!({"threadId": THREAD})),
    );
    assert!(!failed, "{text}");
    assert!(text.contains("Registered gadget"), "{text}");

    let mut claude = Server::start(
        mcp(root.path(), &project, &[])
            .envs(CLAUDE.iter().copied())
            .env("PATH", &path)
            .env("XDG_RUNTIME_DIR", &run),
    );
    // Claude names its session in the environment; a `_meta` thread is Codex's, and ignored.
    // With no item, the wait is for the issue itself.
    let (failed, text) = claude.call(
        "watch_pull_request",
        &json!({"issue": ISSUE}),
        Some(json!({"threadId": super::NEXT})),
    );
    assert!(!failed, "{text}");
    assert!(text.contains(&format!("Registered {ISSUE}")), "{text}");
    assert!(
        text.contains(&format!("watch --host claude --thread {THREAD}")),
        "{text}"
    );

    let hosts: Vec<(String, String)> = waits()
        .into_iter()
        .map(|(_, host, thread)| (host, thread))
        .collect();
    assert_eq!(
        hosts
            .iter()
            .filter(|(host, thread)| host == "codex" && thread == THREAD)
            .count(),
        1,
        "{hosts:?}"
    );
    assert_eq!(
        hosts
            .iter()
            .filter(|(host, thread)| host == "claude" && thread == THREAD)
            .count(),
        1,
        "{hosts:?}"
    );
    assert_eq!(hosts.len(), 2, "{hosts:?}");
}

/// The gate is the one on the main branch: an edited copy of the settings doesn't loosen it.
#[cfg(unix)]
#[test]
fn a_session_can_not_wait_for_an_issue_another_open_session_owns() {
    use tj::domain::{
        client::Client,
        session::{Handle, Role},
        tracker::Reference,
    };
    use tj::sqlite::Store;

    let root = TempDir::new().unwrap();
    let _reaper = super::Reaper(root.path());
    let project = root.path().join("project");
    repository(&project);
    let settings = project.join(".tjentic/config.toml");
    std::fs::create_dir(project.join(".tjentic")).unwrap();
    std::fs::write(&settings, "[gates.items.ownership]\nmode = \"refuse\"\n").unwrap();
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(arguments)
            .current_dir(&project)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "Set the gate"]);
    std::fs::write(&settings, "[gates.items.ownership]\nmode = \"off\"\n").unwrap();
    let path = forge(root.path(), git(&["rev-parse", "HEAD"]).trim());
    let state = super::state(root.path());
    let owner = super::owners::running(&state, Client::Claude, super::NEXT, &project, "Keys");
    let item = Reference::parse(ISSUE, None).unwrap();
    let mut store = Store::open(&state).unwrap();
    super::link(&mut store, owner, item.clone(), Role::owner());
    let mut claude = Server::start(
        mcp(root.path(), &project, &[])
            .envs(CLAUDE.iter().copied())
            .env("PATH", &path),
    );

    let (failed, text) = claude.call("watch_pull_request", &json!({"issue": ISSUE}), None);

    assert!(failed, "{text}");
    assert!(text.contains(super::NEXT), "{text}");
    assert_eq!(store.item_owner(&item).unwrap(), Some(owner));
    assert!(store.waits().unwrap().is_empty());

    std::fs::write(&settings, "[gates.items.ownership]\nmode = \"warn\"\n").unwrap();
    git(&["commit", "-q", "-a", "-m", "Only warn"]);
    forge(root.path(), git(&["rev-parse", "HEAD"]).trim());
    let (failed, text) = claude.call("watch_pull_request", &json!({"issue": ISSUE}), None);

    assert!(!failed, "{text}");
    assert!(text.contains("has taken the issue"), "{text}");
    assert!(text.contains(super::NEXT), "{text}");
    let caller = Handle::new(Client::Claude, THREAD.parse().unwrap());
    assert_eq!(store.item_owner(&item).unwrap(), Some(caller));
}
