/// The JSON this command prints.
mod json;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::json;
use tj_listener::{
    domain::{
        owner::Host,
        session::{Ending, Handle, Launch, Placement, Role, Session, Terminal, Title, Wrapper},
        tracker::Reference,
    },
    history::{Conversation, claude, codex::AppServer},
    processes::Table,
    sqlite::Store,
    worktree::Worktree,
};
use uuid::Uuid;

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
            Host::Claude => self.claude().find(handle.native_id())?,
            Host::Codex => match self.codex()? {
                Some(mut server) => server.find(handle.native_id())?,
                None => bail!(
                    "Codex is required to find Codex session {}",
                    handle.native_id()
                ),
            },
        })
    }

    /// The saved conversation with this id. Each host assigns its own UUIDs, so the first host
    /// that has the id owns it.
    pub(crate) fn resolve(&self, id: Uuid) -> Result<Conversation> {
        if let Some(conversation) = self.claude().find(id)? {
            return Ok(conversation);
        }
        if let Some(mut server) = self.codex()?
            && let Some(conversation) = server.find(id)?
        {
            return Ok(conversation);
        }
        bail!("No saved Claude or Codex conversation matches {id}.")
    }

    /// Where a resumed session must open: the directory its native host recorded.
    fn recorded_directory(&self, handle: Handle) -> Result<PathBuf> {
        let conversation = self.find(handle)?.with_context(|| {
            format!(
                "No saved {} conversation matches {}.",
                handle.host().provider(),
                handle.native_id()
            )
        })?;
        let directory = conversation.directory().to_path_buf();
        if !directory.is_dir() {
            bail!("Recorded directory is missing: {}", directory.display());
        }
        Ok(directory)
    }
}

/// A TJ terminal launch to record.
#[derive(Args)]
pub(crate) struct Open {
    #[arg(long)]
    launch_id: Uuid,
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
}

impl Open {
    /// Where the launch runs: `cwd`, its Git worktree, and the tab, title, item and parent given.
    fn placement(&self, cwd: PathBuf) -> Result<Placement> {
        let worktree = Worktree::discover(&cwd)
            .ok()
            .map(|tree| tree.root().to_path_buf());
        Ok(Placement {
            host: self.host,
            cwd,
            worktree,
            terminal: self
                .terminal_kind
                .as_deref()
                .map(|kind| Terminal::new(kind, self.terminal_id.as_deref()))
                .transpose()?,
            title: self.title.as_deref().map(Title::parse).transpose()?,
            item: self
                .item
                .as_deref()
                .map(|text| Reference::parse(text, None))
                .transpose()?,
            parent: self.parent.as_deref().map(Handle::parse).transpose()?,
        })
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Record a TJ terminal launch and bind its native session, refusing a live duplicate.
    Open(Open),
    /// Record the native session a launch started, once its id is known.
    Bind {
        #[arg(long)]
        launch_id: Uuid,
        #[arg(long)]
        session: Uuid,
    },
    /// Record how a launch's terminal ended: quit, tab-closed, hangup, terminated, crashed,
    /// finished or not-started. `closed`, from a launcher that predates these, is accepted as
    /// an ending with no recorded cause.
    End {
        #[arg(long)]
        launch_id: Uuid,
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
}

/// A launch as printed, with the tab it holds.
fn launch_json(launch: &Launch) -> Result<serde_json::Value> {
    Ok(json!(json::Launch::new(launch, launch.tab(&Table)?)))
}

/// A session as printed, with the tab you have open for it; `null` for no session.
fn session_json(store: &mut Store, session: Option<&Session>) -> Result<serde_json::Value> {
    let Some(session) = session else {
        return Ok(serde_json::Value::Null);
    };
    let tab = store.tab(session, &Table)?;
    Ok(json!(json::Session::new(session, tab)))
}

pub(crate) fn run(state: &Path, command: Command, now: DateTime<Utc>) -> Result<()> {
    let mut store = Store::open(state)?;
    let output = match command {
        Command::Open(open) => {
            let handle = open.session.map(|id| Handle::new(open.host, id));
            let cwd = match (&open.cwd, handle) {
                (Some(cwd), _) => cwd.clone(),
                (None, Some(handle)) => open.profiles.recorded_directory(handle)?,
                (None, None) => bail!("a new launch needs --cwd"),
            };
            if let Some(handle) = handle
                && open.host == Host::Claude
                && let Some(pid) = open.profiles.claude().running(handle.native_id(), &Table)?
            {
                bail!(
                    "Claude session {} is already open in process {pid}.",
                    handle.native_id()
                );
            }
            if let Some(handle) = handle
                && open.host == Host::Codex
                && let Some(pid) = Table.codex_holding(handle.native_id(), open.wrapper_pid)?
            {
                bail!(
                    "Codex session {} is already open in process {pid}.",
                    handle.native_id()
                );
            }
            let wrapper = Wrapper::running(open.wrapper_pid, &Table)?
                .with_context(|| format!("launcher process {} is not running", open.wrapper_pid))?;
            let launch = Launch::start(
                TypedUuid::from_untyped_uuid(open.launch_id),
                open.placement(cwd)?,
                wrapper,
                now,
            );
            let opened = store.open_launch(launch, handle, &Table, now)?;
            json!({
                "directory": opened.launch.placement().cwd,
                "launch": launch_json(&opened.launch)?,
                "session": session_json(&mut store, opened.session.as_ref())?,
            })
        }
        Command::Bind { launch_id, session } => {
            let launch = TypedUuid::from_untyped_uuid(launch_id);
            let host = store
                .launch(launch)?
                .with_context(|| format!("launch {launch_id} is not recorded"))?
                .placement()
                .host;
            let bound = store.bind_launch(launch, Handle::new(host, session), &Table)?;
            json!({"session": session_json(&mut store, Some(&bound))?})
        }
        Command::End { launch_id, reason } => {
            let ended = store.end_launch(
                TypedUuid::from_untyped_uuid(launch_id),
                &Ending::parse(&reason)?,
                now,
            )?;
            json!({
                "launch": launch_json(&ended.launch)?,
                "session": session_json(&mut store, ended.session.as_ref())?,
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
            let linked = store.link(
                handle,
                Reference::parse(&text, None)?,
                Role::parse(&role)?,
                now,
            )?;
            json!({"session": session_json(&mut store, Some(&linked))?})
        }
        Command::Show { session } => {
            let handle = Handle::parse(&session)?;
            let found = store
                .session(handle)?
                .with_context(|| format!("session {handle} is not registered"))?;
            json!({"session": session_json(&mut store, Some(&found))?})
        }
        Command::Items => {
            let items = store.items()?;
            json!({"items": items.iter().map(json::Item::from).collect::<Vec<_>>()})
        }
        Command::Linked { item: text } => {
            let reference = Reference::parse(&text, None)?;
            let sessions = store.linked(&reference)?;
            json!({
                "item": json::Reference::from(&reference),
                "sessions": sessions
                    .iter()
                    .map(|session| session_json(&mut store, Some(session)))
                    .collect::<Result<Vec<_>>>()?,
            })
        }
    };
    println!("{output}");
    Ok(())
}
