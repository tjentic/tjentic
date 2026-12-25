//! The `sessions` command: recorded sessions, their tracker links and worktree claims.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use clap::{Args, Subcommand};
use comfy_table::Table;
use newtype_uuid::{GenericUuid, TypedUuid};
use tj::{
    domain::{
        client::Client,
        item::handoff::{Transfer, Work},
        session::{self, ClaimOwner, ClaimPath, Handle, Role},
        tracker::{ParseError, Provider, Reference, Selection},
    },
    escape::StrExt,
    folders::Folders,
    history::{
        Conversation, claude,
        codex::{AppServer, ServerError},
    },
    processes::Table as ProcessTable,
    project::{Destination, Purpose, SelectError},
    sqlite::{Store, sessions::LinkedItem},
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation, TableExt,
    presence::{Presence, Snapshot},
};

/// Where each client keeps its saved conversations: its profile, as `main` resolved it, and the
/// `codex` on PATH, whose app server reads Codex's.
pub(crate) struct Profiles<'a> {
    folders: &'a Folders,
}

impl<'a> Profiles<'a> {
    pub(crate) fn new(folders: &'a Folders) -> Self {
        Self { folders }
    }

    pub(crate) fn claude(&self) -> Result<claude::Profile> {
        Ok(claude::Profile::new(self.folders.claude()?.to_path_buf()))
    }

    /// Codex's app server on the Codex profile `main` resolved, or `None` when no `codex` is on
    /// PATH.
    pub(crate) fn codex(&self) -> Result<Option<AppServer>> {
        let profile = self.folders.codex()?;
        // Found as `tj codex` finds it, so Windows' npm install starts its program, not `codex.cmd`.
        let program = match tj::codex::Program::find() {
            Ok(program) => program,
            Err(tj::codex::FindError::Missing) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        match AppServer::start(
            &[program.path().as_os_str().to_owned()],
            profile,
            env!("CARGO_PKG_VERSION"),
        ) {
            Ok(server) => Ok(Some(server)),
            // The caller says what it does without Codex's history.
            Err(ServerError::Start(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The saved conversation for an exact handle.
    fn find(&self, handle: Handle) -> Result<Option<Conversation>> {
        Ok(match handle.client() {
            Client::Claude => self.claude()?.find(handle.native_id())?,
            Client::Codex => match self.codex()? {
                Some(mut server) => server.find(handle.native_id())?,
                None => bail!(
                    "Codex is required to find Codex session {}",
                    handle.native_id()
                ),
            },
        })
    }
}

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
    let mut store = Store::open(invocation.folders.state()?)?;
    let output = match command {
        Command::Link {
            session,
            item: text,
            role,
        } => {
            let handle = Handle::parse(&session)?;
            if store.session(handle)?.is_none() {
                let conversation = Profiles::new(&invocation.folders)
                    .find(handle)?
                    .with_context(|| {
                        format!("session {handle} is neither recorded nor saved by its client")
                    })?;
                store.register_discovered(handle, conversation.directory(), now)?;
            }
            let item = reference(&text, invocation.directory().ok())?;
            let role = Role::parse(&role)?;
            store.link(handle, item.clone(), role.clone(), now)?;
            format!("linked {handle} to {item} as {}", role.as_str())
        }
        Command::Show { session } => {
            let handle = Handle::parse(&session)?;
            let found = store
                .session(handle)?
                .with_context(|| format!("session {handle} is not registered"))?;
            show(&found)
        }
        Command::Items => items(&store.items()?),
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

/// The tracker items `text` is made of, such as `#620` or `#620 and #622`, in the project of
/// `directory`; none when it is something else, such as a task, or a number where the project
/// has no tracker. Text that names an item beside other words, or one that can't be told, is
/// refused.
pub(super) fn items_named(text: &str, directory: &Path) -> Result<Vec<Reference>> {
    let mut items = Vec::new();
    let mut other = None;
    let mut untold = None;
    let mut mentions = false;
    for word in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !["", "and", "&"].contains(word))
    {
        let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let short = word.rsplit_once('#').is_some_and(|(_, id)| number(id));
        let written = short || word.contains("://");
        match reference(word, Some(directory)) {
            Ok(item)
                if [Provider::GITHUB, Provider::AZURE_DEVOPS]
                    .contains(&item.provider().as_str()) =>
            {
                mentions |= written;
                if !items.contains(&item) {
                    items.push(item);
                }
            }
            Err(error)
                if (written || number(word))
                    && !matches!(error.downcast_ref(), Some(ParseError::NeedsTracker(_))) =>
            {
                mentions |= written;
                untold = untold.or(Some(
                    error.context(format!("cannot tell which item {word} is")),
                ));
            }
            _ => other = Some(word),
        }
    }
    match (other, untold) {
        (Some(_), _) if !mentions => Ok(Vec::new()),
        (_, Some(error)) => Err(error),
        (Some(word), None) => bail!(
            "{text:?} names tracker items beside {word:?}: give only the items, such as '#1 #2'"
        ),
        (None, None) => Ok(items),
    }
}

/// The tracker items that `transfer` offers of `item`: those its name is made of, or the one item
/// of another tracker that it is, when it was offered as an item. None when the name can't be told.
pub(super) fn offered(transfer: &Transfer, item: &Work) -> Vec<Reference> {
    let items = items_named(item.name(), item.worktree()).unwrap_or_default();
    if items.is_empty() && transfer.is_of_an_item(item) {
        let other = item_at(item.name(), item.worktree());
        return other.ok().flatten().into_iter().collect();
    }
    items
}

/// The item of any tracker that `text` is, as an address or `provider:scope:id`, in the project of
/// `directory`, or `None` when it names none. One beside anything else is refused. A page's
/// address is written the same way, so this is only for text that is given as an item.
pub(super) fn item_at(text: &str, directory: &Path) -> Result<Option<Reference>> {
    let at = |word: &str| {
        (word.contains("://") || word.matches(':').count() >= 2)
            .then(|| reference(word, Some(directory)).ok())
            .flatten()
    };
    let whole = text.trim_matches(|c: char| c.is_whitespace() || c == ',');
    if !whole.contains(char::is_whitespace) {
        // A comma can be part of an address or a scope, or join two items.
        let mut parts = whole.split(',');
        let address = parts.next().is_some_and(|first| first.contains("://"));
        let another = parts.any(|part| (!address || part.contains("://")) && at(part).is_some());
        if !another && let Some(item) = at(whole) {
            return Ok(Some(item));
        }
    }
    let mut words = whole.split(|c: char| c.is_whitespace() || c == ',');
    if words.any(|word| at(word).is_some()) {
        bail!(
            "{text:?} names an item of another tracker beside other words: only GitHub and Azure \
             Boards items can be handed over together, so give it alone"
        );
    }
    Ok(None)
}

/// The tracker the project of `directory` uses unless told otherwise, if it has one.
pub(super) fn tracker(directory: &Path) -> Option<Selection> {
    let selected = Destination::select_for(directory, None, Purpose::Read).ok()?;
    Some(selected.tracker.selection())
}

/// The item `text` names, as the tracker that has it spells it, so it is the same reference the
/// tracker's own items have. A bare number is an item of the tracker the current folder's project
/// uses unless told otherwise, and any address may be of any tracker the project lists.
fn reference(text: &str, directory: Option<&Path>) -> Result<Reference> {
    let plain = Reference::parse(text, None);
    let address = match &plain {
        Ok(item) if item.provider().as_str() == Provider::URL => true,
        Err(ParseError::NeedsTracker(_)) => false,
        // It names its tracker, or nothing any tracker could.
        _ => return Ok(plain?),
    };
    let Some(directory) = directory else {
        return Ok(plain?);
    };
    let listed = if address {
        Destination::all(directory)
    } else {
        Destination::select_for(directory, None, Purpose::Read).map(|selected| vec![selected])
    };
    let listed = match listed {
        Ok(listed) => listed,
        Err(SelectError::Worktree { .. } | SelectError::Missing { .. }) => return Ok(plain?),
        Err(SelectError::Ambiguous { names }) => bail!(
            "this project selects several trackers ({}) and no default, so {text} could be in \
             any: give the item's address, or provider:scope:id",
            names.join(", ")
        ),
        Err(error) => return Err(error.into()),
    };
    for destination in listed {
        let item = Reference::parse(text, Some(&destination.tracker.selection()))?;
        if item.provider().as_str() != Provider::URL {
            return Ok(item);
        }
    }
    Ok(plain?)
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
    let is_here = |folder: &Path| {
        Worktree::discover(folder)
            .ok()
            .and_then(|tree| tree.common_dir().ok())
            .is_some_and(|common| common == here)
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
    for session in store.sessions()? {
        let presence = snapshot.of(&session);
        if caller == Some(session.id())
            || presence == Presence::Closed
            || !is_here(session.worktree().unwrap_or(session.cwd()))
        {
            continue;
        }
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
        if presence == Presence::Closed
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
fn when(time: DateTime<Utc>) -> String {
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
fn items(items: &[LinkedItem]) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comma_is_part_of_one_item_or_joins_two() {
        let folder = tempfile::tempdir().unwrap();
        let at = |text: &str| item_at(text, folder.path());
        for one in [
            "https://tracker.example/browse/KEY-3",
            "https://tracker.example/app#/?_g=(filters:!(),time:(from:now-15m,to:now))",
            "jira:team,ops:KEY-3",
        ] {
            let item = Reference::parse(one, None).unwrap();
            assert_eq!(at(one).unwrap(), Some(item.clone()), "{one}");
            assert_eq!(at(&format!(" {one}, ")).unwrap(), Some(item), "{one}");
        }
        for several in [
            "jira:paper:KEY-3,jira:paper:KEY-4",
            "https://tracker.example/browse/KEY-3,https://tracker.example/browse/KEY-4",
            "KEY-4,https://tracker.example/browse/KEY-3",
            "KEY-4,jira:paper:KEY-3",
            "github:github.com/paper/widget:620,622",
            "https://tracker.example/browse/KEY-3 beside it",
        ] {
            assert!(at(several).is_err(), "{several}");
        }
        assert_eq!(at("Review std::fs::read, at 10:30:45").unwrap(), None);
    }
}
