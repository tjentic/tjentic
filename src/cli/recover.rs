use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use clap::Args;
use easy_ext::ext;
use serde_json::json;
use tj::{
    domain::client::Client,
    environment::terminal::recover::{self, Candidate},
    session::startup::Opening,
};
use uuid::Uuid;

use super::{Invocation, arguments::GitHubApi, codex};

/// `tj recover`: resume a session by its ID, or list conversations newest first, or search their
/// text: the current folder's project's, or with `--all` every project's. Outside Git, the
/// project is the current folder and every folder under it.
#[derive(Args)]
pub(crate) struct Recover {
    /// The session to resume, by its ID, in its own client and the folder it was recorded in.
    #[arg(value_name = "SESSION_ID", conflicts_with_all = ["search", "limit", "json", "all"])]
    session: Option<String>,
    /// List recoverable sessions from every project, whatever folder this runs from.
    #[arg(long)]
    all: bool,
    /// List only the conversations whose text holds this.
    #[arg(long, value_name = "TEXT")]
    search: Option<String>,
    /// How many conversations to list at most.
    #[arg(long, default_value_t = 20)]
    limit: usize,
    /// Print structured results.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    api: GitHubApi,
}

/// Text shown on a terminal.
#[ext(StrExt)]
impl str {
    /// The text with control characters replaced by spaces, so it cannot move the cursor.
    fn printable(&self) -> String {
        self.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    }
}

/// Print `candidate` as two lines.
fn show(candidate: &Candidate) {
    let when = DateTime::from_timestamp(candidate.updated_at, 0)
        .map_or_default(|t| t.format("%Y-%m-%d %H:%MZ").to_string());
    let title = candidate.title.printable();
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(120).collect();
    let mut notes = String::new();
    if !candidate.directory_exists {
        notes.push_str(" [directory missing]");
    }
    if candidate.interrupted {
        notes.push_str(" [interrupted]");
    }
    if !candidate.links.is_empty() {
        let items: Vec<&str> = candidate
            .links
            .iter()
            .map(|link| link.item.as_str())
            .collect();
        notes.push_str(" [");
        notes.push_str(&items.join(", "));
        notes.push(']');
    }
    println!(
        "{:<6} {}  {when}  {}\n  {}{notes}",
        candidate.provider,
        candidate.id,
        if title.is_empty() {
            "(untitled)"
        } else {
            &title
        },
        candidate.cwd.to_string_lossy().printable(),
    );
}

pub(crate) fn run(args: &Recover, invocation: &Invocation) -> Result<ExitCode> {
    if let Some(session) = &args.session {
        return resume(session, invocation, &args.api);
    }
    list(args, invocation)?;
    Ok(ExitCode::SUCCESS)
}

/// Resume the session `text` names: its client is found from whichever history holds it, and
/// it reopens in the folder that history recorded. A session whose folder is gone, or that a
/// live process holds, is refused, saying why.
fn resume(text: &str, invocation: &Invocation, api: &GitHubApi) -> Result<ExitCode> {
    let id = Uuid::parse_str(text)
        .with_context(|| format!("{text} is not a session ID, which is a UUID"))?;
    let conversation = recover::saved(id, None, &invocation.folders)?;
    let handle = conversation.handle();
    let opening = Opening::resume(conversation);
    match handle.client() {
        Client::Claude => super::claude(invocation, opening, api),
        Client::Codex => codex::run(invocation, opening, api),
    }
}

/// List the scope's conversations, or those whose text holds the search.
fn list(args: &Recover, invocation: &Invocation) -> Result<()> {
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    // Without --all, the scope is the project, or outside Git the current folder and below.
    let scope = if args.all {
        None
    } else {
        Some(invocation.directory()?)
    };
    let candidates = recover::list(
        scope,
        args.search.as_deref(),
        args.limit,
        &invocation.folders,
    )?;
    if args.json {
        println!("{}", json!(candidates));
    } else if candidates.is_empty() {
        println!("No matching Claude or Codex sessions.");
    } else {
        for candidate in &candidates {
            show(candidate);
        }
        println!("\nResume one with tj recover SESSION_ID.");
    }
    Ok(())
}
