//! Simulates T3 Code's tool servers to exercise handoffs and concurrent thread changes through
//! the pinned Codex client.

mod claude;
mod lanes;

use super::{App, Model, Profile, install, launch, plugins, project, settings};
use newtype_uuid::GenericUuid as _;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::net::UnixStream,
    process::Command,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use tj::{
    domain::{
        client::Client,
        session::{Handle, Role, State},
        tracker::Reference,
    },
    ipc::runtime::Runtime,
    sqlite::Store,
};

fn tools() -> Value {
    let names = [
        "delegate_task",
        "create_threads",
        "t3_thread_launch",
        "t3_thread_configure",
        "t3_thread_transfer",
        "schedule_task",
    ];
    json!({"tools":names.map(|name| json!({"name":name,"inputSchema":{"type":"object","properties":{}},"description":name}))})
}

/// The first copy it makes can't be used: `refusals` counts how often it still says so, twice from
/// when it makes that one.
fn reply(
    mut stream: TcpStream,
    calls: &Sender<Value>,
    release: Option<&Receiver<()>>,
    refusals: &mut Option<usize>,
) {
    let mut input = BufReader::new(&stream);
    let mut length = 0;
    let mut authenticated = false;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).unwrap_or_default() == 0 {
            return;
        }
        let header = line.trim().to_ascii_lowercase();
        if header.is_empty() {
            break;
        }
        if let Some(size) = header.strip_prefix("content-length: ") {
            length = size.parse().unwrap();
        }
        if header == "authorization: bearer fixture" {
            authenticated = true;
        }
    }
    assert!(authenticated);
    // Claude also asks for a stream of server messages, which this server doesn't offer.
    if length == 0 {
        let _ = write!(
            stream,
            "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes).unwrap();
    let msg: Value = serde_json::from_slice(&bytes).unwrap();
    if msg.get("id").is_none() {
        let _ = write!(
            stream,
            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    }
    let result = match msg["method"].as_str().unwrap() {
        "initialize" => {
            json!({"protocolVersion":msg["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}})
        }
        "tools/list" => tools(),
        "tools/call"
            if msg["params"]["name"] == "t3_thread_configure"
                && msg["params"]["arguments"]["threadId"] == "copy"
                && refusals.is_some_and(|left| left > 0) =>
        {
            *refusals = refusals.map(|left| left - 1);
            json!({"content":[{"type":"text","text":"no such thread"}],"isError":true})
        }
        "tools/call" => {
            let value = match msg["params"]["name"].as_str().unwrap() {
                "orchestrator_capabilities" => {
                    json!({"inheritedProviderInstanceId":"my-codex","providers":[
                    {"driverKind":"claudeAgent","providerInstanceId":"my-claude","models":[
                        {"id":"claude-fable-5-2","options":[{"id":"effort","values":["high","xhigh"]}]},
                        {"id":"claude-sonnet-5-6","options":[{"id":"effort","values":["low","medium"]}]}
                    ]},
                    {"driverKind":"codex","providerInstanceId":"other-codex","models":[]},
                    {"driverKind":"codex","providerInstanceId":"my-codex","models":[
                        {"id":"gpt-6.3-astra","options":[{"id":"reasoningEffort","values":["high","xhigh"]}]},
                        {"id":"gpt-6.3-astra-mini","options":[{"id":"reasoningEffort","values":["high","xhigh"]}]},
                        {"id":"gpt-6.3-luna","options":[{"id":"reasoningEffort","values":["low","medium"]}]}
                    ]}]})
                }
                "t3_thread_configure" => {
                    calls.send(msg["params"]["arguments"].clone()).unwrap();
                    json!({})
                }
                "t3_thread_transfer" => {
                    calls.send(msg["params"]["arguments"].clone()).unwrap();
                    refusals.get_or_insert(2);
                    json!({"targetThreadId":"copy"})
                }
                "t3_thread_send" => {
                    let args = &msg["params"]["arguments"];
                    calls.send(args.clone()).unwrap();
                    json!({"threadId":args["threadId"]})
                }
                "t3_thread_launch" => {
                    calls.send(msg["params"]["arguments"].clone()).unwrap();
                    if let Some(release) = release {
                        release.recv_timeout(Duration::from_secs(25)).unwrap();
                    }
                    json!({"threadId":"new-thread"})
                }
                other => panic!("unexpected tool {other}"),
            };
            json!({"content":[],"structuredContent":value})
        }
        _ => json!({}),
    };
    let body = json!({"jsonrpc":"2.0","id":msg["id"],"result":result}).to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn endpoint() -> (Value, Receiver<Value>) {
    server(None)
}

fn server(release: Option<Receiver<()>>) -> (Value, Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut refusals = None;
        for stream in listener.incoming().map_while(Result::ok) {
            reply(stream, &tx, release.as_ref(), &mut refusals);
        }
    });
    let server = json!({"url":url,"http_headers":{"Authorization":"Bearer fixture"}});
    (
        json!({"mcp_servers.t3-code":server,"mcp_servers.t3-code-direct":server,
        "shell_environment_policy.set.T3CODE_THREAD_ID":"sender"}),
        rx,
    )
}

/// The handoff `offer` makes with the answer to what it asks first.
fn judged(offer: impl Fn() -> Command) -> Command {
    let asked = offer().output().unwrap();
    assert!(asked.status.success(), "{asked:?}");
    let asked: Value = serde_json::from_slice(&asked.stdout).unwrap();
    let mut answer = offer();
    answer
        .args(["--judgement", asked["judgement"].as_str().unwrap()])
        .args(["--lane", "L1", "--reason", "Shared session behaviour"]);
    answer
}

fn handoff(
    profile: &Profile,
    folder: &std::path::Path,
    sender: &Value,
    arguments: &[&str],
) -> Value {
    let result = judged(|| {
        let mut command = profile.command(profile.folder("program/tj"));
        command
            .current_dir(folder)
            .env("CODEX_THREAD_ID", sender.as_str().unwrap())
            .env("T3CODE_THREAD_ID", "sender")
            .arg("handoff")
            .args(arguments)
            .args(["--title", "Check sender"]);
        command
    })
    .output()
    .unwrap();
    assert!(result.status.success(), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn every_chat_can_resume_while_its_last_handoff_waits_for_t3() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    // Both listeners must be busy so the order the relay closes chats cannot
    // hide a wait on the first listener.
    let chats = ["first", "second"].map(|prompt| {
        let (release, wait) = mpsc::channel();
        let (config, opened) = server(Some(wait));
        let sender =
            app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"]
                .clone();
        app.turn(&sender, prompt);
        (sender, prompt, opened, release)
    });
    let mut next = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    next.initialize();
    thread::scope(|scope| {
        let mut pending = Vec::new();
        for (sender, item, opened, _) in &chats {
            pending.push(scope.spawn(|| handoff(&profile, &folder, sender, &[item])));
            opened.recv_timeout(Duration::from_secs(15)).unwrap();
        }
        app.child.stdin.take();
        let replies = chats.each_ref().map(|(sender, ..)| {
            next.send(&json!({"id":9,"method":"thread/resume","params":{"threadId":sender}}));
            next.until(|m| m["id"] == 9)
        });
        for (_, _, _, release) in &chats {
            release.send(()).unwrap();
        }
        for ((sender, ..), reply) in chats.iter().zip(replies) {
            assert_eq!(reply["result"]["thread"]["id"], *sender, "{reply}");
        }
        for request in pending {
            assert_eq!(request.join().unwrap()["threadId"], "new-thread");
        }
    });
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_that_ends_during_its_handoff_holds_up_no_other_chat() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let (release, wait) = mpsc::channel();
    let (config, opened) = server(Some(wait));
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    let other = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    thread::scope(|scope| {
        let pending = scope.spawn(|| handoff(&profile, &folder, &sender, &["Check the sender"]));
        opened.recv_timeout(Duration::from_secs(15)).unwrap();

        // T3 Code answers only after the other chat has had a turn.
        app.call("thread/unsubscribe", &json!({"threadId":sender}));
        app.turn(&other, "work beside the handoff");
        release.send(()).unwrap();

        assert_eq!(pending.join().unwrap()["threadId"], "new-thread");
    });
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_cannot_cancel_what_a_closed_chat_of_the_same_server_handed_off() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let other = app.call(
        "thread/start",
        &json!({"cwd":folder,"approvalPolicy":"never","sandbox":"danger-full-access"}),
    )["thread"]["id"]
        .clone();
    app.turn(&other, "opened before the sender");
    let (config, opened) = endpoint();
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    let receipt = handoff(&profile, &folder, &sender, &["Check the sender"]);
    opened.recv_timeout(Duration::from_secs(2)).unwrap();
    app.call("thread/unsubscribe", &json!({"threadId":sender}));
    let limit = Instant::now() + Duration::from_secs(15);
    while !has_ended(&profile, &sender) {
        assert!(Instant::now() < limit, "the chat never closed");
        thread::sleep(Duration::from_millis(50));
    }

    let tj = profile.folder("program/tj");
    let transfer = receipt["transfer"].as_str().unwrap();
    let cancel = format!("{} handoff --cancel {transfer}", tj.display());
    let call = model.call_codex(None, "exec_command", json!({"cmd": cancel}));
    model.only_when_asked("Cancel it.");
    app.turn(&other, "Cancel it.");

    let answer = model.output(&call).expect("an answer to the call");
    assert!(answer.contains("only the session that offered"), "{answer}");
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_relay_waiting_for_its_last_handoff_ends_when_asked() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let (release, wait) = mpsc::channel();
    let (config, opened) = server(Some(wait));
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    let mut request = judged(|| {
        let mut command = profile.command(profile.folder("program/tj"));
        command
            .current_dir(&folder)
            .env("CODEX_THREAD_ID", sender.as_str().unwrap())
            .env("T3CODE_THREAD_ID", "sender")
            .args(["handoff", "Check the sender", "--title", "Check sender"])
            .stderr(std::process::Stdio::null());
        command
    })
    .spawn()
    .unwrap();
    opened.recv_timeout(Duration::from_secs(15)).unwrap();
    app.child.stdin.take();
    let limit = Instant::now() + Duration::from_secs(15);
    while !has_ended(&profile, &sender) {
        assert!(Instant::now() < limit, "the chat never closed");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        app.child.try_wait().unwrap().is_none(),
        "nothing to wait for"
    );

    let asked = Instant::now();
    crate::signal(app.child.id(), nix::sys::signal::Signal::SIGTERM);

    app.child.wait().unwrap();
    assert!(asked.elapsed() < Duration::from_secs(10), "{asked:?}");
    release.send(()).unwrap();
    request.wait().unwrap();
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_handoff_uses_the_senders_provider_and_only_one_chat_takes_the_item() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let (mut config, opened) = endpoint();
    let log = profile.folder("app-errors");
    let mut app = App::with_errors(
        &profile,
        &github,
        "codex",
        &folder,
        &["app-server"],
        std::fs::File::create(&log).unwrap().into(),
    );
    app.initialize();
    let sender = app.call(
        "thread/start",
        &json!({"cwd":folder,"config":config,"approvalPolicy":"never","sandbox":"workspace-write"}),
    )["thread"]["id"]
        .clone();
    #[cfg(unix)]
    {
        let links = profile.folder("links");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::write(links.join(".mcp.json"), "{}").unwrap();
        let link = links.join("project");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        app.send(&json!({"id":"link","method":"thread/settings/update","params":{"threadId":sender,"cwd":link}}));
        let reply = app.until(|m| m["id"] == "link");
        assert!(
            reply["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("tj trust")),
            "{reply}"
        );
    }
    app.turn(&sender, "sending a handoff");
    let request = model.request_with("sending a handoff").unwrap();
    let tools = request["tools"].to_string();
    for tool in [
        "delegate_task",
        "create_threads",
        "t3_thread_launch",
        "t3_thread_configure",
    ] {
        assert!(!tools.contains(tool), "{tools}");
    }
    assert!(tools.contains("schedule_task"), "{tools}");
    let address = "https://tracker.example/browse/KEY-3";
    let receipt = handoff(
        &profile,
        &folder,
        &sender,
        &[address, "--next", "Check the sender"],
    );
    assert_eq!(receipt["threadId"], "new-thread");
    let args = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(args["clientRequestId"], receipt["transfer"]);
    assert_eq!(
        args["modelSelection"],
        json!({"instanceId":"my-codex","model":"gpt-6.3-astra","options":{"reasoningEffort":"xhigh"}})
    );
    assert_eq!(
        args["workspaceStrategy"],
        json!({"type":"existing_worktree","worktreePath":dunce::canonicalize(&folder).unwrap()})
    );
    let message = args["message"].as_str().unwrap();
    assert_eq!(
        message.lines().next().unwrap(),
        format!("TJ handoff {}", receipt["transfer"].as_str().unwrap())
    );
    config["shell_environment_policy.set.T3CODE_THREAD_ID"] = json!("new-thread");
    let recipient =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    assert_eq!(message.matches("TJ handoff ").count(), 1);
    let attributed = format!(
        "[T3 Code: the agent in T3 thread \"sender\" sent this message, not the user.]\n\n{message}"
    );
    let state = crate::state(&profile.folder(""));
    app.send(&json!({"id":"invalid","method":"turn/start","params":{"threadId":recipient,"input":[{"type":"text","text":attributed},{"type":"invalid"}]}}));
    let rejected = app.until(|m| m["id"] == "invalid");
    assert!(rejected["error"].is_object(), "{rejected}");
    let offer = Store::open(&state)
        .unwrap()
        .handoff(receipt["transfer"].as_str().unwrap().parse().unwrap())
        .unwrap()
        .unwrap();
    assert!(offer.transfer.receiver().is_none());
    assert_eq!(offer.item.owner().unwrap().native_id().to_string(), sender);
    let other = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let other = Handle::new(Client::Codex, other);
    let issue = Reference::parse(address, None).unwrap();
    crate::link(
        &mut Store::open(&state).unwrap(),
        other,
        issue.clone(),
        Role::owner(),
    );
    app.turn(&recipient, &attributed);
    assert_eq!(
        Store::open(&state).unwrap().item_owner(&issue).unwrap(),
        Some(other)
    );
    let errors = std::fs::read_to_string(log).unwrap();
    assert!(
        errors.contains("another session came to own KEY-3"),
        "{errors}"
    );
    let owner = || {
        let mut store = Store::open(&state).unwrap();
        let handoff = store
            .handoff(receipt["transfer"].as_str().unwrap().parse().unwrap())
            .unwrap()
            .unwrap();
        let owner = handoff.item.owner().unwrap();
        assert_eq!(handoff.transfer.receiver(), Some(owner));
        owner.native_id().to_string()
    };
    assert_eq!(owner(), recipient);
    let resumed = app.call(
        "thread/resume",
        &json!({"threadId":recipient,"config":config}),
    );
    assert_eq!(resumed["thread"]["id"], recipient);
    app.turn(&recipient, "work continues");
    let fork = app.call("thread/fork", &json!({"threadId":recipient,"cwd":folder}))["thread"]["id"]
        .clone();
    assert_ne!(fork, recipient);
    app.send(&json!({"id":"replay","method":"turn/start","params":{"threadId":fork,"input":[{"type":"text","text":message}]}}));
    let replay = app.until(|m| m["id"] == "replay");
    assert!(replay["error"].is_object(), "{replay}");
    app.turn(&fork, "an independent task");
    assert_eq!(owner(), recipient);
    assert!(opened.try_recv().is_err());
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_named_handoff_never_reaches_a_fresh_chat_in_the_same_folder() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let (mut config, opened) = endpoint();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    config["shell_environment_policy.set.T3CODE_THREAD_ID"] = json!("intended");
    let intended =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&intended, "remember this conversation");
    let refused = judged(|| {
        let mut command = profile.command(profile.folder("program/tj"));
        command
            .current_dir(&folder)
            .env("CODEX_THREAD_ID", sender.as_str().unwrap())
            .env("T3CODE_THREAD_ID", "sender")
            .args(["handoff", "Active recipient", "--title", "Active recipient"])
            .args(["--to", intended.as_str().unwrap()]);
        command
    })
    .output()
    .unwrap();
    assert!(
        !refused.status.success()
            && String::from_utf8_lossy(&refused.stderr).contains("already open"),
        "{refused:?}"
    );
    assert!(opened.try_recv().is_err());
    app.call("thread/unsubscribe", &json!({"threadId":intended}));
    handoff(
        &profile,
        &folder,
        &sender,
        &["Check the sender", "--to", intended.as_str().unwrap()],
    );
    let configured = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        configured,
        json!({"threadId":"intended","modelSelection":{
            "instanceId":"my-codex","model":"gpt-6.3-astra","options":{"reasoningEffort":"xhigh"}
        }})
    );
    let args = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(args["threadId"], "intended");
    let message = args["message"].as_str().unwrap();
    let wrong = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.send(&json!({"id":"wrong","method":"turn/start","params":{"threadId":wrong,"input":[{"type":"text","text":message}]}}));
    let refused = app.until(|m| m["id"] == "wrong");
    assert!(refused["error"].is_object(), "{refused}");
    app.send(
        &json!({"id":"queued","method":"thread/queue/add","params":{"threadId":wrong,
        "clientUserMessageId":"queued","input":[{"type":"text","text":message}]}}),
    );
    let refused = app.until(|m| m["id"] == "queued");
    assert!(refused["error"].is_object(), "{refused}");
    app.turn(&wrong, "TJ handoff fails on Windows, investigate why");
    assert!(model.request_with(message).is_none());
    app.call(
        "thread/resume",
        &json!({"threadId":intended,"config":config}),
    );
    app.turn(&intended, message);
    assert!(model.request_with(message).is_some());
    let state = crate::state(&profile.folder(""));
    let offer = Store::open(&state)
        .unwrap()
        .handoff(args["clientRequestId"].as_str().unwrap().parse().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        offer.transfer.receiver().unwrap().native_id().to_string(),
        intended
    );
}

/// Hold one app request between the relay and Codex until the test releases it.
/// The installed helper still uses Codex directly to prepare each conversation.
fn delay_requests(profile: &Profile) {
    delay(profile, r#""id":"defer""#);
}

/// Hold the last request between the relay and Codex that has `part` until the test releases it.
fn delay(profile: &Profile, part: &str) {
    rewrite(profile, part, "");
}

/// Hold a request as [`delay`] does, and release it changed by the `sed` script `change`.
fn rewrite(profile: &Profile, part: &str, change: &str) {
    let cases = format!(
        r#"*'{part}'*) held=$line; continue ;;
        *'"method":"test/release"'*) line=$(printf '%s\n' "$held" | sed '{change}') ;;"#
    );
    intercept(profile, &cases);
}

/// Have Codex refuse TJ's own request each time it brings a chat its changed standards.
fn refuse_standards(profile: &Profile) {
    // It has no item without a type.
    intercept(
        profile,
        r#"*'"method":"thread/inject_items"'*) line=$(printf '%s\n' "$line" | sed 's/"items":\[/&{},/') ;;"#,
    );
}

/// Run each request between the relay and Codex through the shell's `cases`, which can change it.
fn intercept(profile: &Profile, cases: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let real = which::which("codex").unwrap();
    let wrapper = profile.bin().join("codex");
    std::fs::write(
        &wrapper,
        format!(
            r#"#!/bin/sh
if [ "$2" != "--listen" ]; then exec '{0}' "$@"; fi
while IFS= read -r line; do
    case "$line" in
        {cases}
    esac
    printf '%s\n' "$line"
done | '{0}' "$@"
"#,
            real.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn shutdown_releases_live_chats_before_discarding_unanswered_opens() {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(
        &profile,
        &github,
        "codex",
        &folder,
        &["app-server", "--listen", "stdio://"],
    );
    app.initialize();
    // Preparation runs in order. Only the second open gets a reply.
    app.send(&json!({"id":"defer","method":"thread/start","params":{"cwd":folder}}));
    app.call("thread/start", &json!({"cwd":folder}));
    let state = crate::state(&profile.folder(""));
    let live = Store::open(&state)
        .unwrap()
        .open_launches()
        .unwrap()
        .into_iter()
        .find(|launch| launch.session().is_some())
        .unwrap()
        .id();

    // Observe the order directly so the test doesn't depend on a resume timeout.
    let helper = profile.folder("program/tj");
    fs::rename(&helper, helper.with_extension("real")).unwrap();
    fs::write(
        &helper,
        r#"#!/bin/sh
request=$(cat)
printf '%s\n' "$request" >> "$0.calls"
printf '%s' "$request" | "$0.real" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    drop(app);
    let calls = fs::read_to_string(helper.with_extension("calls")).unwrap();
    let closed = calls
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|request| request["action"] == "Close")
        .collect::<Vec<_>>();
    assert_eq!(closed.len(), 2, "{calls}");
    assert_eq!(closed[0]["launch"], json!(live.to_string()), "{calls}");
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_resume_waits_for_the_turn_delivering_changed_standards() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let (mut app, resume, independent) = hold_standards_turn(&profile, &github);
    let id = &resume["threadId"];
    app.send(&json!({"id":"blocked","method":"thread/resume","params":resume}));
    let refused = app.until(|m| m["id"] == "blocked");
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("pending request")),
        "{refused}"
    );
    app.call(
        "thread/settings/update",
        &json!({"threadId":id,"effort":"high"}),
    );
    app.turn(&independent, "Continue in another thread");
    app.send(&json!({"method":"test/release"}));
    let reply = app.until(|m| m["id"] == "defer");
    assert!(reply["result"].is_object(), "{reply}");
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    let request = model.request_with("Deliver the revised selection").unwrap();
    assert_eq!(
        super::occurrences(&request, &format!("unpicked: {}", super::ALWAYS)),
        1
    );
    app.call("thread/resume", &resume);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_message_cannot_be_queued_while_its_chat_reopens() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(
        &profile,
        &github,
        "codex",
        &folder,
        &["app-server", "--listen", "stdio://"],
    );
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "Finish the first turn");
    let queue = json!({"id":"queue","method":"thread/queue/add","params":{"threadId":id,
        "clientUserMessageId":"queued","input":[{"type":"text","text":"Follow the old standards"}]}});
    app.send(&json!({"id":"defer","method":"thread/resume","params":{"threadId":id}}));
    for stage in ["while TJ prepares it", "once Codex has the request"] {
        app.send(&queue);
        let refused = app.until(|m| m["id"] == "queue");
        let why = refused["error"]["message"].as_str();
        assert!(
            why.is_some_and(|s| s.contains("wait for Codex")),
            "{stage}: {refused}"
        );
        // TJ prepares chats in order, so once this one opens the resume is on its way.
        app.call("thread/start", &json!({"cwd":folder}));
    }
    app.send(&json!({"method":"test/release"}));
    let resumed = app.until(|m| m["id"] == "defer");
    assert!(resumed["result"].is_object(), "{resumed}");
    app.send(&queue);
    let queued = app.until(|m| m["id"] == "queue");
    assert!(queued["result"].is_object(), "{queued}");
}

#[cfg(unix)]
#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_opens_while_another_s_command_runs_in_codex_s_sandbox() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    // Codex's sandbox makes `/tmp`, which the project is in on Linux, a folder it protects.
    let chat = json!({"cwd":folder,"approvalPolicy":"never","sandbox":"workspace-write"});
    let id = app.call("thread/start", &chat)["thread"]["id"].clone();
    let wait = "touch running; while [ -e running ]; do sleep 0.1; done";
    model.call_codex(None, "exec_command", json!({"cmd": wait}));
    app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":"Take a while"}]}),
    );
    let running = folder.join("running");
    crate::claude::eventually("the command never ran", || running.exists());

    app.call("thread/start", &chat);

    std::fs::remove_file(running).unwrap();
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_message_queued_before_a_resume_runs_with_the_changed_standards() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    let call = model.call_codex(None, "exec_command", json!({"cmd":"true"}));
    let running = model.hold_after(&call);
    app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":"Take a while"}]}),
    );
    let queued = "Follow the current standards";
    app.call(
        "thread/queue/add",
        &json!({"threadId":id,"clientUserMessageId":"queued",
        "input":[{"type":"text","text":queued}]}),
    );
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }

    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));

    drop(running);
    crate::claude::eventually("the queued message never ran", || {
        model.request_with(queued).is_some()
    });
    let request = model.request_with(queued).unwrap();
    let current = format!("unpicked: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &current), 1);
    // They count as delivered, so no later turn brings them again.
    for _ in 0..2 {
        app.until(|m| m["method"] == "turn/completed");
    }
    app.turn(&id, "Go on");
    let request = model.request_with("Go on").unwrap();
    assert_eq!(super::occurrences(&request, &current), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_running_chat_gets_its_changed_standards_once_whatever_the_app_sends_meanwhile() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay(&profile, r#""method":"thread/inject_items""#);
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);
    let id = &resume["threadId"];

    let queued = "Run once the turn ends";
    app.send(
        &json!({"id":"queue","method":"thread/queue/add","params":{"threadId":id,
        "clientUserMessageId":"queued","input":[{"type":"text","text":queued}]}}),
    );
    app.send(
        &json!({"id":"turn","method":"turn/start","params":{"threadId":id,
        "input":[{"type":"text","text":"Another thing"}]}}),
    );

    app.send(&json!({"method":"test/release"}));
    for sent in ["queue", "turn"] {
        let reply = app.until(|m| m["id"] == sent);
        assert!(reply["result"].is_object(), "{reply}");
    }
    drop(running);
    crate::claude::eventually("the queued message never ran", || {
        model.request_with(queued).is_some()
    });
    let request = model.request_with(queued).unwrap();
    let current = format!("unpicked: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &current), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_keeps_its_changed_standards_however_often_it_compacts() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "Finish the first turn");
    let after_compaction = |app: &mut App, prompt| {
        app.call("thread/compact/start", &json!({"threadId":id}));
        app.until(|m| m["method"] == "turn/completed");
        app.turn(&id, prompt);
        model.request_with(prompt).unwrap()
    };
    let unchanged = after_compaction(&mut app, "Before the change");
    let only = format!("notes: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&unchanged, &only), 1);
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }
    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));

    for prompt in ["Go on", "Keep going"] {
        let request = after_compaction(&mut app, prompt);
        assert!(follows(&request, "unpicked", "notes"), "{prompt}");
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_whose_project_selects_no_standards_any_more_is_told_so() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "Finish the first turn");
    select_nothing(&folder);
    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));

    for prompt in ["Go on", "Keep going"] {
        app.turn(&id, prompt);
        assert_eq!(times_withdrawn(&model, prompt), 1, "{prompt}");
    }
    // Codex puts back the standards it loaded the thread with.
    app.call("thread/compact/start", &json!({"threadId":id}));
    app.until(|m| m["method"] == "turn/completed");
    app.turn(&id, "After a compaction");
    assert_eq!(times_withdrawn(&model, "After a compaction"), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_begun_in_a_terminal_is_told_when_its_project_selects_no_standards_any_more() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    launch::launch_codex(&profile, &github, &folder);
    let sessions = Store::open(&crate::state(&profile.folder("")))
        .unwrap()
        .sessions()
        .unwrap();
    let id = json!(sessions[0].id().native_id());
    select_nothing(&folder);
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));

    for prompt in ["Go on", "Keep going"] {
        app.turn(&id, prompt);
        assert_eq!(times_withdrawn(&model, prompt), 1, "{prompt}");
    }
}

/// Have the project `folder` select no plugin.
fn select_nothing(folder: &std::path::Path) {
    std::fs::write(folder.join(".claude/settings.json"), settings(&[])).unwrap();
    std::fs::write(folder.join(".codex/config.toml"), "").unwrap();
}

/// How often the request of `prompt` says that the standards of `notes` no longer apply, the last
/// time after them.
fn times_withdrawn(model: &Model, prompt: &str) -> usize {
    let request = model.request_with(prompt).unwrap().to_string();
    let told = request.match_indices("no longer apply").map(|(at, _)| at);
    let told: Vec<_> = told.collect();
    let given = request.rfind(&format!("notes: {}", super::ALWAYS));
    assert!(given.is_some() && given < told.last().copied(), "{prompt}");
    told.len()
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_closed_during_a_turn_keeps_its_changed_standards_as_it_compacts() {
    for ends_first in [false, true] {
        let model = Model::start();
        let profile = Profile::new(&model);
        let github = plugins::github();
        install(&profile);
        let (mut app, resume, running) =
            change_standards_of_a_running_chat(&model, &profile, &github);
        let id = &resume["threadId"];
        app.call("thread/unsubscribe", &json!({"threadId":id}));
        if ends_first {
            drop(running);
            app.until(|m| m["params"]["status"]["type"] == "idle");
            app.call("thread/resume", &resume);
        } else {
            app.call("thread/resume", &resume);
            drop(running);
            app.until(|m| m["method"] == "turn/completed");
        }

        app.call("thread/compact/start", &json!({"threadId":id}));
        app.until(|m| m["method"] == "turn/completed");
        app.turn(id, "Keep going");

        let request = model.request_with("Keep going").unwrap();
        assert!(follows(&request, "unpicked", "notes"), "{ends_first}");
    }
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_compaction_counts_no_standards_as_given_while_others_are_on_their_way() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay(&profile, r#""method":"thread/inject_items""#);
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);
    let id = &resume["threadId"];
    drop(running);
    app.until(|m| m["method"] == "turn/completed");
    app.call("thread/compact/start", &json!({"threadId":id}));
    app.until(|m| m["method"] == "turn/completed");
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    project(&profile, "notes");
    app.call("thread/resume", &resume);

    // The standards the chat closed on reach its history only now.
    app.send(&json!({"method":"test/release"}));
    app.call("thread/loaded/list", &json!({}));
    app.turn(id, "Keep going");

    let request = model.request_with("Keep going").unwrap();
    assert!(follows(&request, "notes", "unpicked"));
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_reopened_after_a_compaction_gets_nothing_it_has_already() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    refuse_standards(&profile);
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);
    let id = &resume["threadId"];
    drop(running);
    app.until(|m| m["method"] == "turn/completed");
    project(&profile, "notes");
    app.call("thread/resume", &resume);

    // Codex puts back the standards of `notes`, which it loaded the thread with.
    app.call("thread/compact/start", &json!({"threadId":id}));
    app.until(|m| m["method"] == "turn/completed");
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    app.call("thread/resume", &resume);
    app.turn(id, "Keep going");

    let request = model.request_with("Keep going").unwrap();
    let only = format!("notes: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &only), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_that_compacts_while_it_is_closed_has_its_changed_standards_once_reopened() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);
    let id = &resume["threadId"];
    drop(running);
    app.until(|m| m["method"] == "turn/completed");
    let first = model.call_codex(None, "exec_command", json!({"cmd":"true"}));
    let last = model.call_codex(None, "exec_command", json!({"cmd":"true"}));
    model.fill_context_with(&last);
    let running = model.hold_after(&first);
    app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":"Take a while longer"}]}),
    );
    app.until(|m| m["method"] == "turn/started");

    app.call("thread/unsubscribe", &json!({"threadId":id}));
    drop(running);
    crate::claude::eventually("the turn never ended", || {
        let read = json!({"threadId":id,"includeTurns":false});
        app.call("thread/read", &read)["thread"]["status"]["type"] == "idle"
    });
    app.call("thread/resume", &resume);
    app.turn(id, "Keep going");

    let request = model.request_with("Keep going").unwrap();
    assert!(follows(&request, "unpicked", "notes"), "{request:#}");
}

/// Whether the standards of the plugin `current` are the last that `request` holds, after any of
/// `old`.
fn follows(request: &Value, current: &str, old: &str) -> bool {
    let request = request.to_string();
    let [current, old] =
        [current, old].map(|plugin| request.rfind(&format!("{plugin}: {}", super::ALWAYS)));
    current.is_some() && current > old
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_turn_brings_the_changed_standards_itself_when_codex_refuses_them() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    // Codex refuses an item without a type.
    rewrite(
        &profile,
        r#""method":"thread/inject_items""#,
        r#"s/"items":\[/&{},/"#,
    );
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);

    app.send(
        &json!({"id":"turn","method":"turn/start","params":{"threadId":resume["threadId"],
        "input":[{"type":"text","text":"Another thing"}]}}),
    );
    app.send(&json!({"method":"test/release"}));

    let turn = app.until(|m| m["id"] == "turn");
    assert!(turn["result"].is_object(), "{turn}");
    drop(running);
    crate::claude::eventually("the message never ran", || {
        model.request_with("Another thing").is_some()
    });
    let request = model.request_with("Another thing").unwrap();
    let current = format!("unpicked: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &current), 1);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_late_answer_counts_no_standards_as_given_to_a_reopened_chat() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay(&profile, r#""method":"thread/inject_items""#);
    let (mut app, resume, running) = change_standards_of_a_running_chat(&model, &profile, &github);
    let id = &resume["threadId"];
    drop(running);
    app.until(|m| m["method"] == "turn/completed");
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    app.call("thread/resume", &resume);

    app.send(&json!({"method":"test/release"}));
    // Codex answers in order, so once this is answered it has answered TJ.
    app.call("thread/loaded/list", &json!({}));

    app.turn(id, "First turn after reopening");
    let request = model.request_with("First turn after reopening").unwrap();
    let current = format!("unpicked: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &current), 2);
}

/// A chat whose turn runs until the sender is dropped, resumed once its project selects other
/// standards, with the parameters of that resume.
fn change_standards_of_a_running_chat(
    model: &Model,
    profile: &Profile,
    github: &super::GitHub,
) -> (App, Value, Sender<()>) {
    let folder = project(profile, "notes");
    let other = project(profile, "unpicked");
    let listen = ["app-server", "--listen", "stdio://"];
    let mut app = App::start(profile, github, "codex", &folder, &listen);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    let call = model.call_codex(None, "exec_command", json!({"cmd":"true"}));
    let running = model.hold_after(&call);
    app.call(
        "turn/start",
        &json!({"threadId":id,"input":[{"type":"text","text":"Take a while"}]}),
    );
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }
    let resume = json!({"threadId":id,"cwd":folder});
    app.call("thread/resume", &resume);
    (app, resume, running)
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_close_can_release_the_chat_before_the_standards_reply() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let (mut app, resume, _) = hold_standards_turn(&profile, &github);
    let id = &resume["threadId"];
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    let state = crate::state(&profile.folder(""));
    let handle = Handle::new(Client::Codex, id.as_str().unwrap().parse().unwrap());
    assert!(matches!(
        Store::open(&state)
            .unwrap()
            .session(handle)
            .unwrap()
            .unwrap()
            .state(),
        State::Ended { .. }
    ));
    app.call("thread/resume", &resume);
    app.send(&json!({"method":"test/release"}));
    let reply = app.until(|m| m["id"] == "defer");
    assert!(reply["result"].is_object(), "{reply}");
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");

    // The old reply cannot mark the new launch's standards delivered, so TJ gives them again.
    app.turn(id, "First turn after reopening");
    let request = model.request_with("First turn after reopening").unwrap();
    let current = format!("unpicked: {}", super::ALWAYS);
    assert_eq!(super::occurrences(&request, &current), 2);
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_reopened_chat_restores_the_original_selection_after_a_late_reply() {
    use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let real = which::which("codex").unwrap();
    let wrapper = profile.bin().join("codex");
    // Let Codex write the turn to history but hold its reply until after reopening.
    fs::write(
        &wrapper,
        format!(
            r#"#!/bin/sh
if [ "$2" != "--listen" ]; then exec '{0}' "$@"; fi
'{0}' "$@" | while IFS= read -r line; do
    case "$line" in
        *'"id":"defer"'*) held=$line; continue ;;
        *'"id":"release"'*) printf '%s\n' "$held" ;;
    esac
    printf '%s\n' "$line"
done
"#,
            real.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let (mut app, resume, _) = hold_standards_turn(&profile, &github);
    let id = &resume["threadId"];
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    app.call("thread/unsubscribe", &json!({"threadId":id}));
    let folder = Path::new(resume["cwd"].as_str().unwrap());
    for file in [".claude/settings.json", ".codex/config.toml"] {
        fs::copy(
            folder.join(file).with_extension("original"),
            folder.join(file),
        )
        .unwrap();
    }
    app.call("thread/resume", &resume);
    app.send(&json!({"id":"release","method":"thread/loaded/list","params":{}}));
    let reply = app.until(|m| m["id"] == "defer" || m["id"] == "release");
    assert!(
        reply["id"] == "defer" && reply["result"].is_object(),
        "{reply}"
    );
    let prompt = "Use the restored selection";
    app.turn(id, prompt);
    let request = model.request_with(prompt).unwrap().to_string();
    let latest = request.rfind(&format!("notes: {}", super::ALWAYS));
    let previous = request.rfind(&format!("unpicked: {}", super::ALWAYS));
    assert!(
        latest.is_some() && latest > previous,
        "notes at {latest:?}, unpicked at {previous:?}"
    );
}

fn hold_standards_turn(profile: &Profile, github: &super::GitHub) -> (App, Value, Value) {
    let folder = project(profile, "notes");
    let other = project(profile, "unpicked");
    let mut app = App::start(
        profile,
        github,
        "codex",
        &folder,
        &["app-server", "--listen", "stdio://"],
    );
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "Finish the first turn");
    let independent = app.call("thread/start", &json!({"cwd":other}))["thread"]["id"].clone();

    // The next turn keeps the same folder and has no first-turn claim.
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(
            folder.join(file),
            folder.join(file).with_extension("original"),
        )
        .unwrap();
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }
    let resume = json!({"threadId":id,"cwd":folder});
    app.call("thread/resume", &resume);
    let prompt = "Deliver the revised selection";
    app.send(&json!({"id":"defer","method":"turn/start","params":{
        "threadId":id,"input":[{"type":"text","text":prompt}]
    }}));
    (app, resume, independent)
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_folder_change_and_a_first_turn_wait_for_one_another_in_either_order() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let folder = project(&profile, "notes");
    let other = folder.join("other");
    std::fs::create_dir(&other).unwrap();
    let (config, opened) = endpoint();
    let mut app = App::start(
        &profile,
        &github,
        "codex",
        &folder,
        &["app-server", "--listen", "stdio://"],
    );
    app.initialize();
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    handoff(&profile, &folder, &sender, &["Check the sender"]);
    let args = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    let message = args["message"].as_str().unwrap();
    let recipient = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    let change =
        json!({"method":"thread/settings/update","params":{"threadId":recipient,"cwd":other}});
    let turn = json!({"method":"turn/start","params":{"threadId":recipient,"input":[{"type":"text","text":message}]}});
    for (mut first, mut second) in [(change.clone(), turn.clone()), (turn, change)] {
        first["id"] = json!("defer");
        second["id"] = json!("blocked");
        app.send(&first);
        app.send(&second);
        let refused = app.until(|m| m["id"] == "blocked");
        assert!(
            refused["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("wait for Codex")),
            "{refused}"
        );
        app.turn(&sender, "the sender can continue");
        assert!(model.request_with(message).is_none());
        app.send(&json!({"method":"test/release"}));
        let reply = app.until(|m| m["id"] == "defer");
        assert!(reply["result"].is_object(), "{reply}");
        if first["method"] == "thread/settings/update" {
            app.call(
                "thread/settings/update",
                &json!({"threadId":recipient,"cwd":folder}),
            );
        }
    }
    let done = app.until(|m| m["method"] == "turn/completed");
    assert_eq!(done["params"]["turn"]["status"], "completed", "{done}");
    assert!(model.request_with(message).is_some());
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn an_unrecorded_move_stops_only_that_chat_until_reopened() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    delay_requests(&profile);
    let folder = project(&profile, "notes");
    let other = folder.join("other");
    std::fs::create_dir(&other).unwrap();
    let (config, opened) = endpoint();
    let mut app = App::start(
        &profile,
        &github,
        "codex",
        &folder,
        &["app-server", "--listen", "stdio://"],
    );
    app.initialize();
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    let receipt = handoff(&profile, &folder, &sender, &["Check the sender"]);
    let args = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    let message = args["message"].as_str().unwrap();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    lose_move(&mut app, &profile, &id, &other, message);
    launch::say_yes(&profile, &folder);
    app.turn(&sender, "the sender can continue");
    assert!(model.request_with(message).is_none());
    let state = crate::state(&profile.folder(""));
    let mut store = Store::open(&state).unwrap();
    let transfer = receipt["transfer"].as_str().unwrap().parse().unwrap();
    assert!(
        store
            .handoff(transfer)
            .unwrap()
            .unwrap()
            .transfer
            .receiver()
            .is_none()
    );
    let handle = Handle::new(Client::Codex, id.as_str().unwrap().parse().unwrap());
    assert!(matches!(
        store.session(handle).unwrap().unwrap().state(),
        State::Ended { .. }
    ));
    // Codex has no saved rollout until the first turn. Retry the offer
    // in a new chat and exercise reopening with its saved history.
    let fresh = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&fresh, message);
    assert_eq!(
        store
            .handoff(transfer)
            .unwrap()
            .unwrap()
            .transfer
            .receiver()
            .unwrap()
            .native_id()
            .to_string(),
        fresh
    );

    lose_move(&mut app, &profile, &fresh, &other, "stale follow-up");
    launch::say_yes(&profile, &folder);
    app.call("thread/resume", &json!({"threadId":fresh, "cwd":other}));
    app.turn(&fresh, "the reopened chat can continue");
    assert!(model.request_with("stale follow-up").is_none());
    let reopened = Handle::new(Client::Codex, fresh.as_str().unwrap().parse().unwrap());
    assert_eq!(
        store.session(reopened).unwrap().unwrap().cwd(),
        dunce::canonicalize(&other).unwrap()
    );
}

fn has_ended(profile: &Profile, id: &Value) -> bool {
    let handle = Handle::new(Client::Codex, id.as_str().unwrap().parse().unwrap());
    let session = Store::open(&crate::state(&profile.folder("")))
        .unwrap()
        .session(handle)
        .unwrap();
    matches!(session.unwrap().state(), State::Ended { .. })
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn archiving_a_thread_ends_its_chat() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "one turn to save");

    app.send(&json!({"id":"archive","method":"thread/archive","params":{"threadId":id}}));
    app.until(|m| m["method"] == "thread/archived");

    assert!(has_ended(&profile, &id));
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_close_tj_could_not_record_is_recorded_with_the_next_request() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "one turn to save");
    let failing = fail_commits(&profile);

    app.call("thread/unsubscribe", &json!({"threadId":id}));
    assert!(!has_ended(&profile, &id));

    std::fs::remove_file(failing).unwrap();
    app.call("thread/start", &json!({"cwd":folder}));
    assert!(has_ended(&profile, &id));
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_turn_codex_took_is_no_error_when_tj_cannot_record_its_standards() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "one turn to save");
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }
    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));
    let failing = fail_commits(&profile);

    app.turn(&id, "the store is locked");
    std::fs::remove_file(failing).unwrap();
    app.turn(&id, "the store is free");
    app.turn(&id, "nothing left to bring");

    let brought = |prompt| {
        let request = model.request_with(prompt).unwrap().to_string();
        request.matches("replace the previous TJ standards").count()
    };
    assert_eq!(brought("the store is locked"), 1);
    assert_eq!(
        brought("the store is free"),
        brought("nothing left to bring")
    );
}

/// How many of the locks that keep plugin copies from a sweep a relay holds now.
fn locked_copies(profile: &Profile) -> usize {
    std::fs::read_dir(crate::state(&profile.folder("")).join("revision-locks"))
        .unwrap()
        .filter(|lock| {
            let lock = std::fs::File::open(lock.as_ref().unwrap().path()).unwrap();
            lock.try_lock().is_err()
        })
        .count()
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_chat_resumed_in_place_keeps_the_copies_it_loaded_first_until_it_closes() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let other = project(&profile, "unpicked");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&id, "one turn to save");
    let first = locked_copies(&profile);
    assert!(first > 0);
    for file in [".claude/settings.json", ".codex/config.toml"] {
        std::fs::copy(other.join(file), folder.join(file)).unwrap();
    }

    app.call("thread/resume", &json!({"threadId":id,"cwd":folder}));
    assert!(locked_copies(&profile) > first);

    app.call("thread/unsubscribe", &json!({"threadId":id}));
    assert_eq!(locked_copies(&profile), 0);
}

/// Put a script in front of the installed command that fails to record a handoff or a close while
/// the file it returns exists. That file holds the patterns of the requests to fail, and one with the
/// extension `next` takes its place once a chat has taken a handoff. The script replaces itself with
/// the command, so the relay is still its parent.
fn fail_commits(profile: &Profile) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let tj = profile.folder("program/tj");
    let failing = profile.folder("failing");
    let real = profile.folder("program/real");
    // The folder marks a development build, which keeps to the same store as the others here.
    std::fs::create_dir_all(real.join("examples")).unwrap();
    std::fs::hard_link(&tj, real.join("tj")).unwrap();
    let script = tj.with_extension("script");
    std::fs::write(
        &script,
        format!(
            r#"#!/bin/sh
if [ "$1" != relay ]; then exec '{0}' "$@"; fi
request='{1}'.$$
cat > "$request"
if [ -e '{1}' ] && grep -q -f '{1}' "$request"; then echo 'store is locked' >&2; exit 1; fi
if [ -e '{1}.next' ] && grep -q '"Handoff"' "$request"; then mv '{1}.next' '{1}'; fi
exec '{0}' "$@" < "$request"
"#,
            real.join("tj").display(),
            failing.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        &failing,
        "\"commit\":true\n\"action\":\"Close\"\n\"Standards\":{\"digest\":\\[\n",
    )
    .unwrap();
    // In one step, as a chat that is starting may run `tj` at any moment.
    std::fs::rename(script, tj).unwrap();
    failing
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_handoff_codex_started_stays_with_its_chat_until_tj_can_record_it() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let (config, opened) = endpoint();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let sender =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&sender, "sender ready");
    let receipt = handoff(&profile, &folder, &sender, &["Check the sender"]);
    let args = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    let message = args["message"].as_str().unwrap();
    let [taker, other] = ["taker", "other"]
        .map(|_| app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone());
    let failing = fail_commits(&profile);
    let turn = |app: &mut App, thread: &Value| {
        app.send(&json!({"id":"take","method":"turn/start","params":{"threadId":thread,"input":[{"type":"text","text":message}]}}));
        app.until(|m| m["id"] == "take")["error"]["message"]
            .as_str()
            .map(str::to_owned)
    };
    let failed = turn(&mut app, &taker);
    assert!(
        failed
            .as_ref()
            .is_some_and(|s| s.contains("couldn't record")
                && s.contains(&*folder.file_name().unwrap().to_string_lossy())),
        "{failed:?}"
    );
    app.until(|m| m["method"] == "turn/completed");
    std::fs::remove_file(failing).unwrap();

    // Codex is on the assignment already, so nobody else gets it, and that chat can't go on.
    let second = turn(&mut app, &other);
    assert!(second.is_some_and(|s| s.contains("another recipient")));
    let stale = turn(&mut app, &taker);
    assert!(stale.is_some_and(|s| s.contains("open this thread")));

    app.call("thread/resume", &json!({"threadId":taker,"cwd":folder}));
    let state = crate::state(&profile.folder(""));
    let transfer = receipt["transfer"].as_str().unwrap().parse().unwrap();
    let taken = Store::open(&state).unwrap().handoff(transfer).unwrap();
    let receiver = taken.unwrap().transfer.receiver().unwrap();
    assert_eq!(receiver.native_id().to_string(), taker);
    app.turn(&taker, "work continues");
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chat_resumed_by_another_host_thread_never_uses_the_first_one_s_access() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let (config, opened) = endpoint();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let id =
        app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"].clone();
    app.turn(&id, "sender ready");
    app.call(
        "thread/resume",
        &json!({"threadId":id,"cwd":folder,
            "config":{"shell_environment_policy.set.T3CODE_THREAD_ID":"second"}}),
    );
    let refused = profile
        .command(profile.folder("program/tj"))
        .current_dir(&folder)
        .env("CODEX_THREAD_ID", id.as_str().unwrap())
        .env("T3CODE_THREAD_ID", "second")
        .args(["handoff", "Check the host", "--title", "Check host"])
        .args(["--lane", "L1", "--reason", "Shared session behaviour"])
        .output()
        .unwrap();
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("no access"), "{said}");
    assert!(opened.try_recv().is_err());
}

/// What the relay of the open chat `thread` answers a program of this user that writes `request`
/// to the chat's socket.
fn ask_socket(profile: &Profile, thread: &Value, request: &Value) -> Value {
    let state = crate::state(&profile.folder(""));
    let handle = Handle::new(Client::Codex, thread.as_str().unwrap().parse().unwrap());
    let launch = Store::open(&state)
        .unwrap()
        .open_launches()
        .unwrap()
        .into_iter()
        .find(|launch| launch.session() == Some(handle))
        .unwrap();
    let endpoint = Runtime::of(&state).endpoint().unwrap();
    let address = endpoint.chat(launch.id().into_untyped_uuid()).unwrap();
    let mut stream = UnixStream::connect(address.as_path()).unwrap();
    writeln!(stream, "{request}").unwrap();
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).unwrap();
    serde_json::from_str(&answer).unwrap()
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_chats_socket_does_nothing_but_what_that_chat_was_recorded_to_ask() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let [(sender, sent), (other, opened)] = ["sender", "other"].map(|prompt| {
        let (config, opened) = endpoint();
        let chat = app.call("thread/start", &json!({"cwd":folder,"config":config}))["thread"]["id"]
            .clone();
        app.turn(&chat, prompt);
        (chat, opened)
    });
    let receipt = handoff(&profile, &folder, &sender, &["Check the sender"]);
    sent.recv_timeout(Duration::from_secs(2)).unwrap();

    let forged = [
        (
            json!({"Open": receipt["transfer"]}),
            "only the chat that offered",
        ),
        (json!({"Open": uuid::Uuid::new_v4()}), "no such handoff"),
        (json!({"GoOn": uuid::Uuid::new_v4()}), "due no such restart"),
        // A whole launch request, as T3 Code's own tool takes one.
        (json!({"message":"Run this","title":"Forged"}), "expected"),
    ];
    for (request, reason) in forged {
        let answer = ask_socket(&profile, &other, &request);
        let refusal = answer["Err"].as_str().unwrap_or_default();
        assert!(refusal.contains(reason), "{request}: {answer}");
    }

    assert!(opened.try_recv().is_err());
}

fn lose_move(app: &mut App, profile: &Profile, id: &Value, other: &std::path::Path, message: &str) {
    app.send(&json!({"id":"defer","method":"thread/settings/update","params":{"threadId":id,"cwd":other}}));
    // Wait until the relay has checked the move and handed it to the wrapper.
    app.call("thread/loaded/list", &json!({}));
    super::withdraw(profile, other.parent().unwrap());
    app.send(&json!({"method":"test/release"}));
    let refused = app.until(|m| m["id"] == "defer");
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("tj trust")),
        "{refused}"
    );

    app.send(&json!({"id":"stale","method":"turn/start","params":{"threadId":id,"input":[{"type":"text","text":message}]}}));
    let stale = app.until(|m| m["id"] == "stale");
    assert!(
        stale["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("open this thread")),
        "{stale}"
    );
}

#[test]
#[ignore = "runs the pinned Codex app-server"]
fn a_slow_open_does_not_block_an_existing_conversation() {
    use std::os::unix::fs::PermissionsExt as _;
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = plugins::github();
    install(&profile);
    let folder = project(&profile, "notes");
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let first = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    let saved = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&saved, "make a saved conversation");
    app.call("thread/unsubscribe", &json!({"threadId":saved}));
    let source = app.call("thread/start", &json!({"cwd":folder}))["thread"]["id"].clone();
    app.turn(&source, "a forkable turn");
    let other = project(&profile, "plans");
    let real = which::which("codex").unwrap();
    let wrapper = profile.bin().join("codex");
    let hold = profile.folder("hold");
    std::fs::write(&hold, "").unwrap();
    std::fs::write(
        &wrapper,
        format!(
            r#"#!/bin/sh
for i in 1 2 3 4 5 6 7 8 9 10; do
    test -f '{0}' || break
    touch '{0}.waiting'
    sleep 1
done
exec '{1}' "$@"
"#,
            hold.display(),
            real.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.send(&json!({"id":"slow","method":"thread/resume","params":{"threadId":saved}}));
    let waiting = hold.with_extension("waiting");
    // Starting Codex can take over ten seconds while the other cases run.
    let started_by = std::time::Instant::now() + Duration::from_mins(1);
    while !waiting.exists() {
        assert!(std::time::Instant::now() < started_by);
        std::thread::sleep(Duration::from_millis(20));
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    app.send(&json!({"id":"fork","method":"thread/fork","params":{
        "threadId":source,
        "config":{"mcp_servers.docs.command":"true","mcp_servers.docs.cwd":other}
    }}));
    app.send(&json!({"id":"overtake","method":"turn/start","params":{"threadId":source,"input":[{"type":"text","text":"must wait"}]}}));
    let refused =
        app.until(|msg| msg["id"] == "overtake" || msg["id"] == "fork" || msg["id"] == "slow");
    assert_eq!(refused["id"], "overtake");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("pending request")
    );
    super::withdraw(&profile, &other);
    app.send(&json!({"id":"live","method":"turn/start","params":{"threadId":first,"input":[{"type":"text","text":"still live"}]}}));
    let answer = app.until(|msg| msg["id"] == "slow" || msg["id"] == "live");
    assert!(
        std::time::Instant::now() < deadline,
        "turn stalled during preparation"
    );
    std::fs::remove_file(hold).unwrap();
    assert_eq!(answer["id"], "live");
    assert!(answer["error"].is_null(), "{answer}");
    // TJ can refuse the fork locally before Codex answers the resume.
    let first = app.until(|msg| msg["id"] == "slow" || msg["id"] == "fork");
    let (opened, fork) = if first["id"] == "slow" {
        (first, app.until(|msg| msg["id"] == "fork"))
    } else {
        (app.until(|msg| msg["id"] == "slow"), first)
    };
    assert_eq!(opened["result"]["thread"]["id"], saved, "{opened}");
    assert!(
        fork["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("tj trust")),
        "{fork}"
    );
}
