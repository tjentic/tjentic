/// The JSON this command prints.
mod json;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, Subcommand};
use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::json;
use tj_listener::{
    domain::{
        owner::Host,
        session::{
            Handle, Launch, Placement, Role, Terminal, Title, Wrapper,
            ending::Ending,
            work::service::{Opening, opening, snapshot},
        },
        tracker::Reference,
    },
    history::{Conversation, claude, codex::AppServer},
    processes::Table,
    sqlite::{Store, sessions::OpenError},
    worktree::{PathExt, Worktree, git::Git},
};
use uuid::Uuid;

use super::{log, work::log_unrecorded};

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

/// Placements as a launch records them.
#[ext(PlacementExt)]
impl Placement {
    /// The branch this launch's folder holds, for recording as it binds. A folder outside any
    /// checkout has none, and a branch Git can't tell is left unrecorded rather than refusing
    /// the launch.
    fn folder_branch(&self) -> Option<String> {
        self.worktree.as_ref()?;
        self.cwd.checked_out_branch().ok().flatten()
    }
}

/// Snapshots of the checkouts launches are in, as each opens, binds or ends.
struct Snapshots<'a> {
    /// TJ's state folder, whose log records a snapshot that couldn't be taken.
    state: &'a Path,
}

impl Snapshots<'_> {
    /// Snapshot the checkout `placement` is in at `now`, as a launch there binds or ends, so
    /// each change is dated to whoever was there alone before. The store records the binding or
    /// ending first, at the same `now`, so it is never lost to a slow snapshot and the snapshot
    /// counts its session. One that can't be taken leaves the changes since the last one
    /// undated, which counts none against a session, and is written to TJ's log and to
    /// standard error.
    fn take(&self, store: &mut Store, placement: &Placement, now: DateTime<Utc>) {
        let Some(path) = placement.worktree.as_deref() else {
            return;
        };
        match snapshot(&Git::default(), &Table, store, path, now) {
            Ok(unrecorded) => log_unrecorded(self.state, now, &unrecorded),
            Err(error) => self.failed(path, now, &error.to_string_full()),
        }
    }

    /// Read the checkout `launch` opens in before it is recorded, crediting it, bound to
    /// `session` on `branch` when given, for the store to record with the launch. Nothing is
    /// written, so a launcher stopped meanwhile leaves nothing behind. `None`, logged as
    /// [`Self::take`] does, when it can't be read.
    fn opening(
        &self,
        store: &mut Store,
        launch: &Launch,
        session: Option<Handle>,
        branch: Option<String>,
        now: DateTime<Utc>,
    ) -> Option<Opening> {
        let path = launch.placement().worktree.as_deref()?;
        opening(&Git::default(), &Table, store, launch, session, branch, now)
            .inspect_err(|error| self.failed(path, now, &error.to_string_full()))
            .ok()
            .flatten()
    }

    /// Log a snapshot of the checkout at `path` that couldn't be taken, for `reason`.
    fn failed(&self, path: &Path, now: DateTime<Utc>, reason: &str) {
        log(
            self.state,
            now,
            &format!(
                "Couldn't snapshot the changes in {}: {reason}",
                path.display()
            ),
        );
    }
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
    /// Record how a launch's terminal finished: `quit`, `tab-closed`, `hangup`, `terminated`,
    /// `crashed` or `finished` after its host ran, or `not-started` when it was refused first.
    /// `closed`, which launchers from before these names send, records no cause.
    End {
        #[arg(long)]
        launch_id: Uuid,
        /// How it ended.
        #[arg(long = "reason", value_name = "ENDING", value_parser = Ending::parse)]
        ending: Ending,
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

pub(crate) fn run(state: &Path, command: Command, now: DateTime<Utc>) -> Result<()> {
    let mut store = Store::open(state, &Table)?;
    let snapshots = Snapshots { state };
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
            let placement = open.placement(cwd)?;
            if let Some(parent) = placement.parent
                && store.session(parent)?.is_none()
            {
                bail!("parent session {parent} is not recorded");
            }
            let launch = Launch::start(
                TypedUuid::from_untyped_uuid(open.launch_id),
                placement,
                wrapper,
                now,
            );
            let branch = handle.and_then(|_| launch.placement().folder_branch());
            let snapshot = snapshots.opening(&mut store, &launch, handle, branch.clone(), now);
            let reading = snapshot.as_ref().map(|s| &s.reading);
            let opened = match store.open_launch(
                launch.clone(),
                handle,
                branch.clone(),
                &Table,
                reading,
                now,
            ) {
                Err(OpenError::Snapshot(error)) => {
                    if let Some(path) = launch.placement().worktree.as_deref() {
                        snapshots.failed(path, now, &error.to_string_full());
                    }
                    store.open_launch(launch, handle, branch, &Table, None, now)?
                }
                opened => opened?,
            };
            if let Some(snapshot) = &snapshot {
                log_unrecorded(state, now, &snapshot.unrecorded);
            }
            json!({
                "directory": opened.launch.placement().cwd,
                "launch": json::Launch::from(&opened.launch),
                "session": opened.session.as_ref().map(json::Session::from),
            })
        }
        Command::Bind { launch_id, session } => {
            let launch = TypedUuid::from_untyped_uuid(launch_id);
            let recorded = store
                .launch(launch)?
                .with_context(|| format!("launch {launch_id} is not recorded"))?;
            let placement = recorded.placement();
            let bound = store.bind_launch(
                launch,
                Handle::new(placement.host, session),
                placement.folder_branch(),
                &Table,
            )?;
            snapshots.take(&mut store, placement, now);
            json!({"session": json::Session::from(&bound)})
        }
        Command::End { launch_id, ending } => {
            let launch = TypedUuid::from_untyped_uuid(launch_id);
            let ended = store.end_launch(launch, &ending, now)?;
            snapshots.take(&mut store, ended.launch.placement(), now);
            json!({
                "launch": json::Launch::from(&ended.launch),
                "session": ended.session.as_ref().map(json::Session::from),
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
            json!({"session": json::Session::from(&linked)})
        }
        Command::Show { session } => {
            let handle = Handle::parse(&session)?;
            let found = store
                .session(handle)?
                .with_context(|| format!("session {handle} is not registered"))?;
            json!({"session": json::Session::from(&found)})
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
                "sessions": sessions.iter().map(json::Session::from).collect::<Vec<_>>(),
            })
        }
    };
    println!("{output}");
    Ok(())
}
