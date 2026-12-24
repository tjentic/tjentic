//! `tj handoff`: give a task, or an item no session owns, to a new session in a terminal tab of
//! its own, on the lane's model and effort; and `tj item status`, which shows what became of it.

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs::{File, OpenOptions, TryLockError},
    io,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tj::{
    codex::{Program, binding, server::Server},
    config,
    domain::{
        client::Client,
        item::handoff::{self, Decision, OfferError, State, Transfer, Work},
        lane::Lane,
        session::{Handle, Launch},
        tab::Items,
        tracker::Reference,
    },
    folders::PathExt as _,
    processes::{Ancestor, Table},
    sqlite::{
        Store,
        handoffs::{NewItem, Offer},
    },
    terminal::{self, Tab, TabError, Terminal, script::Script, system::System},
    worktree::Worktree,
};
use uuid::Uuid;

use super::{Invocation, Service, sessions, update};

/// The variables the recipient's tab gets from the sender, so it runs on the same folders and
/// profiles, since a terminal starts a tab from its own environment.
const PASSED: [&str; 9] = [
    "PATH",
    "HOME",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "LOCALAPPDATA",
    "APPDATA",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

/// The full help of the option that takes a delegation's lane: what each lane is for.
fn lane_help() -> String {
    format!(
        "The delegation's lane: the capability the work needs, {}. TJ sets the model and effort.",
        Lane::purposes()
    )
}

/// The full help of the option that takes a tab's title: what it says and how long it may be.
fn title_help() -> String {
    format!(
        "What the work is, to name its tab and session, in at most {} words and {} characters.",
        handoff::TabTitle::WORDS,
        handoff::TabTitle::CHARACTERS
    )
}

/// `tj handoff`.
#[derive(Args)]
pub(crate) struct Handoff {
    /// The task, or with --next a tracked item's name, or several in one quoted argument.
    #[arg(
        value_name = "TASK",
        required_unless_present_any = ["retry", "cancel"],
        conflicts_with_all = ["retry", "cancel"]
    )]
    item: Option<String>,
    /// Open the recipient's tab again for an offer still waiting, by its transfer ID.
    #[arg(long, value_name = "TRANSFER_ID", conflicts_with = "cancel")]
    retry: Option<Uuid>,
    /// Withdraw an offer no recipient has taken, by its transfer ID.
    #[arg(long, value_name = "TRANSFER_ID")]
    cancel: Option<Uuid>,
    /// Resume this existing session of the item's worktree as the recipient, in a new tab.
    #[arg(long, value_name = "THREAD", conflicts_with_all = ["retry", "cancel"])]
    to: Option<Uuid>,
    /// The recipient's next action, when TASK is an item's name.
    #[arg(long, value_name = "ACTION", conflicts_with_all = ["retry", "cancel"])]
    next: Option<String>,
    #[arg(long, conflicts_with_all = ["retry", "cancel"], help = title_help())]
    title: Option<String>,
    /// The delegation's lane, from L1, the most capable, to L6; TJ sets the model and effort.
    #[arg(long, conflicts_with_all = ["retry", "cancel"], long_help = lane_help())]
    lane: Option<String>,
    /// Why the delegation has that lane.
    #[arg(long, conflicts_with_all = ["retry", "cancel"])]
    reason: Option<String>,
    /// The client, `claude` or `codex`, when starting a handoff from a plain shell.
    #[arg(long, value_name = "CLIENT", conflicts_with_all = ["retry", "cancel"])]
    host: Option<String>,
}

/// `tj item status`'s arguments.
#[derive(Args)]
pub(crate) struct StatusArgs {
    /// The item's name in the current folder's worktree.
    item: String,
    /// Print structured results.
    #[arg(long)]
    json: bool,
}

/// A recipient's hold on a transfer while its session opens: one recipient at a time, and no
/// cancel meanwhile. The system's file lock is released when the recipient's `tj` ends, however
/// it ends.
pub(super) struct RecipientClaim {
    /// The locked file, held to keep the lock.
    _lock: File,
    /// Where the holder records itself, a file of its own since a lock keeps other processes
    /// from reading the locked file on Windows.
    record: PathBuf,
}

/// What the launch holding a claim records of itself, for the session that runs under it to
/// find, as one line in the claim's record file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Holder {
    /// The launch's `tj` process.
    process: u32,
    /// The launch, whose label names its Codex threads' instructions.
    launch: TypedUuid<Launch>,
    /// When the launch recorded this, in seconds since the Unix epoch, before it started its
    /// client.
    since: i64,
    /// The folder the client runs in.
    folder: PathBuf,
}

impl Holder {
    /// The record of the launch of this process, `launch`, that starts its client in `folder`.
    pub(super) fn new(launch: TypedUuid<Launch>, since: i64, folder: PathBuf) -> Self {
        Self {
            process: std::process::id(),
            launch,
            since,
            folder,
        }
    }

    /// The record `text` holds, if it holds one.
    fn parse(text: &str) -> Option<Self> {
        // The folder is last and may end in a space, so nothing is trimmed: the record has no
        // line ending.
        let mut fields = text.splitn(4, ' ');
        Some(Self {
            process: fields.next()?.parse().ok()?,
            launch: fields.next()?.parse().ok()?,
            since: fields.next()?.parse().ok()?,
            folder: PathBuf::from(fields.next()?),
        })
    }

    /// Whether `thread` is the first conversation the launch started: no subagent, fork or
    /// later `/new` thread of it is.
    pub(super) fn started(&self, thread: Uuid) -> Result<bool> {
        let program = Program::find()?;
        let mut server = Server::start(program.command(), env!("CARGO_PKG_VERSION"))
            .context("cannot start Codex to read its threads")?;
        let first = binding::first(&mut server, &self.folder, self.since, self.launch)
            .context("cannot find the launch's first Codex thread")?;
        server.close();
        Ok(first == Some(thread))
    }
}

impl std::fmt::Display for Holder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} {} {} {}",
            self.process,
            self.launch,
            self.since,
            self.folder.display()
        )
    }
}

impl RecipientClaim {
    /// The claim on transfer `id` in TJ's state folder `state`, or `None` while another process
    /// holds it. The holder says who it is with [`RecipientClaim::record`].
    pub(super) fn take(state: &Path, id: TypedUuid<Transfer>) -> Result<Option<Self>> {
        let folder = state.join("transfers");
        folder
            .create_private()
            .with_context(|| format!("cannot create {}", folder.display()))?;
        let path = folder.join(format!("{id}.lock"));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {
                let record = folder.join(format!("{id}.holder"));
                // What an earlier holder recorded isn't this one's.
                match std::fs::remove_file(&record) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(anyhow::Error::new(error)
                            .context(format!("cannot clear {}", record.display())));
                    }
                }
                Ok(Some(Self {
                    _lock: file,
                    record,
                }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(anyhow::Error::new(error).context(format!("cannot lock {}", path.display())))
            }
        }
    }

    /// Record who holds the claim, for the session that runs under this process to find.
    pub(super) fn record(&self, holder: &Holder) -> Result<()> {
        std::fs::write(&self.record, holder.to_string())
            .with_context(|| format!("cannot write {}", self.record.display()))
    }

    /// The launch holding transfer `id`'s claim in the state folder `state`, when this process
    /// runs under it and its lock is still held. A record whose launch was killed without
    /// clearing it holds nothing: the system released the lock.
    pub(super) fn holder(state: &Path, id: TypedUuid<Transfer>) -> Option<Holder> {
        let folder = state.join("transfers");
        let holder =
            Holder::parse(&std::fs::read_to_string(folder.join(format!("{id}.holder"))).ok()?)?;
        // Before the lock is asked about, since asking holds it for a moment, which would
        // refuse a recipient that takes the claim just then.
        if !runs_under(holder.process) {
            return None;
        }
        let file = File::open(folder.join(format!("{id}.lock"))).ok()?;
        // A shared lock is refused only while the launch holds the claim exclusively. Any other
        // failure leaves the claim unconfirmed, which counts as gone.
        match file.try_lock_shared() {
            Err(TryLockError::WouldBlock) => Some(holder),
            Ok(()) | Err(TryLockError::Error(_)) => None,
        }
    }
}

impl Drop for RecipientClaim {
    /// The record goes with the claim, while the lock is still held.
    fn drop(&mut self) {
        // A record that stays is refused anyway, once the lock is released.
        let _ = std::fs::remove_file(&self.record);
    }
}

/// Whether this process runs under the process `pid`, as a Codex session's `tj mcp` runs under
/// the `tj` that launched Codex.
fn runs_under(pid: u32) -> bool {
    Ancestor::all().iter().any(|ancestor| ancestor.pid == pid)
}

impl Handoff {
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        // Only a session's own ID counts: a Claude session that lost it can't hand off.
        let caller = invocation.caller.conversation();
        if invocation.caller.client().is_some() && caller.is_none() {
            bail!(
                "tj handoff runs inside a session whose ID is missing, so TJ can't tell who offers"
            );
        }
        if let Some(task) = &self.item {
            if task.trim().is_empty() {
                bail!("the task or item's name can't be blank");
            }
            if self
                .next
                .as_deref()
                .is_some_and(|next| next.trim().is_empty())
            {
                bail!("--next needs the recipient's next action, not a blank one");
            }
        }
        if let Some(cancel) = self.cancel {
            let id = TypedUuid::<Transfer>::from_untyped_uuid(cancel);
            let state = invocation.folders.state()?;
            Service::at(state).reach_running();
            let mut store = Store::open(state)?;
            let handoff = store
                .handoff(id)?
                .with_context(|| format!("no transfer {id}"))?;
            if caller.is_some() && handoff.transfer.sender() != caller {
                bail!("only the session that offered transfer {id} can cancel it");
            }
            let Some(_claim) = RecipientClaim::take(state, id)? else {
                bail!("a recipient is opening transfer {id}, so it can't be cancelled now");
            };
            store.cancel_transfer(id)?;
            println!("Cancelled transfer {id}.");
            return Ok(ExitCode::SUCCESS);
        }
        if let ControlFlow::Break(code) =
            update::require_current(invocation, "handoff", ExitCode::FAILURE)
        {
            return Ok(code);
        }
        let settings = config::File::new(invocation.folders.config()?);
        let terminals: Vec<Box<dyn Terminal>> = if let Some(template) = settings.terminal()? {
            // The desktop starts it there, so there must be one.
            if cfg!(windows) {
                System::detect(|name| std::env::var_os(name))?;
            }
            vec![Box::new(template)]
        } else {
            let (found, default) =
                terminal::detect(|name| std::env::var_os(name), &Ancestor::all());
            if found.is_empty() {
                default.with_context(|| {
                    format!(
                        "TJ can't open the recipient's window; the [terminal] table of {} can \
                         give a command that does",
                        settings.path().display()
                    )
                })?;
            }
            found
        };
        Service::at(invocation.folders.state()?).reach_running();
        let mut store = Store::open(invocation.folders.state()?)?;
        let id = match self.retry {
            Some(retry) => {
                let id = TypedUuid::from_untyped_uuid(retry);
                let handoff = store
                    .handoff(id)?
                    .with_context(|| format!("no transfer {id}"))?;
                if handoff.transfer.state() != State::Offered {
                    bail!(
                        "transfer {id} is {}, not waiting for a recipient",
                        handoff.transfer.state()
                    );
                }
                if caller.is_some() && handoff.transfer.sender() != caller {
                    bail!("only the session that offered transfer {id} can retry it");
                }
                // Another session may have come to own an item while the offer waited.
                let item = &handoff.item;
                let tracked = sessions::items_named(item.name(), item.worktree());
                Self::refuse_owned(
                    &mut store,
                    &Self::or_at(tracked.unwrap_or_default(), item.name(), item.worktree()),
                    item.worktree(),
                    caller,
                )?;
                id
            }
            None => self.offer(invocation, &mut store, caller)?,
        };
        let handoff = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        let item = &handoff.item;
        let items = sessions::items_named(item.name(), item.worktree()).unwrap_or_default();
        let items = Items::new(&items, sessions::tracker(item.worktree()).as_ref());
        let title = item.title().map_or(item.name(), handoff::TabTitle::as_str);
        let title = items.name(title, &items, &Items::default());
        let program = super::runtime::Upgrade::installed()?;
        let command: Vec<OsString> = vec![
            program.into(),
            item.client().as_str().into(),
            "--handoff".into(),
            id.to_string().into(),
        ];
        let environment: Vec<(OsString, OsString)> = PASSED
            .iter()
            .filter_map(|name| std::env::var_os(name).map(|value| ((*name).into(), value)))
            .collect();
        eprintln!("TJ transfer {id}");
        let script = Script::write(
            &invocation.folders.state()?.join("transfers"),
            &title,
            &command,
            &environment,
        )?;
        let tab = Tab {
            title: &title,
            script: &script,
        };
        // As the sender's `tj` started, without what its client added for the commands it runs.
        // The client's process group names that `tj` before the client's session is known.
        // A handoff that outlived the shell that ran it has left that `tj`'s process tree, so then
        // the recorded session names it.
        let clients = store.groups()?;
        let recorded = match caller {
            Some(handle) => store.session(handle)?,
            None => None,
        };
        let sender = Ancestor::all()
            .iter()
            .find_map(|ancestor| {
                clients
                    .iter()
                    .map(|(wrapper, _)| *wrapper)
                    .find(|wrapper| wrapper.pid() == ancestor.pid)
            })
            .or_else(|| recorded?.wrapper())
            .and_then(|wrapper| Table.environment(wrapper))
            .unwrap_or_else(|| std::env::vars_os().collect());
        let mut left = terminals.iter();
        while let Some(terminal) = left.next() {
            match terminal::open(terminal.as_ref(), tab, &sender, &AtomicBool::new(false)) {
                Ok(()) => {
                    if let Some(whereabouts) = terminal.whereabouts(tab) {
                        eprintln!("{whereabouts}");
                    }
                    break;
                }
                // One that may have opened the tab isn't followed by another.
                Err(error @ (TabError::Run { .. } | TabError::Refused { .. }))
                    if left.len() > 0 =>
                {
                    eprintln!("tj: {:#}; trying another way", anyhow::Error::new(error));
                }
                Err(error) => return Err(error.into()),
            }
        }
        let lane = handoff.decision.as_ref().map(|decision| {
            json!({
                "lane": decision.lane.to_string(),
                "model": decision.setting.family().to_string(),
                "effort": decision.setting.effort().as_str(),
                "reason": decision.reason,
            })
        });
        println!(
            "{}",
            json!({
                "transfer": id.to_string(),
                "item": item.name(),
                "state": handoff.transfer.state().to_string(),
                "tab": title,
                "lane": lane,
            })
        );
        eprintln!(
            "Opened the recipient tab \"{title}\" for {}. It takes the item once its client records the session: Claude as it starts, a new Codex thread when it first registers a wait, or once its tab's Codex exits.",
            item.name()
        );
        Ok(ExitCode::SUCCESS)
    }

    /// `items`, those `name` is made of, or when there are none the item of another tracker whose
    /// address it is, in the project of `folder`.
    fn or_at(items: Vec<Reference>, name: &str, folder: &Path) -> Vec<Reference> {
        if items.is_empty() {
            sessions::item_at(name, folder).into_iter().collect()
        } else {
            items
        }
    }

    /// Refuse to hand off any of `items`, of the project of `folder`, that a session owns.
    fn refuse_owned(
        store: &mut Store,
        items: &[Reference],
        folder: &Path,
        caller: Option<Handle>,
    ) -> Result<()> {
        for item in items {
            if let Some(owner) = store.item_owner(item)? {
                let name = item.short(sessions::tracker(folder).as_ref());
                return Err(if caller == Some(owner) {
                    OfferError::OwnItem(name)
                } else {
                    let owner = owner.native_id();
                    OfferError::Owned { name, owner }
                }
                .into());
            }
        }
        Ok(())
    }

    /// Record the offer this command asks for, or find the same one recorded before, and
    /// return its transfer.
    fn offer(
        self,
        invocation: &Invocation,
        store: &mut Store,
        caller: Option<Handle>,
    ) -> Result<TypedUuid<Transfer>> {
        let name = self.item.unwrap_or_default();
        let named_item = self.next.is_some();
        let next = self.next.unwrap_or_else(|| name.clone());
        let (Some(lane), Some(reason)) = (self.lane.as_deref(), self.reason.as_deref()) else {
            bail!(
                "a handoff needs --lane and --reason: the lane is the capability the work needs, \
                 {}, and TJ sets the model and effort",
                Lane::purposes()
            );
        };
        let lane = <Lane as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|candidate| candidate.to_string() == lane)
            .with_context(|| format!("unknown lane {lane:?}: expected one of L1 to L6"))?;
        if reason.trim().is_empty() {
            bail!("--reason says why the work has its lane, so it can't be empty");
        }
        let client = match (invocation.caller.client(), self.host.as_deref()) {
            (Some(client), Some(host)) if host != client.as_str() => {
                bail!("start the handoff from the sender's own client, {client}")
            }
            (Some(client), _) => client,
            (None, Some(host)) => Client::parse(host)?,
            (None, None) => bail!("outside a session, pass --host claude or --host codex"),
        };
        let title = self
            .title
            .as_deref()
            .map(handoff::TabTitle::new)
            .transpose()?;
        let tree = Worktree::discover(invocation.directory()?)?;
        // A named recipient is a saved session of the client, recorded in this worktree, not
        // one nested in it, that nothing has open. It resumes in the folder it was recorded in.
        let (to, directory) = match self.to {
            Some(thread) => {
                let saved = super::recover::saved(thread, Some(client), invocation)?;
                let (handle, folder) = (saved.handle(), saved.directory().to_path_buf());
                let root = |path: &Path| std::fs::canonicalize(path).ok();
                let same = Worktree::discover(&folder)
                    .ok()
                    .and_then(|saved| root(saved.root()))
                    .is_some_and(|saved| Some(saved) == root(tree.root()));
                if !same {
                    bail!(
                        "session {thread} was recorded in {}, which isn't in this worktree, {}",
                        folder.display(),
                        tree.root().display()
                    );
                }
                (Some(handle), Some(folder))
            }
            None => (None, None),
        };
        let ladder = config::File::new(invocation.folders.config()?).ladder()?;
        let decision = Decision {
            lane,
            setting: ladder.setting(lane, client).clone(),
            reason: reason.to_owned(),
        };
        let asked = Sha256::digest(
            [
                lane.to_string().as_str(),
                reason,
                &next,
                &to.map_or_default(|h| h.native_id().to_string()),
            ]
            .join("\0"),
        );
        let input_hash = asked.iter().fold(String::new(), |mut text, byte| {
            // Writing to a `String` can't fail.
            let _ = write!(text, "{byte:02x}");
            text
        });
        let existing = store.handoff_item(tree.root(), &name)?;
        let item = match &existing {
            Some(item) => item.clone(),
            None => Work::restore(
                Uuid::new_v4().simple().to_string(),
                name.clone(),
                client,
                caller,
                tree.root().to_path_buf(),
                None,
                true,
                true,
            ),
        };
        // Only an item's name comes with --next, so a mix there is a mistake, not a task's text.
        let tracked = match sessions::items_named(&name, tree.root()) {
            Err(error) if named_item && existing.is_none() => return Err(error),
            tracked => Self::or_at(tracked.unwrap_or_default(), &name, tree.root()),
        };
        Self::refuse_owned(store, &tracked, tree.root(), caller)?;
        // Once an item's session was linked to it, the link says whose it is.
        let linked = match item.owner() {
            Some(owner) => store
                .session(owner)?
                .is_some_and(|session| session.links().iter().any(|l| tracked.contains(l.item()))),
            None => false,
        };
        let item = if linked { item.released() } else { item };
        for (offer, other) in store.waiting_offers()? {
            let theirs = sessions::items_named(other.name(), other.worktree()).unwrap_or_default();
            let theirs = Self::or_at(theirs, other.name(), other.worktree());
            if other.key() != item.key()
                && let Some(shared) = theirs.iter().find(|theirs| tracked.contains(theirs))
            {
                return Err(OfferError::Outstanding {
                    name: shared.short(sessions::tracker(tree.root()).as_ref()),
                    transfer: offer.id(),
                }
                .into());
            }
        }
        let waiting = store.waiting_offer(item.key(), item.client())?;
        if let Some(waiting) = &waiting
            && waiting.repeats(caller, &next, to)
        {
            let recorded = store.handoff(waiting.id())?.and_then(|h| h.input_hash);
            if recorded.as_deref() != Some(input_hash.as_str()) {
                bail!(
                    "transfer {} offered this with another lane or reason; retry it with tj handoff --retry {}, or cancel it first",
                    waiting.id(),
                    waiting.id()
                );
            }
            return Ok(waiting.id());
        }
        let transfer = Transfer::offer(&item, client, caller, &next, to, waiting.as_ref())?;
        let title = match (item.title(), title) {
            (Some(kept), Some(given)) if *kept != given => {
                eprintln!(
                    "tj: {} already has the tab title {:?}, so --title is ignored",
                    item.name(),
                    kept.as_str()
                );
                None
            }
            (Some(_), _) => None,
            (None, Some(given)) => Some(given),
            (None, None) => bail!(
                "a handoff of {} needs --title: what the work is, in at most {} words and {} characters, to name its tab and session",
                item.name(),
                handoff::TabTitle::WORDS,
                handoff::TabTitle::CHARACTERS
            ),
        };
        store.record_offer(&Offer {
            item: &item,
            new_item: existing.is_none().then(|| NewItem {
                git_dir: tree.git_dir(),
            }),
            transfer: &transfer,
            decision: &decision,
            input_hash: &input_hash,
            title: title.as_ref().map(handoff::TabTitle::as_str),
            prompt: &transfer.assignment(&item),
            directory: directory.as_deref().unwrap_or(item.worktree()),
        })?;
        Ok(transfer.id())
    }
}

/// `tj item status ITEM`: the item's owner, each transfer with its recipient and lane, its pull
/// request waits and each notice's receipt.
pub(crate) fn status(args: &StatusArgs, invocation: &Invocation) -> Result<()> {
    let tree = Worktree::discover(invocation.directory()?)?;
    let mut store = Store::open(invocation.folders.state()?)?;
    let status = store
        .item_status(tree.root(), &args.item)?
        .with_context(|| {
            format!(
                "TJ holds no item {} in {}",
                args.item,
                tree.root().display()
            )
        })?;
    let item = &status.item;
    let owner = item
        .owner()
        .filter(|_| item.is_owned())
        .map(|h| h.native_id().to_string());
    let transfers: Vec<_> = status
        .transfers
        .iter()
        .map(|(transfer, decision)| {
            json!({
                "transfer": transfer.id().to_string(),
                "state": transfer.state().to_string(),
                "sender": transfer.sender().map(|h| h.native_id().to_string()),
                "recipient": transfer.receiver().or(transfer.requested()).map(|h| h.native_id().to_string()),
                "next_action": transfer.next_action(),
                "lane": decision.as_ref().map(|d| d.lane.to_string()),
                "model": decision.as_ref().map(|d| d.setting.family().to_string()),
                "effort": decision.as_ref().map(|d| d.setting.effort().as_str().to_owned()),
                "reason": decision.as_ref().map(|d| d.reason.clone()),
            })
        })
        .collect();
    let waits: Vec<_> = status
        .waits
        .iter()
        .map(|wait| json!({"pr": wait.pr, "condition": wait.condition, "state": wait.state, "error": wait.last_error}))
        .collect();
    let notices: Vec<_> = status
        .notices
        .iter()
        .map(|notice| json!({"message": notice.id, "receipt": notice.receipt}))
        .collect();
    if args.json {
        println!(
            "{}",
            json!({
                "item": item.name(),
                "client": item.client().as_str(),
                "owner": owner,
                "title": item.title().map(handoff::TabTitle::as_str),
                "transfers": transfers,
                "waits": waits,
                "notices": notices,
            })
        );
        return Ok(());
    }
    println!(
        "{} ({}), owned by {}",
        item.name(),
        item.client(),
        owner.as_deref().unwrap_or("no session")
    );
    for (transfer, decision) in &status.transfers {
        let recipient = transfer
            .receiver()
            .or(transfer.requested())
            .map_or_else(|| "a new session".to_owned(), |h| h.native_id().to_string());
        let lane = decision.as_ref().map_or_else(String::new, |d| {
            format!(
                ", lane {} ({} at {})",
                d.lane,
                d.setting.family(),
                d.setting.effort().as_str()
            )
        });
        println!(
            "  transfer {} {} to {recipient}{lane}",
            transfer.id(),
            transfer.state()
        );
    }
    for wait in &status.waits {
        println!(
            "  waits for {} to be {}: {}",
            wait.pr, wait.condition, wait.state
        );
    }
    for notice in &status.notices {
        let receipt = notice.receipt.as_deref().unwrap_or("not yet delivered");
        println!("  notice {}: {receipt}", notice.id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn transfer() -> TypedUuid<Transfer> {
        TypedUuid::new_v4()
    }

    fn holder() -> Holder {
        Holder::new(TypedUuid::new_v4(), 7, PathBuf::from("/work/with space"))
    }

    #[test]
    fn a_claim_held_by_a_launch_this_process_runs_under_names_it() {
        let state = TempDir::new().unwrap();
        let id = transfer();
        let held = RecipientClaim::take(state.path(), id).unwrap().unwrap();
        let record = holder();
        held.record(&record).unwrap();

        let found = RecipientClaim::holder(state.path(), id).unwrap();

        assert_eq!(found, record);
    }

    /// Where `id`'s holder records itself in `state`.
    fn record_of(state: &TempDir, id: TypedUuid<Transfer>) -> PathBuf {
        state.path().join("transfers").join(format!("{id}.holder"))
    }

    #[test]
    fn a_record_whose_lock_is_gone_names_no_launch() {
        let state = TempDir::new().unwrap();
        let id = transfer();
        // A launch that was killed leaves its record, and the system releases its lock.
        drop(RecipientClaim::take(state.path(), id).unwrap().unwrap());
        std::fs::write(record_of(&state, id), holder().to_string()).unwrap();

        assert!(RecipientClaim::holder(state.path(), id).is_none());
    }

    #[test]
    fn a_claim_that_ends_takes_its_record_with_it_and_the_next_holder_starts_clean() {
        let state = TempDir::new().unwrap();
        let id = transfer();
        let held = RecipientClaim::take(state.path(), id).unwrap().unwrap();
        held.record(&holder()).unwrap();
        drop(held);
        assert!(!record_of(&state, id).exists());

        std::fs::write(record_of(&state, id), holder().to_string()).unwrap();
        let next = RecipientClaim::take(state.path(), id).unwrap().unwrap();

        assert!(RecipientClaim::holder(state.path(), id).is_none());
        drop(next);
    }

    #[test]
    fn a_launch_this_process_doesn_t_run_under_names_no_launch() {
        let state = TempDir::new().unwrap();
        let id = transfer();
        let held = RecipientClaim::take(state.path(), id).unwrap().unwrap();
        let mut other = holder();
        // No process has this number, so none of this process's ancestors does.
        other.process = u32::MAX;
        held.record(&other).unwrap();

        assert!(RecipientClaim::holder(state.path(), id).is_none());
    }

    #[test]
    fn a_record_reads_back_whole_even_when_its_folder_ends_in_a_space() {
        let record = Holder::new(TypedUuid::new_v4(), 7, PathBuf::from("/work/proj "));

        assert_eq!(Holder::parse(&record.to_string()), Some(record));
    }

    #[test]
    fn a_record_that_isn_t_a_launch_s_names_none() {
        assert!(Holder::parse("").is_none());
        assert!(Holder::parse("42").is_none());
        assert!(Holder::parse("x 019a0000-0000-7000-8000-0000000000aa 0 /work").is_none());
    }
}
