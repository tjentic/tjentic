use std::{collections::HashMap, path::Path};

use anyhow::{Result, bail};
use chrono::DateTime;
use clap::Args;
use serde_json::{Value, json};
use tj_listener::{
    Uuid,
    domain::session::{Handle, Processes, Session, State},
    history::{Conversation, Query},
    processes::Table,
    sqlite::Store,
    workspace::Workspace,
};

use super::sessions::Profiles;

#[derive(Args)]
pub(crate) struct Recover {
    /// Text from the conversation.
    query: Option<String>,
    /// Search every project instead of the current one.
    #[arg(long)]
    all: bool,
    #[arg(long, default_value_t = 20)]
    limit: usize,
    /// Print structured results.
    #[arg(long)]
    json: bool,
    /// Print the saved conversation with this exact id as JSON.
    #[arg(long, conflicts_with_all = ["query", "all", "json"])]
    resolve: Option<Uuid>,
    #[command(flatten)]
    profiles: Profiles,
}

fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Whether the session's last TJ terminal stopped without recording its end, as after shutdown.
fn interrupted(store: &Store, session: &Session, processes: &impl Processes) -> Result<bool> {
    let (Some(id), Some(wrapper)) = (session.launch(), session.wrapper()) else {
        return Ok(false);
    };
    let Some(launch) = store.launch(id)? else {
        return Ok(false);
    };
    Ok(launch.state() == &State::Active && launch.is_open() && !wrapper.is_running(processes)?)
}

fn row(conversation: &Conversation, session: Option<&Session>, interrupted: bool) -> Value {
    let handle = conversation.handle();
    json!({
        "provider": handle.host().as_str(),
        "id": handle.id(),
        "cwd": conversation.directory(),
        "title": conversation.title(),
        "updated_at": conversation.updated_at().timestamp(),
        "directory_exists": conversation.directory().is_dir(),
        "interrupted": interrupted,
        "links": session.map_or_else(Vec::new, |s| s.links().iter().map(|link| json!({
            "item": link.item().to_string(), "role": link.role().as_str(),
        })).collect()),
    })
}

fn show(rows: &[Value]) {
    if rows.is_empty() {
        println!("No matching Claude or Codex sessions.");
        return;
    }
    for row in rows {
        let when = row["updated_at"]
            .as_i64()
            .and_then(|s| DateTime::from_timestamp(s, 0))
            .map(|t| t.format("%Y-%m-%d %H:%MZ").to_string())
            .unwrap_or_default();
        let title = printable(row["title"].as_str().unwrap_or_default());
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(120).collect();
        let mut notes = String::new();
        if row["directory_exists"] != true {
            notes.push_str(" [directory missing]");
        }
        if row["interrupted"] == true {
            notes.push_str(" [interrupted]");
        }
        let items: Vec<&str> = row["links"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|link| link["item"].as_str())
            .collect();
        if !items.is_empty() {
            notes.push_str(" [");
            notes.push_str(&items.join(", "));
            notes.push(']');
        }
        println!(
            "{:<6} {}  {when}  {}\n  {}{notes}",
            row["provider"].as_str().unwrap_or_default(),
            row["id"].as_str().unwrap_or_default(),
            if title.is_empty() {
                "(untitled)"
            } else {
                &title
            },
            printable(row["cwd"].as_str().unwrap_or_default()),
        );
    }
    println!("\nResume one with: tj recover --resume SESSION_ID");
}

fn resolve(profiles: &Profiles, id: Uuid) -> Result<Value> {
    // Each host assigns its own UUIDs, so the first host that has the id owns it.
    if let Some(conversation) = profiles.claude().find(id)? {
        return Ok(row(&conversation, None, false));
    }
    if let Some(mut server) = profiles.codex()?
        && let Some(conversation) = server.find(id)?
    {
        return Ok(row(&conversation, None, false));
    }
    bail!("No saved Claude or Codex conversation matches {id}.")
}

pub(crate) fn run(state: &Path, args: &Recover, directory: &Path) -> Result<()> {
    if let Some(id) = args.resolve {
        println!("{}", resolve(&args.profiles, id)?);
        return Ok(());
    }
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    let query = args.query.as_deref().and_then(Query::new);
    let scope = if args.all {
        None
    } else {
        Some(Workspace::discover(directory)?)
    };
    let within = |conversation: &Conversation| {
        scope
            .as_ref()
            .is_none_or(|w| w.contains(conversation.directory()))
    };
    let mut conversations: Vec<Conversation> = args
        .profiles
        .claude()
        .conversations(query.as_ref())?
        .into_iter()
        .filter(|c| within(c))
        .collect();
    // Claude's results still help when Codex cannot answer.
    let codex = args.profiles.codex().and_then(|server| match server {
        Some(mut server) => Ok(Some(server.conversations(
            query.as_ref(),
            args.limit,
            within,
        )?)),
        None => Ok(None),
    });
    match codex {
        Ok(Some(found)) => conversations.extend(found),
        Ok(None) => eprintln!("tj: Codex is not installed; listing Claude conversations only."),
        Err(error) => {
            eprintln!("tj: Codex history is unavailable ({error:#}); listing Claude only.");
        }
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at()));
    conversations.truncate(args.limit);
    let store = Store::open(state)?;
    let recorded: HashMap<Handle, Session> = store
        .sessions()?
        .into_iter()
        .map(|session| (session.handle(), session))
        .collect();
    let mut rows = Vec::new();
    for conversation in &conversations {
        let session = recorded.get(&conversation.handle());
        let stopped = match session {
            Some(session) => interrupted(&store, session, &Table)?,
            None => false,
        };
        rows.push(row(conversation, session, stopped));
    }
    if args.json {
        println!("{}", Value::Array(rows));
    } else {
        show(&rows);
    }
    Ok(())
}
