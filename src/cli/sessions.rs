//! The `sessions` command: recorded sessions, their tracker links and worktree claims.

use std::{
    ops::ControlFlow,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use clap::{Args, Subcommand};
use comfy_table::Table;
use newtype_uuid::{GenericUuid, TypedUuid};
use tj::{
    domain::{
        client::Client,
        lane::judgement::{Call, Door},
        session::{self, ClaimOwner, ClaimPath, Handle, Role},
        tracker::Reference,
    },
    escape::StrExt,
    folders::Folders,
    gates::{items::ownership::Change, pull_requests::overlap},
    history::Profiles,
    ipc::runtime::Runtime,
    processes::Table as ProcessTable,
    project::items::{self, reference},
    session::{
        open,
        presence::{Presence, Snapshot},
    },
    sqlite::{Store, sessions::LinkedItem},
    update::outdated::Outdated,
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation, TableExt,
    lane::{Reply, SessionExt as _, Taken},
};

/// A worktree to claim for a session and its exact launch.
#[derive(Args)]
pub(crate) struct Claim {
    #[command(flatten)]
    owner: Owner,
    #[arg(long)]
    path: PathBuf,
}

impl Claim {
    /// The resolved path, which must be an existing directory.
    fn path(&self) -> Result<ClaimPath> {
        let path = self
            .path
            .canonicalize()
            .with_context(|| format!("cannot resolve {}", self.path.display()))?;
        if !path.is_dir() {
            bail!("worktree path must be a directory");
        }
        Ok(ClaimPath::new(&path)?)
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Link a session to a tracker item, recording a native session found outside TJ.
    Link {
        #[arg(long)]
        session: String,
        #[arg(long)]
        item: String,
        #[arg(long, default_value = Role::OWNER)]
        role: String,
        #[command(flatten)]
        reply: Reply,
    },
    /// Show one recorded session.
    Show { session: String },
    /// List the open sessions that an update of tj left on its previous store, in every
    /// project, to restart.
    Outdated,
    /// List every tracker item with linked sessions.
    Items,
    /// List the sessions linked to a tracker item.
    Linked {
        #[arg(long)]
        item: String,
    },
    /// Claim an existing directory for a session and its exact launch.
    Claim(Claim),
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
}

impl Command {
    /// The answer to a judgement that a link gives.
    pub(super) fn reply(&self) -> Option<&Reply> {
        match self {
            Self::Link { reply, .. } => Some(reply),
            _ => None,
        }
    }
}

#[derive(Args)]
pub(crate) struct Owner {
    #[arg(long)]
    session: String,
    #[arg(long)]
    launch_id: Option<Uuid>,
}

impl Owner {
    fn parse(&self) -> Result<ClaimOwner> {
        Ok(ClaimOwner {
            session: Handle::parse(&self.session)?,
            launch: self.launch_id.map(TypedUuid::from_untyped_uuid),
        })
    }
}

pub(crate) fn run(command: Command, invocation: &Invocation, now: DateTime<Utc>) -> Result<()> {
    let mut store = Runtime::of(invocation.folders.state()?).store()?;
    let output = match command {
        Command::Link {
            session,
            item: text,
            role,
            reply,
        } => {
            let caller = invocation.identified("tj sessions link")?;
            let handle = Handle::parse(&session)?;
            let item = reference(&text, invocation.directory().ok())?;
            let role = Role::parse(&role)?;
            let folders = &invocation.folders;
            let calling = caller
                .map(|named| open::Session::calling(named, folders, &mut store))
                .transpose()?;
            // Its shell may still name the conversation `/clear` left.
            let is_own = calling.as_ref().is_some_and(|calling| {
                [caller, Some(calling.conversation())].contains(&Some(handle))
            });
            let host = invocation.context.host().filter(|_| is_own);
            let known = store.session(handle)?;
            if let Some(known) = &known
                && host.is_some()
            {
                let directory = invocation.directory().unwrap_or(known.cwd());
                store.register_in_host(handle, directory, host, now)?;
            }
            // A person may give any session an item. A session's agent that takes one judges it
            // first, unless an app shows it.
            if role == Role::owner()
                && let Some(calling) = calling
                    .as_ref()
                    .filter(|calling| is_own && !calling.is_in_app(&invocation.context))
            {
                let taken = take(calling, &item, &reply, invocation, &mut store, now)?;
                println!("{}", taken.for_terminal());
                return Ok(());
            }
            if reply.judgement().is_some() {
                bail!("only an item this session would own has a judgement to answer");
            }
            if known.is_none() {
                let conversation = Profiles::new(&invocation.folders)
                    .find(handle)?
                    .with_context(|| {
                        format!("session {handle} is neither recorded nor saved by its client")
                    })?;
                let directory = host
                    .and_then(|_| invocation.directory().ok())
                    .unwrap_or_else(|| conversation.directory());
                store.register_in_host(handle, directory, host, now)?;
            }
            let asks = match &calling {
                Some(calling) => Some(calling.acts_as(&item, folders, &mut store)?),
                None => None,
            };
            let change = Change::check(
                &mut store,
                folders,
                handle,
                item.clone(),
                role.clone(),
                asks,
            )?;
            warn(&change);
            change.record(&mut store, now)?;
            if role == Role::owner() {
                show_overlaps(&item, invocation);
            }
            format!("linked {handle} to {item} as {}", role.as_str())
        }
        Command::Show { session } => {
            let handle = Handle::parse(&session)?;
            let found = store
                .session(handle)?
                .with_context(|| format!("session {handle} is not registered"))?;
            show(&found)
        }
        Command::Outdated => {
            let outdated = Outdated::read(&mut store)?;
            if outdated.is_empty() {
                "every open session uses this tj's store".to_owned()
            } else {
                format!("restart each of these sessions to use this tj's store:\n{outdated}")
            }
        }
        Command::Items => with_items(&store.items()?),
        Command::Linked { item: text } => {
            let reference = reference(&text, invocation.directory().ok())?;
            linked(&reference, &store.linked(&reference)?)
        }
        Command::Claim(claim) => {
            let claim = store.claim(&claim.owner.parse()?, &claim.path()?, now)?;
            format!(
                "claimed {} for {}",
                claim.path().as_str(),
                claim.owner().session
            )
        }
        Command::Release { owner, path } => {
            let path = ClaimPath::new(&path)?;
            store.release(&owner.parse()?, &path)?;
            format!("released {}", path.as_str())
        }
        Command::Claims { owner } => claims(&store.claims(&owner.parse()?)?),
    };
    println!("{}", output.for_terminal());
    Ok(())
}

/// Have `calling` own `item`, once its agent judged who does the work and on which lane: what it
/// reads.
fn take(
    calling: &open::Session,
    item: &Reference,
    reply: &Reply,
    invocation: &Invocation,
    store: &mut Store,
    now: DateTime<Utc>,
) -> Result<String> {
    let own = calling.conversation();
    let folder = invocation.directory()?;
    let folders = &invocation.folders;
    calling.may_have(folders, store, item)?;
    let asks = calling.acts_as(item, folders, store)?;
    // Refused before the question, since its answer couldn't help.
    let change = Change::check(store, folders, own, item.clone(), Role::owner(), Some(asks))?;
    let name = items::name(item, folder);
    let action = Some(items::DO.to_owned());
    let mut taken = None;
    if reply.judgement().is_some() || store.item_owner(item)? != Some(own) {
        let call = Call::new(Door::Link, [item.to_string().as_str()]);
        match calling.take_on(invocation, store, &name, action.as_deref(), call, reply)? {
            ControlFlow::Break(asked) => return Ok(asked),
            ControlFlow::Continue(answered) => taken = Some(answered),
        }
    }
    let mut said = Vec::new();
    // A tab's session takes the item as it opens.
    if !taken.as_ref().is_some_and(Taken::opens_a_tab) {
        warn(&change);
        store.register_in_host(own, folder, invocation.context.host(), now)?;
        change.record(store, now)?;
        show_overlaps(item, invocation);
        said.push(format!("linked {own} to {item} as {}", Role::OWNER));
    }
    if let Some(taken) = taken {
        said.push(taken.finish(calling, invocation, store, name, action)?);
    }
    Ok(said.join("\n"))
}

/// Say what is open on the files that `item`, which a session just took, names.
fn show_overlaps(item: &Reference, invocation: &Invocation) {
    let folder = invocation.directory().ok();
    let worktree = folder.and_then(|folder| Worktree::discover(folder).ok());
    let told = worktree
        .and_then(|worktree| overlap::on_take(&worktree, "", std::slice::from_ref(item), None));
    if let Some(told) = told {
        eprintln!("tj: {}", told.for_terminal());
    }
}

/// Say what `change` breaks where the repository only warns of it.
fn warn(change: &Change) {
    if let Some(warning) = change.warning() {
        eprintln!("tj: {}", warning.to_string().for_terminal());
    }
}

/// What `session` is called: the name TJ gave its tab, or the title Claude saved. A Codex title
/// is left out, since reading one starts Codex.
pub(super) fn name(session: &session::Session, folders: &Folders) -> String {
    if let Some(title) = session.title() {
        return title.as_str().to_owned();
    }
    if session.id().client() == Client::Codex {
        return String::new();
    }
    // A name only helps to recognise the session, so one that can't be read is left out.
    Profiles::new(folders)
        .find(session.id())
        .ok()
        .flatten()
        .map_or_default(|conversation| conversation.title().to_owned())
}

/// `caller`, as `self`, then the other sessions something has open, or may have, in `worktree`'s
/// repository, in any of its worktrees, a session to a row. A new Codex session has no name to
/// give an item to until its screen exits, which its row says.
pub(super) fn open_here(
    store: &mut Store,
    worktree: &Worktree,
    folders: &Folders,
    caller: Option<Handle>,
) -> Result<String> {
    let snapshot = Snapshot::read(folders, caller);
    let here = worktree.common_dir()?;
    // A session's folder may be gone, and then it is in no repository.
    let mut locations = std::collections::HashMap::new();
    let mut is_here = |folder: &Path| {
        *locations.entry(folder.to_owned()).or_insert_with(|| {
            Worktree::discover(folder)
                .ok()
                .and_then(|tree| tree.common_dir().ok())
                .is_some_and(|common| common == here)
        })
    };
    let mut table = Table::new();
    if let Some(caller) = caller {
        // Its record may be made only once its screen exits.
        let recorded = store.session(caller)?;
        table.add_row([
            "self (this session)".to_owned(),
            Presence::Running.as_str().to_owned(),
            recorded
                .as_ref()
                .map_or_default(|session| name(session, folders)),
            recorded
                .as_ref()
                .map_or(worktree.root(), session::Session::cwd)
                .display()
                .to_string(),
        ]);
    }
    // A listing is advisory. Stop starting new host lookups for old app
    // sessions after five seconds, then show unknown. Ownership checks still ask the live host.
    let mut remaining = std::time::Duration::from_secs(5);
    for session in store.sessions()? {
        // A subagent takes no item.
        if session.parent().is_some() {
            continue;
        }
        let Some(presence) = snapshot.listed(&session, &mut remaining, || {
            is_here(session.worktree().unwrap_or(session.cwd()))
        }) else {
            continue;
        };
        table.add_row([
            session.id().to_string(),
            presence.as_str().to_owned(),
            name(&session, folders),
            session.cwd().display().to_string(),
        ]);
    }
    for launch in store.unnamed_launches()? {
        let placement = launch.placement();
        let presence = Snapshot::of_launch(&launch);
        if placement.parent.is_some()
            || presence == Presence::Closed
            || !is_here(placement.worktree.as_deref().unwrap_or(&placement.cwd))
        {
            continue;
        }
        // The caller may be its conversation, or a subagent of that one.
        let above = caller.is_some_and(|caller| caller.client() == placement.client)
            && ProcessTable
                .is_ours(launch.wrapper().pid())
                .unwrap_or(false);
        let product = placement.client.product();
        table.add_row([
            if above {
                format!(
                    "the new {product} session this runs in: use `self`, or if you are its \
                     subagent, `none` and tell the user"
                )
            } else {
                format!(
                    "a new {product} session, which TJ can't name until it closes: use `none` \
                     and tell the user"
                )
            },
            presence.as_str().to_owned(),
            placement
                .title
                .as_ref()
                .map_or_default(|title| title.as_str().to_owned()),
            placement.cwd.display().to_string(),
        ]);
    }
    Ok(if table.is_empty() {
        "no recorded session runs in this repository".to_owned()
    } else {
        table.aligned()
    })
}

/// A time as TJ prints it, to the second in UTC.
pub(super) fn when(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// A session's state, with when and why it ended.
fn state(state: &session::State) -> String {
    match state {
        session::State::Active => "active".to_owned(),
        session::State::Closing { requested_at } => {
            format!("closing since {}", when(*requested_at))
        }
        session::State::Ended { at, reason } => {
            format!("ended {} ({})", when(*at), reason.as_str())
        }
    }
}

/// One session, a field to a line.
fn show(session: &session::Session) -> String {
    let mut table = Table::new();
    let path = |path: &Path| path.display().to_string();
    table.add_row(["session".to_owned(), session.id().to_string()]);
    table.add_row(["folder".to_owned(), path(session.cwd())]);
    if let Some(worktree) = session.worktree() {
        table.add_row(["worktree".to_owned(), path(worktree)]);
    }
    if let Some(title) = session.title() {
        table.add_row(["title".to_owned(), title.as_str().to_owned()]);
    }
    if let Some(parent) = session.parent() {
        table.add_row(["parent".to_owned(), parent.to_string()]);
    }
    if let Some(launch) = session.launch() {
        table.add_row(["launch".to_owned(), launch.to_string()]);
    }
    table.add_row(["started".to_owned(), when(session.started_at())]);
    table.add_row(["state".to_owned(), state(session.state())]);
    for link in session.links() {
        table.add_row([
            "link".to_owned(),
            format!("{} as {}", link.item(), link.role().as_str()),
        ]);
    }
    table.aligned()
}

/// Every tracker item with linked sessions, a session to a row.
fn with_items(items: &[LinkedItem]) -> String {
    if items.is_empty() {
        return "no tracker item has linked sessions".to_owned();
    }
    let mut table = Table::new();
    table.set_header(["item", "session", "role"]);
    for linked in items {
        for (handle, role) in &linked.sessions {
            table.add_row([
                linked.item.to_string(),
                handle.to_string(),
                role.as_str().to_owned(),
            ]);
        }
    }
    table.aligned()
}

/// The sessions linked to `item`, with each one's role on it.
fn linked(item: &Reference, sessions: &[session::Session]) -> String {
    if sessions.is_empty() {
        return format!("no session is linked to {item}");
    }
    let mut table = Table::new();
    table.set_header(["session", "role", "state", "folder"]);
    for session in sessions {
        let roles: Vec<&str> = session
            .links()
            .iter()
            .filter(|link| link.item() == item)
            .map(|link| link.role().as_str())
            .collect();
        table.add_row([
            session.id().to_string(),
            roles.join(", "),
            state(session.state()),
            session.cwd().display().to_string(),
        ]);
    }
    table.aligned()
}

/// Worktree claims, a claim to a row.
fn claims(claims: &[session::Claim]) -> String {
    if claims.is_empty() {
        return "no worktree is claimed".to_owned();
    }
    let mut table = Table::new();
    table.set_header(["worktree", "session", "launch", "claimed"]);
    for claim in claims {
        table.add_row([
            claim.path().as_str().to_owned(),
            claim.owner().session.to_string(),
            claim
                .owner()
                .launch
                .map_or_else(String::new, |launch| launch.to_string()),
            when(claim.claimed_at()),
        ]);
    }
    table.aligned()
}
