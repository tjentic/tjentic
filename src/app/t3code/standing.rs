//! Which command each of T3 Code's own tools stands for, so that a skill that names the command
//! comes before the tool too.

use serde_json::Value;

use super::SERVERS;

/// Each tool with the command its call stands for, unless [`stands_for`] says another.
const COMMANDS: [(&str, &[&str]); 12] = [
    ("ci_logs", &["gh", "run", "view"]),
    ("ci_rerun", &["gh", "run", "rerun"]),
    ("comment_on_issue", &["gh", "issue", "comment"]),
    ("create_issue", &["gh", "issue", "create"]),
    ("pull_request_create", &["gh", "pr", "create"]),
    ("pull_request_merge", &["gh", "pr", "merge"]),
    ("pull_request_read", &["gh", "pr", "view"]),
    ("pull_request_respond", &["gh", "pr", "comment"]),
    ("pull_request_review", &["gh", "pr", "review"]),
    ("pull_request_update", &["gh", "pr", "edit"]),
    ("read_issue", &["gh", "issue", "view"]),
    ("set_issue_state", &["gh", "issue", "close"]),
];

/// The states an open issue has in T3 Code.
const OPEN: [&str; 5] = ["draft", "backlog", "todo", "in progress", "in review"];

/// The commands a call to `tool` of `server` with `input` stands for.
pub(in crate::app) fn stands_for(
    server: &str,
    tool: &str,
    input: &Value,
) -> Vec<&'static [&'static str]> {
    if !SERVERS.iter().any(|own| is_server(server, own)) {
        return Vec::new();
    }
    let Some((_, command)) = COMMANDS.iter().find(|(name, _)| *name == tool) else {
        return Vec::new();
    };
    let includes = |part: &str| {
        let parts = input["include"].as_array();
        parts.is_some_and(|parts| parts.iter().any(|given| given == part))
    };
    let mut commands: Vec<&'static [&'static str]> = vec![*command];
    match tool {
        "pull_request_read" => {
            if includes("threads") || includes("comments") {
                commands.push(&["gh", "pr", "view", "--comments"]);
            }
            if includes("diff") {
                commands.push(&["gh", "pr", "diff"]);
            }
            if includes("checks") {
                commands.push(&["gh", "pr", "checks"]);
            }
        }
        "pull_request_update" => {
            if input["ready"] == true {
                commands.push(&["gh", "pr", "ready"]);
            }
            if input["state"] == "closed" {
                commands.push(&["gh", "pr", "close"]);
            }
        }
        "set_issue_state" => {
            let state = input["state"].as_str().unwrap_or_default();
            if OPEN.iter().any(|open| state.eq_ignore_ascii_case(open)) {
                commands = vec![&["gh", "issue", "edit"]];
            }
        }
        _ => {}
    }
    commands
}

/// Each of those tools with each name a client has for its server.
pub(in crate::app) fn tools() -> impl Iterator<Item = (String, &'static str)> {
    SERVERS.into_iter().flat_map(|server| {
        [server.to_owned(), plain(server)]
            .into_iter()
            .flat_map(|server| COMMANDS.map(|(tool, _)| (server.clone(), tool)))
    })
}

/// Whether `named` is how a client writes `own`.
fn is_server(named: &str, own: &str) -> bool {
    named == own || named == plain(own)
}

/// A server's name as Codex
/// [writes it](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/codex-mcp/src/mcp/mod.rs#L651).
fn plain(server: &str) -> String {
    server.replace('-', "_")
}

#[cfg(test)]
mod tests;
