use std::{collections::HashMap, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use clap::Args;
use easy_ext::ext;
use serde::Serialize;
use serde_json::json;
use tj::{
    domain::{
        client::Client,
        session::{Conversation as Opened, Handle, Session},
    },
    history::{Conversation, Profiles, Query},
    processes::Table,
    sqlite::Store,
    workspace::Workspace,
};
use uuid::Uuid;

use super::{Invocation, arguments::GitHubApi, codex, launch::Opening};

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

#[derive(Serialize)]
struct Link {
    item: String,
    role: String,
}

/// A saved conversation `tj recover` offers, with what TJ recorded about it.
#[derive(Serialize)]
struct Candidate {
    provider: &'static str,
    id: Uuid,
    cwd: PathBuf,
    title: String,
    updated_at: i64,
    directory_exists: bool,
    /// Its last TJ terminal stopped without recording its end, as after a shutdown.
    interrupted: bool,
    links: Vec<Link>,
}

impl Candidate {
    fn new(conversation: &Conversation, session: Option<&Session>, interrupted: bool) -> Self {
        let handle = conversation.handle();
        Self {
            provider: handle.client().as_str(),
            id: handle.native_id(),
            cwd: conversation.directory().to_path_buf(),
            title: conversation.title().to_owned(),
            updated_at: conversation.updated_at().timestamp(),
            directory_exists: conversation.directory().is_dir(),
            interrupted,
            links: session.map_or_else(Vec::new, |s| {
                s.links()
                    .iter()
                    .map(|link| Link {
                        item: link.item().to_string(),
                        role: link.role().as_str().to_owned(),
                    })
                    .collect()
            }),
        }
    }

    fn show(&self) {
        let when = DateTime::from_timestamp(self.updated_at, 0)
            .map_or_default(|t| t.format("%Y-%m-%d %H:%MZ").to_string());
        let title = self.title.printable();
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(120).collect();
        let mut notes = String::new();
        if !self.directory_exists {
            notes.push_str(" [directory missing]");
        }
        if self.interrupted {
            notes.push_str(" [interrupted]");
        }
        if !self.links.is_empty() {
            let items: Vec<&str> = self.links.iter().map(|link| link.item.as_str()).collect();
            notes.push_str(" [");
            notes.push_str(&items.join(", "));
            notes.push(']');
        }
        println!(
            "{:<6} {}  {when}  {}\n  {}{notes}",
            self.provider,
            self.id,
            if title.is_empty() {
                "(untitled)"
            } else {
                &title
            },
            self.cwd.to_string_lossy().printable(),
        );
    }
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
    let conversation = saved(id, None, invocation)?;
    let handle = conversation.handle();
    let opening = Opening {
        conversation: Opened::Resume(handle),
        folder: conversation.directory().to_path_buf(),
        saved: Some(conversation),
        title: None,
        items: Vec::new(),
        had: Vec::new(),
        setting: None,
        prompt: None,
        transfer: None,
    };
    match handle.client() {
        Client::Claude => super::claude(invocation, opening, api),
        Client::Codex => codex::run(invocation, opening, api),
    }
}

/// The saved conversation `id`, of `client` when one is given. Refused when the folder is gone, or while a Claude Code process or a plain Codex
/// terminal has it open.
pub(super) fn saved(
    id: Uuid,
    client: Option<Client>,
    invocation: &Invocation,
) -> Result<Conversation> {
    let profiles = Profiles::new(&invocation.folders);
    let claude = profiles.claude()?;
    let in_codex = || -> Result<_> {
        Ok(match profiles.codex()? {
            Some(mut server) => server.find(id)?,
            None => None,
        })
    };
    let found = match client {
        Some(Client::Claude) => claude.find(id)?,
        Some(Client::Codex) => in_codex()?,
        None => match claude.find(id)? {
            Some(conversation) => Some(conversation),
            None => in_codex()?,
        },
    };
    let Some(conversation) = found else {
        match client {
            Some(client) => bail!("no saved {} session has the ID {id}", client.product()),
            None => bail!("no saved Claude or Codex session has the ID {id}"),
        }
    };
    let handle = conversation.handle();
    let folder = conversation.directory();
    if !folder.is_dir() {
        bail!(
            "cannot open session {id}: the folder it was recorded in, {}, is gone",
            folder.display()
        );
    }
    if handle.client() == Client::Claude
        && let Some(pid) = claude.running(id, &Table)?
    {
        bail!("cannot open session {id}: Claude Code process {pid} has it open");
    }
    // Codex records no process for a thread, so a plain `codex resume <id>` shows only in the
    // process table.
    if handle.client() == Client::Codex
        && let Some(pid) = Table.codex_holding(id)?
    {
        bail!("cannot open session {id}: Codex process {pid} has it open");
    }
    Ok(conversation)
}

/// List the scope's conversations, or those whose text holds the search.
fn list(args: &Recover, invocation: &Invocation) -> Result<()> {
    if args.limit == 0 {
        bail!("--limit must be positive");
    }
    // A blank phrase searches for nothing in particular, so it lists every conversation.
    let query = args
        .search
        .as_deref()
        .and_then(|text| Query::parse(text).ok());
    // Without --all, the scope is the project, or outside Git the current folder and below.
    let scope = if args.all {
        None
    } else {
        Some(Workspace::discover(invocation.directory()?)?)
    };
    let within = |conversation: &Conversation| {
        scope
            .as_ref()
            .is_none_or(|scope| scope.contains(conversation.directory()))
    };
    let profiles = Profiles::new(&invocation.folders);
    let mut conversations: Vec<Conversation> = profiles
        .claude()?
        .conversations(query.as_ref())?
        .into_iter()
        .filter(|c| within(c))
        .collect();
    // Claude's results still help when Codex cannot answer.
    let codex = profiles
        .codex()
        .map_err(anyhow::Error::from)
        .and_then(|server| match server {
            Some(mut server) => Ok(Some(server.conversations(
                query.as_ref(),
                args.limit,
                within,
            )?)),
            None => Ok(None),
        });
    match codex {
        Ok(Some(found)) => conversations.extend(found),
        Ok(None) => eprintln!("tj: `codex` isn't on PATH; listing Claude conversations only."),
        Err(error) => {
            eprintln!("tj: Codex history is unavailable ({error:#}); listing Claude only.");
        }
    }
    conversations.sort_by_key(|c| std::cmp::Reverse(c.updated_at()));
    conversations.truncate(args.limit);
    let mut store = Store::open(invocation.folders.state()?)?;
    let recorded: HashMap<Handle, Session> = store
        .sessions()?
        .into_iter()
        .map(|session| (session.id(), session))
        .collect();
    let mut candidates = Vec::new();
    for conversation in &conversations {
        let session = recorded.get(&conversation.handle());
        let launch = match session.and_then(Session::launch) {
            Some(id) => store.launch(id)?,
            None => None,
        };
        let interrupted = match (session, &launch) {
            (Some(session), Some(launch)) => session.is_interrupted(launch, &Table)?,
            _ => false,
        };
        candidates.push(Candidate::new(conversation, session, interrupted));
    }
    if args.json {
        println!("{}", json!(candidates));
    } else if candidates.is_empty() {
        println!("No matching Claude or Codex sessions.");
    } else {
        for candidate in &candidates {
            candidate.show();
        }
        println!("\nResume one with tj recover SESSION_ID.");
    }
    Ok(())
}
