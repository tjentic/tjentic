//! T3 Code thread identity and activity. A quiet thread is still open until settled or archived.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

use serde::Deserialize;

use crate::{command::Group, domain::session::Terminal, session::presence::Presence};

pub(super) const SESSION_VARIABLES: [&str; 2] = ["T3CODE_THREAD_ID", "T3CODE_CLI_PATH"];

const HOST: &str = "t3";

pub(crate) fn current() -> Option<Terminal> {
    let id = std::env::var("T3CODE_THREAD_ID")
        .ok()
        .filter(|id| !id.is_empty())?;
    Some(Terminal::new(HOST, Some(&id)).expect("t3 is a valid host name"))
}

#[derive(Deserialize)]
struct Reply {
    thread: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    thread_id: String,
    archived: bool,
    settled: bool,
    // A missing field is not evidence that the thread has no active run.
    #[serde(deserialize_with = "Option::deserialize")]
    active_run_id: Option<String>,
}

/// Only a matching reply from the host can release an item. Never use a title, branch or
/// shared pull request to infer which thread owns a conversation.
pub(crate) fn presence(host: &Terminal) -> Option<Presence> {
    (host.kind() == HOST).then(|| host.id().and_then(lookup).unwrap_or(Presence::Unknown))
}

fn lookup(id: &str) -> Option<Presence> {
    if id.is_empty() || id.starts_with('-') {
        return None;
    }
    // Outside an app thread use the launcher installed by T3 Code, never a repository's PATH.
    let path = match std::env::var_os("T3CODE_CLI_PATH") {
        Some(path) => PathBuf::from(path),
        None => std::env::home_dir()?
            .join(".t3/bin")
            .join(format!("t3{}", std::env::consts::EXE_SUFFIX)),
    };
    if !path.is_absolute() {
        return None;
    }
    let mut command = Command::new(path);
    command
        .args(["thread", "show", id, "--messages", "0", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = Group::new(command)
        .spawn()
        .ok()?
        .output_until(Duration::from_secs(5), &AtomicBool::new(false))
        .ok()??;
    if !output.status.success() {
        return None;
    }
    let thread = serde_json::from_slice::<Reply>(&output.stdout).ok()?.thread;
    if thread.thread_id != id {
        return None;
    }
    Some(
        if thread.active_run_id.is_none() && (thread.settled || thread.archived) {
            Presence::Closed
        } else {
            Presence::Running
        },
    )
}
