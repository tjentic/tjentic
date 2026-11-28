use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use tj_listener::{
    Uuid,
    domain::{
        owner::Host,
        session::{
            Claim, ClaimOwner, ClaimPath, EndReason, Handle, Launch, LaunchId, Placement, Role,
            Session, State, Terminal, Title, Wrapper,
        },
        tracker::Reference,
    },
    history::{Conversation, claude, codex::AppServer},
    processes::Table,
    sqlite::Store,
    worktree::Worktree,
};

/// Where each native host keeps its saved conversations.
#[derive(Args, Clone)]
pub(crate) struct Profiles {
    /// The Claude Code profile directory.
    #[arg(long)]
    claude_profile: PathBuf,
    /// The Codex command as a JSON array; Codex history is skipped without it.
    #[arg(long)]
    codex: Option<String>,
}

impl Profiles {
    pub(crate) fn claude(&self) -> claude::Profile {
        claude::Profile::new(self.claude_profile.clone())
    }

    pub(crate) fn codex(&self) -> Result<Option<AppServer>> {
        let Some(command) = &self.codex else {
            return Ok(None);
        };
        let command: Vec<String> =
            serde_json::from_str(command).context("--codex must be a JSON array of strings")?;
        let command: Vec<OsString> = command.into_iter().map(OsString::from).collect();
        Ok(Some(AppServer::start(&command, env!("CARGO_PKG_VERSION"))?))
    }

    /// The saved conversation for an exact handle.
    pub(crate) fn find(&self, handle: Handle) -> Result<Option<Conversation>> {
        Ok(match handle.host() {
            Host::Claude => self.claude().find(handle.id())?,
            Host::Codex => match self.codex()? {
                Some(mut server) => server.find(handle.id())?,
                None => bail!("Codex is required to find Codex session {}", handle.id()),
            },
        })
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Record a TJ terminal launch and bind its native session, refusing a live duplicate.
    Open {
        #[arg(long)]
        launch_id: String,
        #[arg(long)]
        host: Host,
        /// The process that owns the terminal.
        #[arg(long)]
        wrapper_pid: u32,
        /// The native session; omitted for a new Codex session.
        #[arg(long)]
        session: Option<Uuid>,
        /// Start a new session here; without it, resume in the recorded directory.
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        item: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long)]
        terminal_kind: Option<String>,
        #[arg(long, requires = "terminal_kind")]
        terminal_id: Option<String>,
        #[command(flatten)]
        profiles: Profiles,
    },
    /// Record the native session a launch started, once its id is known.
    Bind {
        #[arg(long)]
        launch_id: String,
        #[arg(long)]
        session: Uuid,
    },
    /// Record that a launch's terminal finished: `closed` after its host ran, or
    /// `not-started` when it was refused first.
    End {
        #[arg(long)]
        launch_id: String,
        #[arg(long)]
        reason: String,
    },
    /// Link a session to a tracker item, recording a native session found outside TJ.
    Link {
        #[arg(long)]
        session: String,
        #[arg(long)]
        item: String,
        #[arg(long, default_value = Role::OWNER)]
        role: String,
        #[command(flatten)]
        profiles: Profiles,
    },
    /// Show one recorded session.
    Show { session: String },
    /// List every tracker item with linked sessions.
    Items,
    /// List the sessions linked to a tracker item.
    Linked {
        #[arg(long)]
        item: String,
    },
    /// Claim an existing directory for a session and its exact launch.
    Claim {
        #[command(flatten)]
        owner: Owner,
        #[arg(long)]
        path: PathBuf,
    },
    /// Release this owner's claim on a path.
    Release {
        #[command(flatten)]
        owner: Owner,
        #[arg(long)]
        path: PathBuf,
    },
    /// List worktrees owned by exactly this session and launch.
    Claims {
        #[command(flatten)]
        owner: Owner,
    },
    /// Import TJ Agents' Agent Store database once, after backing up the workflow database.
    Import {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
pub(crate) struct Owner {
    #[arg(long)]
    session: String,
    #[arg(long)]
    launch_id: Option<String>,
}

impl Owner {
    fn parse(&self) -> Result<ClaimOwner> {
        Ok(ClaimOwner {
            session: Handle::parse(&self.session)?,
            launch: self.launch_id.as_deref().map(LaunchId::parse).transpose()?,
        })
    }
}

fn reference_json(item: &Reference) -> Value {
    json!({
        "ref": item.to_string(), "provider": item.provider().as_str(),
        "scope": item.scope().as_str(), "native_id": item.native_id().as_str(),
    })
}

/// A lifecycle's wire fields: state name, close request, end time and end reason.
type StateFields<'a> = (
    &'static str,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<&'a str>,
);

fn state_json(state: &State) -> StateFields<'_> {
    match state {
        State::Active => ("active", None, None, None),
        State::Closing { requested_at } => ("closing", Some(*requested_at), None, None),
        State::Ended { at, reason } => ("ended", None, Some(*at), Some(reason.as_str())),
    }
}

fn terminal_json(terminal: Option<&Terminal>) -> Value {
    terminal.map_or(Value::Null, |t| json!({"kind": t.kind(), "id": t.id()}))
}

fn wrapper_json(wrapper: Option<Wrapper>) -> Value {
    wrapper.map_or(
        Value::Null,
        |w| json!({"pid": w.pid(), "started_at": w.started_at()}),
    )
}

pub(crate) fn session_json(session: &Session) -> Value {
    let (state, closing, ended, reason) = state_json(session.state());
    json!({
        "session": session.handle().to_string(), "host": session.handle().host().as_str(),
        "native_id": session.handle().id(), "cwd": session.cwd(), "worktree": session.worktree(),
        "terminal": terminal_json(session.terminal()), "wrapper": wrapper_json(session.wrapper()),
        "title": session.title().map(Title::as_str),
        "parent": session.parent().map(|p| p.to_string()),
        "launch_id": session.launch().map(LaunchId::as_str),
        "started_at": session.started_at(), "state": state, "closing_requested_at": closing,
        "ended_at": ended, "end_reason": reason,
        "links": session.links().iter().map(|link| json!({
            "item": reference_json(link.item()), "role": link.role().as_str(),
            "linked_at": link.linked_at(),
        })).collect::<Vec<_>>(),
    })
}

fn launch_json(launch: &Launch) -> Value {
    let (state, closing, ended, reason) = state_json(launch.state());
    let placement = launch.placement();
    json!({
        "launch_id": launch.id().as_str(), "host": placement.host.as_str(),
        "title": placement.title.as_ref().map(Title::as_str), "cwd": placement.cwd,
        "worktree": placement.worktree, "terminal": terminal_json(placement.terminal.as_ref()),
        "wrapper": wrapper_json(Some(launch.wrapper())),
        "item": placement.item.as_ref().map(reference_json),
        "parent": placement.parent.map(|p| p.to_string()), "created_at": launch.created_at(),
        "session": launch.session().map(|s| s.to_string()), "state": state,
        "closing_requested_at": closing, "ended_at": ended, "end_reason": reason,
        "open": launch.is_open(),
    })
}

fn claim_json(claim: &Claim) -> Value {
    json!({
        "path": claim.path().as_str(), "session": claim.owner().session.to_string(),
        "launch_id": claim.owner().launch.as_ref().map(LaunchId::as_str),
        "claimed_at": claim.claimed_at(),
    })
}

fn item(text: &str) -> Result<Reference> {
    Ok(Reference::parse(text, None)?)
}

/// Where a resumed session must open: the directory its native host recorded.
fn recorded_directory(profiles: &Profiles, handle: Handle) -> Result<PathBuf> {
    let conversation = profiles.find(handle)?.with_context(|| {
        format!(
            "No saved {} conversation matches {}.",
            handle.host().provider(),
            handle.id()
        )
    })?;
    let directory = conversation.directory().to_path_buf();
    if !directory.is_dir() {
        bail!("Recorded directory is missing: {}", directory.display());
    }
    Ok(directory)
}

fn placement(
    host: Host,
    cwd: PathBuf,
    title: Option<&str>,
    item_text: Option<&str>,
    parent: Option<&str>,
    terminal: Option<(String, Option<String>)>,
) -> Result<Placement> {
    let worktree = Worktree::discover(&cwd)
        .ok()
        .map(|tree| tree.root().to_path_buf());
    Ok(Placement {
        host,
        cwd,
        worktree,
        terminal: terminal
            .map(|(kind, id)| Terminal::new(&kind, id.as_deref()))
            .transpose()?,
        title: title.map(Title::parse).transpose()?,
        item: item_text.map(item).transpose()?,
        parent: parent.map(Handle::parse).transpose()?,
    })
}

fn canonical(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", path.display()))?;
    if !path.is_dir() {
        bail!("worktree path must be a directory");
    }
    Ok(path)
}

pub(crate) fn run(state: &Path, command: Command, now: DateTime<Utc>) -> Result<()> {
    if let Command::Import {
        from,
        dry_run: true,
    } = &command
    {
        // A preview must leave the workflow database exactly as the installed build left it.
        let mut copy = Store::snapshot(state)?;
        let report = copy.import_legacy(from, Path::new(""), true)?;
        println!("{}", json!(report));
        return Ok(());
    }
    let mut store = Store::open(state)?;
    let output = match command {
        Command::Open {
            launch_id,
            host,
            wrapper_pid,
            session,
            cwd,
            title,
            item,
            parent,
            terminal_kind,
            terminal_id,
            profiles,
        } => {
            let handle = session.map(|id| Handle::new(host, id));
            let cwd = match (cwd, handle) {
                (Some(cwd), _) => cwd,
                (None, Some(handle)) => recorded_directory(&profiles, handle)?,
                (None, None) => bail!("a new launch needs --cwd"),
            };
            if let Some(handle) = handle
                && host == Host::Claude
                && let Some(pid) = profiles.claude().running(handle.id(), &Table)?
            {
                bail!(
                    "Claude session {} is already open in process {pid}.",
                    handle.id()
                );
            }
            if let Some(handle) = handle
                && host == Host::Codex
                && let Some(pid) = Table.codex_holding(handle.id(), wrapper_pid)?
            {
                bail!(
                    "Codex session {} is already open in process {pid}.",
                    handle.id()
                );
            }
            let wrapper = Wrapper::running(wrapper_pid, &Table)?
                .with_context(|| format!("launcher process {wrapper_pid} is not running"))?;
            let launch = Launch::start(
                LaunchId::parse(&launch_id)?,
                placement(
                    host,
                    cwd,
                    title.as_deref(),
                    item.as_deref(),
                    parent.as_deref(),
                    terminal_kind.map(|k| (k, terminal_id)),
                )?,
                wrapper,
                now,
            );
            let opened = store.open_launch(launch, handle, &Table, now)?;
            json!({
                "directory": opened.launch.placement().cwd,
                "launch": launch_json(&opened.launch),
                "session": opened.session.as_ref().map(session_json),
                "managed_until": opened.managed_until,
            })
        }
        Command::Bind { launch_id, session } => {
            let launch = LaunchId::parse(&launch_id)?;
            let host = store
                .launch(&launch)?
                .with_context(|| format!("launch {launch_id} is not recorded"))?
                .placement()
                .host;
            let bound = store.bind_launch(&launch, Handle::new(host, session), &Table)?;
            json!({"session": session_json(&bound)})
        }
        Command::End { launch_id, reason } => {
            let ended = store.end_launch(
                &LaunchId::parse(&launch_id)?,
                &EndReason::parse(&reason)?,
                now,
            )?;
            json!({
                "launch": launch_json(&ended.launch),
                "session": ended.session.as_ref().map(session_json),
            })
        }
        Command::Link {
            session,
            item: text,
            role,
            profiles,
        } => {
            let handle = Handle::parse(&session)?;
            if store.session(handle)?.is_none() {
                let conversation = profiles.find(handle)?.with_context(|| {
                    format!("session {handle} is neither recorded nor saved by its native host")
                })?;
                store.register_discovered(handle, conversation.directory(), now)?;
            }
            let linked = store.link(handle, item(&text)?, Role::parse(&role)?, now)?;
            json!({"session": session_json(&linked)})
        }
        Command::Show { session } => {
            let handle = Handle::parse(&session)?;
            let found = store
                .session(handle)?
                .with_context(|| format!("session {handle} is not registered"))?;
            json!({"session": session_json(&found)})
        }
        Command::Items => json!({"items": store.items()?.iter().map(|linked| json!({
            "item": reference_json(&linked.item),
            "sessions": linked.sessions.iter().map(|(handle, role)| json!({
                "session": handle.to_string(), "role": role.as_str(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()}),
        Command::Linked { item: text } => {
            let reference = item(&text)?;
            json!({
                "item": reference_json(&reference),
                "sessions": store.linked(&reference)?.iter().map(session_json).collect::<Vec<_>>(),
            })
        }
        Command::Claim { owner, path } => {
            let path = ClaimPath::new(&canonical(&path)?)?;
            json!({"worktree": claim_json(&store.claim(&owner.parse()?, &path, now)?)})
        }
        Command::Release { owner, path } => {
            store.release(&owner.parse()?, &ClaimPath::new(&path)?)?;
            json!({"released": true})
        }
        Command::Claims { owner } => {
            json!({"worktrees": store.claims(&owner.parse()?)?.iter().map(claim_json).collect::<Vec<_>>()})
        }
        Command::Import { from, dry_run } => {
            // Never replace an earlier import's copy of the workflow database.
            let stamp = now.format("%Y%m%dT%H%M%SZ");
            let backup = (0..100)
                .map(|n| {
                    let suffix = if n == 0 {
                        String::new()
                    } else {
                        format!("-{n}")
                    };
                    state.join(format!(
                        "workflows.sqlite3.before-agent-store-{stamp}{suffix}"
                    ))
                })
                .find(|path| !path.exists())
                .context("too many imports in one second; retry")?;
            json!(store.import_legacy(&from, &backup, dry_run)?)
        }
    };
    println!("{output}");
    Ok(())
}
