//! A task or an unowned item opens in its own terminal tab or app chat on the
//! chosen lane. `tj item status` shows what became of it.

use std::{
    ffi::OsString, fmt::Write as _, ops::ControlFlow, path::Path, process::ExitCode,
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tj::{
    agents::usage::Accounts,
    config,
    domain::{
        client::Client,
        item::handoff::{self, Decision, OfferError, State, Transfer, Work},
        lane::Lane,
        session::{Handle, Launch},
        tab::Items,
        tracker::Reference,
        usage::{Asked, Place},
    },
    ipc::runtime::Runtime,
    processes::{Ancestor, Table},
    project::items,
    session::startup::RecipientClaim,
    sqlite::{
        Store,
        handoffs::{self, NewItem, Offer},
    },
    terminal::{
        self, Tab, TabError, Terminal, recover, script::Script, system::System, tmux::ServerFolder,
    },
    update::{gate, program},
    worktree::Worktree,
};
use uuid::Uuid;

use super::Invocation;

/// The variables the recipient's tab gets from the sender, or has cleared where the sender has
/// none, so it runs on the same folders and profiles, since a terminal starts a tab from its own
/// environment.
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

/// The variables by which a program finds the tmux server it runs in or uses.
const SERVER: [&str; 3] = ["TMUX", "TMUX_PANE", "TMUX_TMPDIR"];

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
    /// Keep the work on its lane's own model: when that is at its usage limit, open nothing and
    /// say when it resets, instead of using the next model.
    #[arg(long, conflicts_with_all = ["retry", "cancel"])]
    own_model: bool,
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

/// Where a handoff comes from, by which TJ finds the terminal to open the recipient's tab in.
struct Sender {
    /// The processes it runs under, nearest first.
    ancestors: Vec<Ancestor>,
    /// Its variables.
    environment: Vec<(OsString, OsString)>,
}

impl Sender {
    /// The `tj` that runs the client of the session `caller`, as it started, since its client
    /// isn't given the terminal's address and adds variables of its own; or this process, when
    /// no such `tj` runs or its variables can't be read. TJ's state folder is `state`.
    fn find(store: &mut Store, caller: Option<Handle>, state: &Path) -> Result<Self> {
        // The client's process group names that `tj` before the client's session is known. A
        // handoff that outlived the shell that ran it has left that `tj`'s process tree, so then
        // the recorded session names it.
        let ancestors = Ancestor::all();
        let clients = store.groups()?;
        let recorded = match caller {
            Some(handle) => store.session(handle)?,
            None => None,
        };
        // A client gives its commands another conversation after `/clear`, and a tmux server its
        // agent started is under no `tj`. The folder of that server still names the session.
        let servers = ServerFolder::of_this_process(state);
        let named = match &servers {
            Some(servers) => store.open_launches()?.into_iter().rev().find(|launch| {
                let conversation = launch.session().map(Handle::native_id);
                servers.is_of(launch.id().into_untyped_uuid())
                    || conversation.is_some_and(|id| servers.is_of(id))
            }),
            None => None,
        };
        let above = ancestors.iter().find_map(|ancestor| {
            clients
                .iter()
                .map(|(wrapper, _)| *wrapper)
                .find(|wrapper| wrapper.pid() == ancestor.pid)
        });
        // The first that still runs: a conversation may be recorded under a `tj` that has ended.
        let started = [
            above,
            recorded.and_then(|session| session.wrapper()),
            named.as_ref().map(Launch::wrapper),
        ]
        .into_iter()
        .flatten()
        .find_map(|wrapper| Some((wrapper, Table.environment(wrapper)?)));
        Ok(match started {
            Some((wrapper, environment)) => Self {
                ancestors: Ancestor::of(wrapper.pid()),
                environment,
            },
            None => Self {
                ancestors,
                environment: std::env::vars_os()
                    // The user doesn't see what opens in an agent's own tmux.
                    .filter(|(name, _)| {
                        servers.is_none() || !SERVER.iter().any(|address| name == address)
                    })
                    .collect(),
            },
        })
    }

    /// The value of its variable `name`.
    fn variable(&self, name: &str) -> Option<OsString> {
        self.environment
            .iter()
            .find(|(set, _)| set == name || cfg!(windows) && set.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    }
}

impl Handoff {
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        if self.cancel.is_none()
            && let ControlFlow::Break(code) = gate::require_current(
                &invocation.caller,
                &invocation.folders,
                "handoff",
                ExitCode::FAILURE,
            )
        {
            return Ok(code);
        }
        let answer = self.dispatch(invocation)?;
        println!("{answer}");
        Ok(ExitCode::SUCCESS)
    }

    fn dispatch(self, invocation: &Invocation) -> Result<String> {
        // Only a session's own ID counts: a Claude session that lost it can't hand off.
        let caller = invocation.identified("tj handoff")?;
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
            let mut store = Runtime::of(state).store()?;
            let handoff = store
                .handoff(id)?
                .with_context(|| format!("no transfer {id}"))?;
            if caller.is_some() && !handoff.transfer.sent_by(caller) {
                bail!("only the session that offered transfer {id} can cancel it");
            }
            let Some(_claim) = RecipientClaim::take(state, id)? else {
                bail!("a recipient is opening transfer {id}, so it can't be cancelled now");
            };
            store.cancel_transfer(id)?;
            return Ok(format!("Cancelled transfer {id}."));
        }
        let mut store = Runtime::of(invocation.folders.state()?).store()?;
        let app_launch = match (invocation.context.host(), caller) {
            (Some(host), Some(handle)) => store
                .session(handle)?
                .filter(|s| {
                    s.terminal() == Some(host)
                        && matches!(s.state(), tj::domain::session::State::Active)
                })
                .and_then(|s| s.launch()),
            _ => None,
        };
        let terminal = if app_launch.is_none() {
            let sender = Sender::find(&mut store, caller, invocation.folders.state()?)?;
            let variable = |name: &str| sender.variable(name);
            let settings = config::File::new(invocation.folders.config()?);
            let terminals: Vec<Box<dyn Terminal>> = if let Some(template) = settings.terminal()? {
                // The desktop starts it there, so there must be one.
                if cfg!(windows) {
                    System::detect(variable)?;
                }
                vec![Box::new(template)]
            } else {
                let (found, default) = terminal::detect(variable, &sender.ancestors);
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
            Some((sender, terminals))
        } else {
            None
        };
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
                if caller.is_some() && !handoff.transfer.sent_by(caller) {
                    bail!("only the session that offered transfer {id} can retry it");
                }
                // Another session may have come to own an item while the offer waited.
                let item = &handoff.item;
                Self::refuse_owned(
                    &mut store,
                    &items::offered(&handoff.transfer, item),
                    item.worktree(),
                    caller,
                )?;
                Self::place_again(invocation, &mut store, &handoff)?;
                id
            }
            None => self.offer(invocation, &mut store, caller)?,
        };
        let handoff = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        let item = &handoff.item;
        let items = items::offered(&handoff.transfer, item);
        let items = Items::new(&items, items::tracker(item.worktree()).as_ref());
        let title = item.title().map_or(item.name(), handoff::TabTitle::as_str);
        let title = items.name(title, &items, &Items::default());
        eprintln!("TJ transfer {id}");
        let thread = if let Some(launch) = app_launch {
            let recipient = handoff
                .transfer
                .requested()
                .map(|r| store.session(r))
                .transpose()?
                .flatten();
            // A multiplexed app-server has no session ID on its command line.
            // A live chat has already had its chance to accept a first-turn offer.
            if let Some(session) = &recipient
                && matches!(session.state(), tj::domain::session::State::Active)
                && let Some(wrapper) = session.wrapper()
                && wrapper.is_running(&Table)?
            {
                bail!(
                    "session {} is already open. Close it and retry with tj handoff --retry {id}",
                    session.id()
                );
            }
            let host = recipient.as_ref().and_then(|r| r.terminal());
            if handoff.transfer.requested().is_some() && host.is_none() {
                bail!("the recipient has no recorded app thread");
            }
            Some(
                tj::app::open(invocation.folders.state()?, launch, &handoff, &title, host)
                    .with_context(|| {
                        format!(
                            "cannot open the recipient chat. Retry with tj handoff --retry {id}"
                        )
                    })?,
            )
        } else {
            let (sender, terminals) = terminal.context("no terminal for this handoff")?;
            let program = program::installed()?;
            let command: Vec<OsString> = vec![
                program.into(),
                handoff.client.as_str().into(),
                "--handoff".into(),
                id.to_string().into(),
            ];
            // A client may keep its profile's folder from the commands it runs, while the transfer is
            // in the store that this process's own folders name.
            let environment: Vec<_> = PASSED
                .into_iter()
                .map(|name| {
                    let value = std::env::var_os(name).or_else(|| {
                        let is_profile = ["CLAUDE_CONFIG_DIR", "CODEX_HOME"].contains(&name);
                        is_profile.then(|| sender.variable(name)).flatten()
                    });
                    (name.into(), value)
                })
                .chain(tj::app::SESSION_VARIABLES.map(|name| (name.into(), None)))
                .collect();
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
            let mut left = terminals.iter();
            while let Some(terminal) = left.next() {
                match terminal::open(
                    terminal.as_ref(),
                    tab,
                    &sender.environment,
                    &AtomicBool::new(false),
                ) {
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

            None
        };
        let lane = handoff.decision.as_ref().map(|decision| {
            json!({
                "lane": decision.lane.to_string(),
                "client": handoff.client.as_str(),
                "model": decision.setting.family().to_string(),
                "effort": decision.setting.effort().as_str(),
                "reason": decision.reason,
            })
        });
        let mut receipt = json!({
            "transfer": id.to_string(),
            "item": item.name(),
            "state": handoff.transfer.state().to_string(),
            "tab": title,
            "lane": lane,
        });
        if let Some(thread) = thread {
            receipt["threadId"] = json!(thread);
        } else {
            eprintln!(
                "Opened the recipient tab \"{title}\" for {}. It takes the item once its client records the session: Claude as it starts, a new Codex thread when it first registers a wait, or once its tab's Codex exits.",
                item.name()
            );
        }
        Ok(receipt.to_string())
    }

    pub(super) fn tool(
        invocation: &Invocation,
        task: String,
        title: String,
        lane: String,
        reason: String,
        next: Option<String>,
    ) -> Result<String> {
        gate::require_for_tool(&invocation.folders, "handoff").map_err(anyhow::Error::msg)?;
        Self {
            item: Some(task),
            retry: None,
            cancel: None,
            to: None,
            next,
            title: Some(title),
            lane: Some(lane),
            reason: Some(reason),
            own_model: false,
            host: None,
        }
        .dispatch(invocation)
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
                let name = item.short(items::tracker(folder).as_ref());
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
                let saved = recover::saved(thread, Some(client), &invocation.folders)?;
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
        let input_hash = Self::input_hash(
            lane,
            reason,
            &next,
            to,
            self.own_model,
            client,
            item.client(),
        );
        // Only an item's name comes with --next, so a mix there is a mistake, not a task's text.
        let tracked = match items::named(&name, tree.root()) {
            Err(error) if named_item && existing.is_none() => return Err(error.into()),
            Ok(items) if items.is_empty() && named_item => {
                let other = items::of_any_tracker(&name, tree.root());
                if existing.is_none() {
                    other?.into_iter().collect()
                } else {
                    other.ok().flatten().into_iter().collect()
                }
            }
            tracked => tracked.unwrap_or_default(),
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
            let theirs = items::offered(&offer, &other);
            if other.key() != item.key()
                && let Some(shared) = theirs.iter().find(|theirs| tracked.contains(theirs))
            {
                return Err(OfferError::Outstanding {
                    name: shared.short(items::tracker(tree.root()).as_ref()),
                    transfer: offer.id(),
                }
                .into());
            }
        }
        let waiting = store.waiting_offer(item.key())?;
        if let Some(waiting) = &waiting
            && waiting.repeats(caller, &next, to)
        {
            let recorded = store
                .handoff(waiting.id())?
                .with_context(|| format!("no transfer {}", waiting.id()))?;
            if recorded.input_hash.as_deref() != Some(input_hash.as_str()) {
                bail!(
                    "transfer {} offered this with another lane, reason or --own-model; retry it with tj handoff --retry {}, or cancel it first",
                    waiting.id(),
                    waiting.id()
                );
            }
            Self::place_again(invocation, store, &recorded)?;
            return Ok(waiting.id());
        }
        let transfer = Transfer::offer(&item, caller, &next, to, waiting.as_ref())?;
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
        let asked = Asked {
            client,
            lane,
            own_model: self.own_model,
            resumes: to.is_some(),
        };
        let place = Self::place(invocation, asked, item.worktree())?;
        let prompt = Self::prompt(&transfer, &item, &place);
        let decision = Decision {
            lane,
            setting: place.setting,
            reason: reason.to_owned(),
        };
        store.record_offer(&Offer {
            // As the store holds it, so an item a session took meanwhile is told apart.
            item: existing.as_ref().unwrap_or(&item),
            new_item: existing.is_none().then(|| NewItem {
                git_dir: tree.git_dir(),
            }),
            transfer: &transfer,
            decision: &decision,
            input_hash: &input_hash,
            title: title.as_ref().map(handoff::TabTitle::as_str),
            prompt: &prompt,
            directory: directory.as_deref().unwrap_or(item.worktree()),
        })?;
        Ok(transfer.id())
    }

    /// What an offer was asked with, hashed, so a rerun asking otherwise is told apart: also the
    /// client `from` it was made from, where that isn't `last`, which had the item last.
    fn input_hash(
        lane: Lane,
        reason: &str,
        next: &str,
        to: Option<Handle>,
        own_model: bool,
        from: Client,
        last: Client,
    ) -> String {
        let (lane, to) = (
            lane.to_string(),
            to.map_or_default(|h| h.native_id().to_string()),
        );
        let mut asked = vec![lane.as_str(), reason, next, &to];
        if own_model {
            asked.push("own-model");
        }
        if from != last {
            asked.push(from.as_str());
        }
        Sha256::digest(asked.join("\0"))
            .iter()
            .fold(String::new(), |mut text, byte| {
                // Writing to a `String` can't fail.
                let _ = write!(text, "{byte:02x}");
                text
            })
    }

    /// Where the work opens now, telling the sender when that isn't its lane's own model or a
    /// client can't be chosen.
    fn place(invocation: &Invocation, asked: Asked, folder: &Path) -> Result<Place> {
        // Without its own profile, the client the work is asked from couldn't open it.
        match asked.client {
            Client::Claude => invocation.folders.claude()?,
            Client::Codex => invocation.folders.codex()?,
        };
        let ladder = config::File::new(invocation.folders.config()?).ladder()?;
        let accounts = Accounts {
            folders: &invocation.folders,
            folder,
        };
        let place = asked.place(&ladder, &accounts)?;
        if let Some(unusable) = &place.unusable {
            eprintln!("tj: {}", unusable.display_full());
        }
        if let Some(notice) = place.notice() {
            eprintln!("tj: opening on {notice}");
        }
        Ok(place)
    }

    /// The recipient's first prompt, which says when it isn't on its lane's own model.
    fn prompt(transfer: &Transfer, item: &Work, place: &Place) -> String {
        let assignment = transfer.assignment(item);
        match place.notice() {
            Some(notice) => format!("{assignment}\n\nTJ opened this on {notice}."),
            None => assignment,
        }
    }

    /// Choose again where the waiting offer `handoff` opens, since a limit may have been reached
    /// or reset since it was made.
    fn place_again(
        invocation: &Invocation,
        store: &mut Store,
        handoff: &handoffs::Handoff,
    ) -> Result<()> {
        let Some(decision) = &handoff.decision else {
            return Ok(());
        };
        let transfer = &handoff.transfer;
        let id = transfer.id();
        let last = handoff.item.client();
        // The hash holds how it was asked: from which client, and whether to keep its own model.
        let (client, own_model) = <Client as strum::VariantArray>::VARIANTS
            .iter()
            .flat_map(|&from| [(from, false), (from, true)])
            .find(|&(from, own_model)| {
                let hash = Self::input_hash(
                    decision.lane,
                    &decision.reason,
                    transfer.next_action(),
                    transfer.requested(),
                    own_model,
                    from,
                    last,
                );
                handoff.input_hash.as_ref() == Some(&hash)
            })
            .unwrap_or((last, false));
        let asked = Asked {
            client,
            lane: decision.lane,
            own_model,
            resumes: transfer.requested().is_some(),
        };
        let place = Self::place(invocation, asked, handoff.item.worktree())?;
        let prompt = Self::prompt(transfer, &handoff.item, &place);
        if place.setting == decision.setting && handoff.prompt.as_ref() == Some(&prompt) {
            return Ok(());
        }
        let Some(_claim) = RecipientClaim::take(invocation.folders.state()?, id)? else {
            bail!("a recipient is opening transfer {id}, so it can't move to another model now");
        };
        store.place_offer(id, &place.setting, &prompt)?;
        Ok(())
    }
}

/// `tj item status ITEM`: the item's owner, each transfer with its recipient and lane, its pull
/// request waits and each notice's receipt.
pub(crate) fn status(args: &StatusArgs, invocation: &Invocation) -> Result<()> {
    let tree = Worktree::discover(invocation.directory()?)?;
    let mut store = Runtime::of(invocation.folders.state()?).store()?;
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
                "sender": transfer.sender().map(|sender| sender.to_string()),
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
