//! Handoffs from and to chats of the pinned Claude Code, through the same T3 Code stand-in.

use super::{App, Model, Profile, endpoint, fail_commits, install, judged, plugins, project};
use crate::local_github::GitHub;
use serde_json::{Value, json};
use std::{
    env, fs, iter, os::unix::fs::PermissionsExt as _, path::Path, sync::mpsc::Receiver,
    time::Duration,
};
use tj::{domain::session::Handle, sqlite::Store};
use uuid::Uuid;

/// A user of T3 Code with Claude chats in one project.
struct Host {
    profile: Profile,
    github: GitHub,
    folder: std::path::PathBuf,
}

impl Host {
    fn new(model: &Model) -> Self {
        let profile = Profile::new(model);
        install(&profile);
        let folder = project(&profile, "notes");
        Self {
            profile,
            github: plugins::github(),
            folder,
        }
    }

    /// The chat `id` in T3 thread `thread`, opened with `flag`, which can use T3 Code's tools.
    fn chat(&self, flag: &str, id: Uuid, thread: &str) -> (App, Receiver<Value>) {
        let (config, opened) = endpoint();
        let server = &config["mcp_servers.t3-code"];
        let servers = json!({"mcpServers":{"t3-code":{
            "type":"http","url":server["url"],"headers":server["http_headers"]}}});
        let program = self.profile.folder("program/tj-claude");
        let mut command = self.profile.command(program);
        command
            .current_dir(&self.folder)
            .env("TJ_TEST_GITHUB_API", self.github.api().as_str())
            .env("T3CODE_THREAD_ID", thread)
            .args(["-p", "--input-format", "stream-json", "--verbose"])
            .args(["--output-format", "stream-json"])
            .args([flag, &id.to_string()])
            .args(["--mcp-config", &servers.to_string()]);
        (App::run(command), opened)
    }

    /// Hand off from the chat `sender`, with `programs` first on `PATH`, and return the transfer.
    fn handoff(&self, sender: Uuid, programs: Option<&Path>) -> Uuid {
        let task = ["Check the sender", "--title", "Check sender"];
        self.offer(sender, programs, &task)
    }

    /// Hand off to the closed chat `to`, as [`Self::handoff`] does to a new one.
    fn handoff_to(&self, sender: Uuid, to: Uuid) -> Uuid {
        let to = to.to_string();
        let task = ["Go on there", "--title", "Go on", "--to", &to];
        self.offer(sender, None, &task)
    }

    fn offer(&self, sender: Uuid, programs: Option<&Path>, task: &[&str]) -> Uuid {
        let offer = || {
            let mut command = self.profile.command(self.profile.folder("program/tj"));
            if let Some(programs) = programs {
                let path = command
                    .get_envs()
                    .find_map(|(name, value)| (name == "PATH").then_some(value).flatten())
                    .map(ToOwned::to_owned)
                    .unwrap();
                let path = [programs.to_path_buf()]
                    .into_iter()
                    .chain(env::split_paths(&path));
                command.env("PATH", env::join_paths(path).unwrap());
            }
            command
                .current_dir(&self.folder)
                .env("CLAUDE_CODE_SESSION_ID", sender.to_string())
                .env("CLAUDECODE", "1")
                .env("T3CODE_THREAD_ID", "sender")
                .arg("handoff")
                .args(task);
            command
        };
        let result = judged(offer).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
        receipt["transfer"].as_str().unwrap().parse().unwrap()
    }

    fn cancel(&self, sender: Uuid, transfer: Uuid) {
        let result = self
            .profile
            .command(self.profile.folder("program/tj"))
            .current_dir(&self.folder)
            .env("CLAUDE_CODE_SESSION_ID", sender.to_string())
            .env("CLAUDECODE", "1")
            .args(["handoff", "--cancel", &transfer.to_string()])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }

    fn receiver(&self, transfer: Uuid) -> Option<Uuid> {
        let state = crate::state(&self.profile.folder(""));
        let transfer = transfer.to_string().parse().unwrap();
        let handoff = Store::open(&state).unwrap().handoff(transfer).unwrap();
        let receiver = handoff.unwrap().transfer.receiver();
        receiver.map(Handle::native_id)
    }
}

/// Send `prompt` and return how the turn ended.
pub(super) fn turn(app: &mut App, id: impl serde::Serialize, prompt: &str) -> Value {
    app.send(
        &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
        "message":{"role":"user","content":prompt}}),
    );
    app.until(|message| message["type"] == "result")
}

/// A `claude` that only says its account is at the limit of Fable, and a `codex` that says its own
/// has room.
fn at_limit(folder: &Path) {
    let limits = json!([{"percent":100,"resets_at":"2099-12-30T12:00:00+00:00",
        "scope":{"model":{"display_name":"Fable"}}}]);
    let answer = json!({"type":"control_response","response":{"subtype":"success",
        "response":{"rate_limits":{"limits":limits,"extra_usage":{"is_enabled":false}}}}});
    fs::create_dir_all(folder).unwrap();
    crate::stand_in("app_server", &folder.join("codex"));
    fs::write(folder.join("usage.json"), format!("{answer}\n")).unwrap();
    let claude = folder.join("claude");
    let script = format!("#!/bin/sh\ncat '{}'\n", folder.join("usage.json").display());
    fs::write(&claude, script).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_claude_chat_hands_off_to_codex_while_its_own_model_is_at_its_limit() {
    let model = Model::start();
    let host = Host::new(&model);
    let sender = Uuid::new_v4();
    let (mut app, opened) = host.chat("--session-id", sender, "sender");
    assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
    let limited = host.profile.folder("limited/bin");
    at_limit(&limited);

    host.handoff(sender, Some(&limited));

    let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(launch["modelSelection"]["instanceId"], "my-codex");
}

/// What keeps a Claude chat from accepting the handoff its first message carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// The model refuses the turn, and the user goes on in the same process.
    Model,
    /// The model refuses the turn, and the app starts Claude again for the next one.
    ModelThenRestart,
    /// TJ can't record that Claude started, which ends the chat until it reopens.
    Store,
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_claude_chat_takes_a_handoff_it_already_has_with_its_next_turn() {
    for fault in [Fault::Model, Fault::ModelThenRestart, Fault::Store] {
        let model = Model::start();
        let host = Host::new(&model);
        let sender = Uuid::new_v4();
        let (mut app, opened) = host.chat("--session-id", sender, "sender");
        assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
        let transfer = host.handoff(sender, None);
        let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
        let assignment = launch["message"].as_str().unwrap();
        let id = Uuid::new_v4();
        let (mut chat, _) = host.chat("--session-id", id, "new-thread");
        let failing = (fault == Fault::Store).then(|| fail_commits(&host.profile));
        if fault != Fault::Store {
            model.refuse(Some(assignment));
        }

        let failed = turn(&mut chat, id, assignment);
        assert_eq!(failed["is_error"], true, "{fault:?}: {failed}");
        assert_eq!(host.receiver(transfer), None, "{fault:?}");
        if let Some(failing) = failing {
            fs::remove_file(failing).unwrap();
        }
        model.refuse(None);
        if fault != Fault::Model {
            drop(chat);
            chat = host.chat("--resume", id, "new-thread").0;
        }

        let next = turn(&mut chat, id, "continue");
        assert_eq!(next["is_error"], false, "{fault:?}: {next}");
        assert_eq!(host.receiver(transfer), Some(id), "{fault:?}");
    }
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_message_sent_before_claude_starts_on_a_handoff_waits_for_it() {
    for refused in [false, true] {
        let model = Model::start();
        let host = Host::new(&model);
        let sender = Uuid::new_v4();
        let (mut app, opened) = host.chat("--session-id", sender, "sender");
        assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
        let transfer = host.handoff(sender, None);
        let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
        let assignment = launch["message"].as_str().unwrap();
        let id = Uuid::new_v4();
        let (mut chat, _) = host.chat("--session-id", id, "new-thread");
        if refused {
            model.refuse_until(assignment, "and one remark");
        }

        let withdrawn = Uuid::new_v4();
        for (prompt, uuid) in [
            (assignment, Uuid::new_v4()),
            ("and one mistake", withdrawn),
            ("and one remark", Uuid::new_v4()),
        ] {
            chat.send(
                &json!({"type":"user","session_id":id,"parent_tool_use_id":null,"uuid":uuid,
                "message":{"role":"user","content":prompt}}),
            );
        }
        chat.send(&json!({"type":"control_request","request_id":"withdraw",
            "request":{"subtype":"cancel_async_message","message_uuid":withdrawn}}));

        let withdraw = chat.until(|message| message["type"] == "control_response");
        let answer = &withdraw["response"];
        assert_eq!(answer["request_id"], "withdraw", "{withdraw}");
        assert_eq!(answer["subtype"], "success", "{withdraw}");
        assert_eq!(answer["response"]["cancelled"], true, "{withdraw}");
        let first = chat.until(|message| message["type"] == "result");
        assert_eq!(first["is_error"], refused, "{first}");
        let next = chat.until(|message| message["type"] == "result");
        assert_eq!(next["is_error"], false, "{next}");
        assert!(model.request_with("and one remark").is_some());
        assert!(model.request_with("and one mistake").is_none());
        assert_eq!(host.receiver(transfer), Some(id), "refused: {refused}");
    }
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_handoff_withdrawn_before_claude_starts_on_it_frees_the_chat_and_the_work() {
    for (request, unrecorded, identified) in [
        ("cancel_async_message", false, true),
        ("cancel_async_message", true, true),
        ("interrupt", false, true),
        // An app needn't give its messages UUIDs.
        ("interrupt", false, false),
    ] {
        let model = Model::start();
        let host = Host::new(&model);
        let sender = Uuid::new_v4();
        let (mut app, opened) = host.chat("--session-id", sender, "sender");
        assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
        let transfer = host.handoff(sender, None);
        let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
        let assignment = launch["message"].as_str().unwrap();
        let id = Uuid::new_v4();
        let claude = read_the_withdrawal_too(&host.profile);
        let (mut chat, _) = host.chat("--session-id", id, "new-thread");

        let failing = unrecorded.then(|| fail_commits(&host.profile));
        if let Some(failing) = &failing {
            fs::write(failing, "\"Assignment\"\n").unwrap();
        }

        let withdrawn = Uuid::new_v4();
        let held = Uuid::new_v4();
        let sent = [(assignment, withdrawn), ("and one mistake", held)];
        let sent = &sent[..if request == "interrupt" { 2 } else { 1 }];
        for (prompt, uuid) in sent {
            let mut message = json!({"type":"user","session_id":id,"parent_tool_use_id":null,
                "message":{"role":"user","content":prompt}});
            if identified {
                message["uuid"] = json!(uuid);
            }
            chat.send(&message);
        }
        chat.send(&json!({"type":"control_request","request_id":"withdraw",
            "request":{"subtype":request,"message_uuid":withdrawn,"cancel_queued":true}}));
        if request == "interrupt" {
            let receipt = chat.until(|message| message["type"] == "control_response");
            let cancelled = &receipt["response"]["response"]["cancelled"];
            if identified {
                assert_eq!(*cancelled, json!([withdrawn, held]), "{receipt}");
            } else {
                assert_eq!(cancelled.as_array().map(Vec::len), Some(2), "{receipt}");
            }
        }

        let next = turn(&mut chat, id, "something else");
        assert_eq!(next["is_error"], false, "{request}: {next}");
        assert!(model.request_with("something else").is_some(), "{request}");
        for (prompt, _) in sent {
            assert!(model.request_with(prompt).is_none(), "{request}: {prompt}");
        }
        if let Some(failing) = failing {
            fs::remove_file(failing).unwrap();
        }
        fs::remove_file(claude).unwrap();
        drop(chat);
        let (mut chat, _) = host.chat("--resume", id, "new-thread");
        assert_eq!(turn(&mut chat, id, "continue")["is_error"], false);
        assert_eq!(host.receiver(transfer), None, "{request}");
        let other = Uuid::new_v4();
        let (mut taker, _) = host.chat("--session-id", other, "other-thread");
        assert_eq!(turn(&mut taker, other, assignment)["is_error"], false);
        assert_eq!(host.receiver(transfer), Some(other), "{request}");
    }
}

/// Put a `claude` first on `PATH` that runs `chat` in place of the pinned one, `$claude`, for each
/// chat until it is removed.
fn replace_claude(profile: &Profile, chat: &str) -> std::path::PathBuf {
    let claude = profile.bin().join("claude");
    assert!(!claude.exists());
    let real = which::which("claude").unwrap();
    let script = format!(
        "#!/bin/sh\nclaude='{}'\ncase \"$*\" in *stream-json*) ;; *) exec \"$claude\" \"$@\" ;; esac\n{chat}\n",
        real.display()
    );
    fs::write(&claude, script).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    claude
}

/// Have each chat of the `claude` returned, until it is removed, read a handoff together with the
/// request after it. Claude would otherwise start on the handoff first on a busy computer.
fn read_the_withdrawal_too(profile: &Profile) -> std::path::PathBuf {
    replace_claude(
        profile,
        // TJ's own request to initialize the chat comes before both.
        r#"IFS= read -r initialize; IFS= read -r handoff; IFS= read -r withdrawal
{ printf '%s\n' "$initialize" "$handoff" "$withdrawal"; cat; } | "$claude" "$@""#,
    )
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_withdrawal_tj_could_not_record_is_recorded_before_the_next_turn() {
    let model = Model::start();
    let host = Host::new(&model);
    let sender = Uuid::new_v4();
    let (mut app, opened) = host.chat("--session-id", sender, "sender");
    assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
    let kept = host.handoff(sender, None);
    let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
    let assignment = launch["message"].as_str().unwrap();
    let id = Uuid::new_v4();
    let (mut chat, _) = host.chat("--session-id", id, "new-thread");
    // The chat has this one, though Claude couldn't answer it.
    model.refuse(Some(assignment));
    assert_eq!(turn(&mut chat, id, assignment)["is_error"], true);
    model.refuse(None);
    drop(chat);
    let withdrawn = host.handoff_to(sender, id);
    let sent = next_message(&opened);
    read_the_withdrawal_too(&host.profile);
    let (mut chat, _) = host.chat("--resume", id, "new-thread");
    let failing = fail_commits(&host.profile);
    fs::write(&failing, "\"Assignment\"\n").unwrap();
    let uuid = Uuid::new_v4();
    chat.send(
        &json!({"type":"user","session_id":id,"parent_tool_use_id":null,"uuid":uuid,
        "message":{"role":"user","content":sent}}),
    );
    chat.send(&json!({"type":"control_request","request_id":"withdraw",
        "request":{"subtype":"cancel_async_message","message_uuid":uuid}}));
    chat.until(|message| message["command_uuid"] == json!(uuid) && message["state"] == "cancelled");
    fs::remove_file(failing).unwrap();

    let next = turn(&mut chat, id, "continue");

    assert_eq!(next["is_error"], false, "{next}");
    assert_eq!(host.receiver(kept), Some(id));
    assert_eq!(host.receiver(withdrawn), None);
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_chat_killed_before_claude_reads_its_handoff_reopens_without_it() {
    let model = Model::start();
    let host = Host::new(&model);
    let sender = Uuid::new_v4();
    let (mut app, opened) = host.chat("--session-id", sender, "sender");
    assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
    let id = Uuid::new_v4();
    let (mut chat, _) = host.chat("--session-id", id, "new-thread");
    assert_eq!(turn(&mut chat, id, "hello")["is_error"], false);
    drop(chat);
    let transfer = host.handoff_to(sender, id);
    let sent = next_message(&opened);
    let stalled = host.profile.folder("got");
    let claude = replace_claude(
        &host.profile,
        &format!("exec cat > '{}'", stalled.display()),
    );
    let (mut chat, _) = host.chat("--resume", id, "new-thread");
    chat.send(
        &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
        "message":{"role":"user","content":sent}}),
    );
    crate::claude::eventually("the handoff never reached Claude", || {
        fs::read_to_string(&stalled).is_ok_and(|got| got.contains(&transfer.to_string()))
    });
    chat.child.kill().unwrap();
    drop(chat);
    fs::remove_file(claude).unwrap();

    let (mut chat, _) = host.chat("--resume", id, "new-thread");
    let next = turn(&mut chat, id, "something else");

    assert_eq!(next["is_error"], false, "{next}");
    assert_eq!(host.receiver(transfer), None);
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_chat_that_ends_says_claude_never_got_the_messages_tj_held() {
    // TJ can't record that Claude started, or can't take the handoff again after a failed turn.
    for (refused, held) in [
        (false, ["and one remark", "and one mistake"].as_slice()),
        (true, &["and one remark", "and one mistake"]),
        (true, &["and one remark"]),
    ] {
        let model = Model::start();
        let host = Host::new(&model);
        let sender = Uuid::new_v4();
        let (mut app, opened) = host.chat("--session-id", sender, "sender");
        assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
        host.handoff(sender, None);
        let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
        let assignment = launch["message"].as_str().unwrap();
        let id = Uuid::new_v4();
        let (mut chat, _) = host.chat("--session-id", id, "new-thread");
        let failing = fail_commits(&host.profile);
        if refused {
            model.refuse(Some(assignment));
            // From the second time the chat takes the handoff on.
            fs::write(failing.with_extension("next"), "\"Handoff\"\n").unwrap();
            fs::remove_file(failing).unwrap();
        }

        for prompt in [assignment].iter().chain(held) {
            chat.send(
                &json!({"type":"user","session_id":id,"parent_tool_use_id":null,
                "message":{"role":"user","content":prompt}}),
            );
        }

        if refused {
            let first = chat.until(|message| message["type"] == "result");
            assert_eq!(first["is_error"], true, "{first}");
        }
        let ended = chat.until(|message| message["type"] == "result");
        let why = ended["result"].as_str().unwrap();
        assert!(why.contains("store is locked"), "{ended}");
        assert!(
            why.contains("Claude never got what you sent since"),
            "{ended}"
        );
        for prompt in held {
            assert!(model.request_with(prompt).is_none(), "{prompt}");
        }
    }
}

/// The next message T3 Code was given for a chat.
fn next_message(opened: &Receiver<Value>) -> String {
    iter::from_fn(|| opened.recv_timeout(Duration::from_secs(2)).ok())
        .find_map(|call| call["message"].as_str().map(str::to_owned))
        .expect("a message within its time")
}

/// Who has the work of a handoff once the chat it was opened for couldn't answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Since {
    Taken,
    Cancelled,
}

#[test]
#[ignore = "runs the pinned Claude Code with a T3 Code stand-in"]
fn a_claude_chat_is_told_once_that_its_unanswered_handoff_is_no_longer_its_own() {
    for (since, restarted) in [
        (Since::Taken, true),
        (Since::Taken, false),
        (Since::Cancelled, true),
    ] {
        let model = Model::start();
        let host = Host::new(&model);
        let sender = Uuid::new_v4();
        let (mut app, opened) = host.chat("--session-id", sender, "sender");
        assert_eq!(turn(&mut app, sender, "sender ready")["is_error"], false);
        let transfer = host.handoff(sender, None);
        let launch = opened.recv_timeout(Duration::from_secs(2)).unwrap();
        let assignment = launch["message"].as_str().unwrap();
        let id = Uuid::new_v4();
        let (mut chat, _) = host.chat("--session-id", id, "new-thread");
        model.refuse(Some(assignment));
        assert_eq!(turn(&mut chat, id, assignment)["is_error"], true);
        model.refuse(None);
        let other = Uuid::new_v4();
        let receiver = match since {
            Since::Taken => {
                let (mut chat, _) = host.chat("--session-id", other, "other-thread");
                assert_eq!(turn(&mut chat, other, assignment)["is_error"], false);
                Some(other)
            }
            Since::Cancelled => {
                host.cancel(sender, transfer);
                None
            }
        };
        assert_eq!(host.receiver(transfer), receiver);
        if restarted {
            drop(chat);
            chat = host.chat("--resume", id, "new-thread").0;
        }

        let refused = turn(&mut chat, id, "continue");

        let why = refused["result"].as_str().unwrap();
        assert!(
            why.contains(match since {
                Since::Taken => "another chat has taken",
                Since::Cancelled => "was cancelled",
            }),
            "{since:?}: {refused}"
        );
        drop(chat);
        let (mut chat, _) = host.chat("--resume", id, "new-thread");
        let next = turn(&mut chat, id, "something else");
        assert_eq!(next["is_error"], false, "{since:?}: {next}");
        assert_eq!(host.receiver(transfer), receiver, "{since:?}");
    }
}
