//! A stand-in for T3 Code, with two tool servers. Codex, TJ and the store are real.
use super::{App, Model, Profile, install, launch, project};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use tj::sqlite::Store;

fn tools() -> Value {
    let names = [
        "delegate_task",
        "create_threads",
        "t3_thread_launch",
        "t3_thread_configure",
        "schedule_task",
    ];
    json!({"tools":names.map(|name| json!({"name":name,"inputSchema":{"type":"object","properties":{}},"description":name}))})
}

fn reply(mut stream: TcpStream, calls: &Sender<Value>) {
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
        "tools/call" => {
            let value = match msg["params"]["name"].as_str().unwrap() {
                "orchestrator_capabilities" => {
                    json!({"inheritedProviderInstanceId":"my-codex","providers":[
                    {"driverKind":"codex","providerInstanceId":"other-codex","models":[]},
                    {"driverKind":"codex","providerInstanceId":"my-codex","models":[{"id":"gpt-6.3-astra","options":[{"id":"reasoningEffort","values":["high","xhigh"]}]}]}]})
                }
                "t3_thread_launch" => {
                    calls.send(msg["params"]["arguments"].clone()).unwrap();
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            reply(stream, &tx);
        }
    });
    let server = json!({"url":url,"http_headers":{"Authorization":"Bearer fixture"}});
    (
        json!({"mcp_servers.t3-code":server,"mcp_servers.t3-code-direct":server,
        "shell_environment_policy.set.T3CODE_THREAD_ID":"sender"}),
        rx,
    )
}

#[test]
#[ignore = "runs the pinned Codex app-server with a T3 Code stand-in"]
fn a_handoff_uses_the_senders_provider_and_only_one_chat_takes_the_item() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let github = launch::skills_github();
    install(&profile);
    let folder = project(&profile, "notes");
    let (mut config, opened) = endpoint();
    let mut app = App::start(&profile, &github, "codex", &folder, &["app-server"]);
    app.initialize();
    let sender = app.call(
        "thread/start",
        &json!({"cwd":folder,"config":config,"approvalPolicy":"never","sandbox":"workspace-write"}),
    )["thread"]["id"]
        .clone();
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
    let result = profile
        .command(profile.folder("program/tj"))
        .current_dir(&folder)
        .env("CODEX_THREAD_ID", sender.as_str().unwrap())
        .env("T3CODE_THREAD_ID", "sender")
        .args([
            "handoff",
            "Check the sender",
            "--title",
            "Check sender",
            "--lane",
            "L1",
            "--reason",
            "Shared session behaviour",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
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
    app.turn(&recipient, &attributed);
    let state = crate::state(&profile.folder(""));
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
