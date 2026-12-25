//! `tj handoff`: give a task, or an item no session owns, to a new session in a terminal tab of
//! its own, on the lane's model and effort; and `tj item status`, which shows what became of it.

use std::{
    ffi::OsString, fmt::Write as _, ops::ControlFlow, path::Path, process::ExitCode,
    sync::atomic::AtomicBool,
};

use anyhow::{Context, Result, bail};
use clap::Args;
use newtype_uuid::{GenericUuid, TypedUuid};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tj::{
    agents::prepare::RecipientClaim,
    config,
    domain::{
        agent::NativeId,
        item::handoff::{self, Decision, OfferError, State, Transfer, Work},
        lane::Lane,
        session::Handle,
        tab::Items,
        tracker::Reference,
    },
    folders::Folders,
    ipc::runtime::Runtime,
    processes::{Ancestor, Table},
    project::items,
    sqlite::{
        Store,
        handoffs::{NewItem, Offer},
    },
    terminal::{self, Tab, TabError, Terminal, recover, script::Script, system::System},
    update::{gate, program},
    worktree::Worktree,
};
use uuid::Uuid;

use super::Invocation;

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
    to: Option<NativeId>,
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
    /// The agent, by its name in `tj lanes`, when starting a handoff from a plain shell.
    #[arg(long, value_name = "AGENT", conflicts_with_all = ["retry", "cancel"])]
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

impl Handoff {
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        // Only a session's own ID counts: a Claude session that lost it can't hand off.
        let caller = invocation.caller.conversation();
        if invocation.caller.agent().is_some() && caller.is_none() {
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
            Runtime::of(state).reach_running();
            let mut store = Store::open(state)?;
            let handoff = store
                .handoff(id)?
                .with_context(|| format!("no transfer {id}"))?;
            if caller.is_some() && handoff.transfer.sender() != caller.as_ref() {
                bail!("only the session that offered transfer {id} can cancel it");
            }
            let Some(_claim) = RecipientClaim::take(state, id)? else {
                bail!("a recipient is opening transfer {id}, so it can't be cancelled now");
            };
            store.cancel_transfer(id)?;
            println!("Cancelled transfer {id}.");
            return Ok(ExitCode::SUCCESS);
        }
        if let ControlFlow::Break(code) = gate::require_current(
            &invocation.caller,
            &invocation.folders,
            "handoff",
            ExitCode::FAILURE,
        ) {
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
        Runtime::of(invocation.folders.state()?).reach_running();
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
                if caller.is_some() && handoff.transfer.sender() != caller.as_ref() {
                    bail!("only the session that offered transfer {id} can retry it");
                }
                // Another session may have come to own an item while the offer waited.
                let item = &handoff.item;
                Self::refuse_owned(
                    &mut store,
                    &items::offered(&handoff.transfer, item),
                    item.worktree(),
                    caller.as_ref(),
                )?;
                id
            }
            None => self.offer(invocation, &mut store, caller.as_ref())?,
        };
        let handoff = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        let item = &handoff.item;
        let items = items::offered(&handoff.transfer, item);
        let items = Items::new(&items, items::tracker(item.worktree()).as_ref());
        let title = item.title().map_or(item.name(), handoff::TabTitle::as_str);
        let title = items.name(title, &items, &Items::default());
        let program = program::installed()?;
        let command: Vec<OsString> = vec![
            program.into(),
            item.agent().as_str().into(),
            "--handoff".into(),
            id.to_string().into(),
        ];
        // The recipient runs on the same folders and profiles, since a terminal starts a tab from
        // its own environment.
        let environment: Vec<(OsString, OsString)> = ["PATH", "HOME"]
            .into_iter()
            .chain(Folders::variables())
            .filter_map(|name| std::env::var_os(name).map(|value| (name.into(), value)))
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
        // As the sender's `tj` started, without what its agent added for the commands it runs.
        // The agent's process group names that `tj` before the agent's session is known.
        // A handoff that outlived the shell that ran it has left that `tj`'s process tree, so then
        // the recorded session names it.
        let agents = store.groups()?;
        let recorded = match &caller {
            Some(handle) => store.session(handle)?,
            None => None,
        };
        let sender = Ancestor::all()
            .iter()
            .find_map(|ancestor| {
                agents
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
                "model": decision.setting.model().to_string(),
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
            "Opened the recipient tab \"{title}\" for {}. It takes the item once its agent records the session: as it starts, when it first registers a wait, or once the agent in its tab exits.",
            item.name()
        );
        Ok(ExitCode::SUCCESS)
    }

    /// Refuse to hand off any of `items`, of the project of `folder`, that a session owns.
    fn refuse_owned(
        store: &mut Store,
        items: &[Reference],
        folder: &Path,
        caller: Option<&Handle>,
    ) -> Result<()> {
        for item in items {
            if let Some(owner) = store.item_owner(item)? {
                let name = item.short(items::tracker(folder).as_ref());
                return Err(if caller == Some(&owner) {
                    OfferError::OwnItem(name)
                } else {
                    let owner = owner.native_id().clone();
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
        caller: Option<&Handle>,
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
        let agent = match (invocation.caller.agent(), self.host.as_deref()) {
            (Some(agent), Some(host)) if host != agent.as_str() => {
                bail!("start the handoff from the sender's own agent, {agent}")
            }
            (Some(agent), _) => invocation.agents.of(agent)?,
            (None, Some(host)) => invocation.agents.find(host)?,
            (None, None) => bail!(
                "outside a session, pass --host with the agent: {}",
                invocation.agents.names(" or ")
            ),
        }
        .agent();
        let title = self
            .title
            .as_deref()
            .map(handoff::TabTitle::new)
            .transpose()?;
        let tree = Worktree::discover(invocation.directory()?)?;
        // A named recipient is a saved session of the agent, recorded in this worktree, not
        // one nested in it, that nothing has open. It resumes in the folder it was recorded in.
        let (to, directory) = match self.to {
            Some(thread) => {
                let saved = recover::saved(
                    &thread,
                    Some(agent),
                    &invocation.agents,
                    &invocation.folders,
                )?;
                let (handle, folder) = (saved.handle().clone(), saved.directory().to_path_buf());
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
        let settings = config::File::new(invocation.folders.config()?);
        let ladder = settings.ladder(&invocation.agents)?;
        let decision = Decision {
            lane,
            setting: ladder
                .setting(lane, agent)
                .with_context(|| {
                    format!(
                        "lane {lane} has no model for {agent}: set lanes.{agent}.{lane} in {}",
                        settings.path().display()
                    )
                })?
                .clone(),
            reason: reason.to_owned(),
        };
        let asked = Sha256::digest(
            [
                lane.to_string().as_str(),
                reason,
                &next,
                &to.as_ref().map_or_default(|h| h.native_id().to_string()),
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
                agent.clone(),
                caller.cloned(),
                tree.root().to_path_buf(),
                None,
                true,
                true,
            ),
        };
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
        let waiting = store.waiting_offer(item.key(), item.agent())?;
        if let Some(waiting) = &waiting
            && waiting.repeats(caller, &next, to.as_ref())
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
        let transfer = Transfer::offer(&item, agent, caller.cloned(), &next, to, waiting.as_ref())?;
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
                "model": decision.as_ref().map(|d| d.setting.model().to_string()),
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
                "client": item.agent().as_str(),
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
        item.agent(),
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
                d.setting.model(),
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
