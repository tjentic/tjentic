//! `tj handoff`: give a task, or an item no session owns, to a new session in a terminal tab or
//! app thread of its own, on the lane's model and effort; and `tj item status`, which shows what
//! became of it.

use std::{
    ffi::OsString,
    fmt::{self, Write as _},
    fs::File,
    io::{self, Write as _},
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
    agents::relay,
    app, config,
    domain::{
        client::Client,
        item::handoff::{self, Decision, OfferError, State, Transfer, Work},
        lane::{
            Lane, Reason,
            judgement::{self, Answer, Call, Door, Judgement},
        },
        session::{self, Handle, Launch},
        tab::Items,
        tracker::Reference,
        usage::{Asked, Place},
    },
    folders::{Folders, PathExt as _},
    ipc::runtime::Runtime,
    processes::{Ancestor, Table},
    project::items,
    session::{open::Session, startup::RecipientClaim},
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

use super::{
    Invocation,
    lane::{self, AskedExt as _, PlaceExt as _, SessionExt as _},
};

/// What comes before the model a tab opens on, where that isn't its lane's own.
const OPENING: &str = "opening on";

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
pub(super) fn lane_help() -> String {
    format!(
        "The delegation's lane: the capability the work needs, {}. TJ sets the model and effort.",
        Lane::purposes()
    )
}

/// The full help of the option that takes a tab's title: what it says and how long it may be.
pub(super) fn title_help() -> String {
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
    /// The judgement --lane and --reason answer. In a session, the first call offers nothing: it
    /// prints this, and what to judge the work by.
    #[arg(long, value_name = "ID", conflicts_with_all = ["retry", "cancel"])]
    judgement: Option<Uuid>,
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

    /// Hand `task` on from an app's chat, whose agent names the lane at once.
    pub(super) fn tool(
        invocation: &Invocation,
        task: String,
        title: String,
        lane: String,
        reason: String,
        next: Option<String>,
    ) -> Result<String> {
        let restart = "Please restart the TJ tool server";
        gate::require_for_tool(&invocation.folders, "handoff", restart)
            .map_err(anyhow::Error::msg)?;
        Self {
            item: Some(task),
            retry: None,
            cancel: None,
            to: None,
            next,
            title: Some(title),
            lane: Some(lane),
            reason: Some(reason),
            judgement: None,
            own_model: false,
            host: None,
        }
        .dispatch(invocation)
    }

    /// Do as it says: what the agent or the person reads.
    fn dispatch(self, invocation: &Invocation) -> Result<String> {
        // Only a session's own ID counts: a Claude session that lost it can't hand off.
        let named = invocation.identified("tj handoff")?;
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
        let folders = &invocation.folders;
        let state = folders.state()?;
        let mut store = Runtime::of(state).store()?;
        let session = named
            .map(|named| Session::calling(named, folders, &mut store))
            .transpose()?;
        let caller = session.as_ref().map(Session::conversation);
        if let Some(cancel) = self.cancel {
            let id = TypedUuid::<Transfer>::from_untyped_uuid(cancel);
            let handoff = store
                .handoff(id)?
                .with_context(|| format!("no transfer {id}"))?;
            if let Some(session) = &session
                && !session.offered(&handoff.transfer, folders, &mut store)?
            {
                bail!("only the session that offered transfer {id} can cancel it");
            }
            let Some(_claim) = RecipientClaim::take(state, id)? else {
                bail!("a recipient is opening transfer {id}, so it can't be cancelled now");
            };
            store.cancel_transfer(id)?;
            return Ok(format!("Cancelled transfer {id}."));
        }
        let opener = Opener::find(invocation, &mut store, caller)?;
        let judges = session
            .clone()
            .filter(|session| !session.is_in_app(&invocation.context));
        let opened = match (self.retry, judges) {
            (Some(retry), _) => {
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
                if let Some(session) = &session
                    && !session.offered(&handoff.transfer, folders, &mut store)?
                {
                    bail!("only the session that offered transfer {id} can retry it");
                }
                // Another session may have come to own an item while the offer waited.
                let item = &handoff.item;
                refuse_owned(
                    &mut store,
                    &items::offered(&handoff.transfer, item),
                    item.worktree(),
                    caller,
                )?;
                let notes = Self::place_again(folders, &mut store, &handoff)?;
                let handoff = store
                    .handoff(id)?
                    .with_context(|| format!("no transfer {id}"))?;
                opener.open(folders, handoff, notes)?
            }
            (None, Some(session)) => {
                let judgement = self.judgement;
                let (lane, reason) = (self.lane.clone(), self.reason.clone());
                let own_model = self.own_model;
                let assignment = self.assignment(invocation, caller)?;
                let call = assignment.call();
                let Some(judgement) = judgement else {
                    // Every refusal comes before the question, since its answer couldn't help.
                    let text = assignment.item.clone();
                    assignment.refuse(folders, &mut store)?;
                    let asked = session.judge(
                        folders,
                        &mut store,
                        judgement::Work::Task(text),
                        call,
                        |judgement| {
                            format!(
                                "Nothing was offered. Judge the work by `skill`. If a new tab \
                                 should do it, run the same command again with --judgement \
                                 {judgement} --lane LANE --reason 'WHY'."
                            )
                        },
                    )?;
                    return Ok(asked);
                };
                let (Some(lane), Some(reason)) = (lane, reason) else {
                    bail!("an answer to a judgement needs --lane and --reason");
                };
                let Some(title) = assignment.tab_title(&mut store)? else {
                    bail!("an answer to a judgement needs the --title the first call had");
                };
                let judgement = TypedUuid::from_untyped_uuid(judgement);
                let answer = Answer {
                    place: judgement::Place::Tab {
                        title,
                        context: judgement::Context::Task,
                    },
                    lane: lane::parse(&lane)?,
                    reason: Reason::new(&reason)?,
                };
                let terms = Terms {
                    lane: answer.lane,
                    reason: answer.reason.clone(),
                    own_model,
                };
                let offer = Some(assignment.clone());
                session.answer(invocation, &mut store, judgement, call, answer, offer)?;
                opener.offer_judged(folders, &mut store, assignment, judgement, &terms)?
            }
            (None, None) => {
                if self.judgement.is_some() {
                    bail!("only the session TJ asked can answer a judgement");
                }
                let (Some(lane), Some(reason)) = (self.lane.clone(), self.reason.clone()) else {
                    bail!(
                        "a handoff needs --lane and --reason: the lane is the capability the \
                         work needs, {}, and TJ sets the model and effort",
                        Lane::purposes()
                    );
                };
                let terms = Terms {
                    lane: lane::parse(&lane)?,
                    reason: Reason::new(&reason)?,
                    own_model: self.own_model,
                };
                let assignment = self.assignment(invocation, caller)?;
                let checked = assignment.check(folders, &mut store)?;
                let (id, notes) = if let Some(waiting) = checked.repeated(&mut store, &terms)? {
                    let notes = Self::place_again(folders, &mut store, &waiting)?;
                    (waiting.transfer.id(), notes)
                } else {
                    let id = TypedUuid::new_v4();
                    (id, checked.record(folders, &mut store, id, Some(&terms))?)
                };
                let handoff = store
                    .handoff(id)?
                    .with_context(|| format!("no transfer {id}"))?;
                opener.open(folders, handoff, notes)?
            }
        };
        for note in &opened.notes {
            eprintln!("tj: {note}");
        }
        if opened.now && opened.thread.is_none() {
            eprintln!(
                "Opened the recipient tab \"{}\" for {}. It takes the item once its client records the session: Claude as it starts, a new Codex thread when it first registers a wait, or once its tab's Codex exits.",
                opened.title,
                opened.handoff.item.name()
            );
        }
        Ok(opened.receipt().to_string())
    }

    /// What this command gives away, from the session `sender`, or from a shell.
    fn assignment(self, invocation: &Invocation, sender: Option<Handle>) -> Result<Assignment> {
        let client = match (invocation.caller.client(), self.host.as_deref()) {
            (Some(client), Some(host)) if host != client.as_str() => {
                bail!("start the handoff from the sender's own client, {client}")
            }
            (Some(client), _) => client,
            (None, Some(host)) => Client::parse(host)?,
            (None, None) => bail!("outside a session, pass --host claude or --host codex"),
        };
        Ok(Assignment {
            item: self.item.unwrap_or_default(),
            next: self.next,
            to: self.to,
            copy_of: None,
            folder: None,
            title: self
                .title
                .as_deref()
                .map(handoff::TabTitle::new)
                .transpose()?,
            client,
            sender,
            tree: Worktree::discover(invocation.directory()?)?,
        })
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
    /// or reset since it was made: what to tell of the model, one line each.
    fn place_again(
        folders: &Folders,
        store: &mut Store,
        handoff: &handoffs::Handoff,
    ) -> Result<Vec<String>> {
        let Some(decision) = &handoff.decision else {
            return Ok(Vec::new());
        };
        let transfer = &handoff.transfer;
        let id = transfer.id();
        let last = handoff.item.client();
        let reason = Reason::new(&decision.reason)?;
        // The hash holds how it was asked: from which client, and whether to keep its own model.
        let (client, own_model) = <Client as strum::VariantArray>::VARIANTS
            .iter()
            .flat_map(|&from| [(from, false), (from, true)])
            .find(|&(from, own_model)| {
                let terms = Terms {
                    lane: decision.lane,
                    reason: reason.clone(),
                    own_model,
                };
                let hash = terms.hash(
                    transfer.next_action(),
                    transfer.requested(),
                    handoff.copy_of,
                    (from != last).then_some(from),
                );
                handoff.input_hash.as_ref() == Some(&hash)
            })
            .unwrap_or((last, false));
        let asked = Asked {
            client,
            lane: decision.lane,
            own_model,
            own_client: transfer.requested().is_some() || handoff.copy_of.is_some(),
        };
        let place = asked.place_now(folders, handoff.item.worktree())?;
        let notes = place.notes(OPENING);
        let prompt = Self::prompt(transfer, &handoff.item, &place);
        if place.setting == decision.setting && handoff.prompt.as_ref() == Some(&prompt) {
            return Ok(notes);
        }
        let Some(_claim) = RecipientClaim::take(folders.state()?, id)? else {
            bail!("a recipient is opening transfer {id}, so it can't move to another model now");
        };
        store.place_offer(id, &place.setting, &prompt)?;
        Ok(notes)
    }
}

/// What an offer is made with, beside the work itself.
pub(super) struct Terms {
    /// The capability the work needs.
    pub(super) lane: Lane,
    /// Why.
    pub(super) reason: Reason,
    /// Whether it waits for its lane's own model.
    pub(super) own_model: bool,
}

impl Terms {
    /// What an offer of `next` to `to`, or to a copy of `copy_of`, was asked with, so a rerun
    /// asking otherwise is told apart: also the client it was asked `from`, where that isn't the
    /// one that had the item last.
    fn hash(
        &self,
        next: &str,
        to: Option<Handle>,
        copy_of: Option<Handle>,
        from: Option<Client>,
    ) -> String {
        let (lane, to, copy_of) = (
            self.lane.to_string(),
            to.map_or_default(|to| to.native_id().to_string()),
            copy_of.map(|original| format!("copy-of-{original}")),
        );
        let mut asked = vec![lane.as_str(), self.reason.as_str(), next, &to];
        if self.own_model {
            asked.push("own-model");
        }
        asked.extend(from.map(Client::as_str));
        asked.extend(copy_of.as_deref());
        let hash = Sha256::digest(asked.join("\0"));
        hash.iter().fold(String::new(), |mut text, byte| {
            // Writing to a `String` can't fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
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

/// Work to give a session in a tab of its own, as a command or a tool asked for it.
#[derive(Clone)]
pub(super) struct Assignment {
    /// The task, or with `next` an item's name, or several.
    pub(super) item: String,
    /// The recipient's next action, when `item` names an item.
    pub(super) next: Option<String>,
    /// The saved session to resume as the recipient.
    pub(super) to: Option<Uuid>,
    /// The conversation the recipient opens a copy of.
    pub(super) copy_of: Option<Handle>,
    /// The folder it opens in, where that isn't the worktree's root.
    pub(super) folder: Option<PathBuf>,
    /// What the work is.
    pub(super) title: Option<handoff::TabTitle>,
    /// The client the recipient runs.
    pub(super) client: Client,
    /// The session that gives it, or `None` from a shell.
    pub(super) sender: Option<Handle>,
    /// The worktree it is given in.
    pub(super) tree: Worktree,
}

/// An offer nothing stands in the way of, not yet recorded.
pub(super) struct Checked {
    item: Work,
    /// The item as the store holds it, unless this offer brings it.
    existing: Option<Work>,
    client: Client,
    sender: Option<Handle>,
    next: String,
    to: Option<Handle>,
    copy_of: Option<Handle>,
    /// The folder the recipient opens in, where that isn't the worktree's root.
    directory: Option<PathBuf>,
    title: Option<handoff::TabTitle>,
    /// The item's offer still waiting for a recipient.
    waiting: Option<Transfer>,
    tree: Worktree,
}

impl Assignment {
    /// The call that gives this, for the judgement it asks for.
    pub(super) fn call(&self) -> Call {
        Call::new(
            if self.copy_of.is_some() {
                Door::Fork
            } else {
                Door::Handoff
            },
            [
                &*self.tree.root().to_string_lossy(),
                &self.item,
                self.next.as_deref().unwrap_or_default(),
                &self.to.map_or_default(|to| to.to_string()),
            ],
        )
    }

    /// What its tab is called: the title its item has kept from an earlier tab, or else its own.
    fn tab_title(&self, store: &mut Store) -> Result<Option<handoff::TabTitle>> {
        let item = store.handoff_item(self.tree.root(), &self.item)?;
        let kept = item.and_then(|item| item.title().cloned());
        Ok(kept.or_else(|| self.title.clone()))
    }

    /// Refuse what no answer to a judgement could make an offer.
    pub(super) fn refuse(&self, folders: &Folders, store: &mut Store) -> Result<()> {
        self.clone()
            .check(folders, store)?
            .transfer(TypedUuid::new_v4())
            .map(drop)
    }

    /// Refuse what can't be offered.
    pub(super) fn check(self, folders: &Folders, store: &mut Store) -> Result<Checked> {
        let Self {
            item: name,
            next,
            to,
            copy_of,
            folder,
            title,
            client,
            sender,
            tree,
        } = self;
        let named_item = next.is_some();
        let next = next.unwrap_or_else(|| name.clone());
        // A named recipient is a saved session of the client, recorded in this worktree, not
        // one nested in it, that nothing has open. It resumes in the folder it was recorded in.
        let (to, directory) = match to {
            Some(thread) => {
                let saved = recover::saved(thread, Some(client), folders)?;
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
            None => (None, folder),
        };
        let existing = store.handoff_item(tree.root(), &name)?;
        let item = match &existing {
            Some(item) => item.clone(),
            None => Work::restore(
                Uuid::new_v4().simple().to_string(),
                name.clone(),
                client,
                sender,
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
        refuse_owned(store, &tracked, tree.root(), sender)?;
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
        Ok(Checked {
            waiting: store.waiting_offer(item.key())?,
            item,
            existing,
            client,
            sender,
            next,
            to,
            copy_of,
            directory,
            title,
            tree,
        })
    }
}

impl Checked {
    /// What this offer is asked with on `terms`.
    fn hash(&self, terms: &Terms) -> String {
        let from = (self.client != self.item.client()).then_some(self.client);
        terms.hash(&self.next, self.to, self.copy_of, from)
    }

    /// The same offer made before, on the same `terms`, when it still waits.
    fn repeated(&self, store: &mut Store, terms: &Terms) -> Result<Option<handoffs::Handoff>> {
        let Some(waiting) = &self.waiting else {
            return Ok(None);
        };
        if !waiting.repeats(self.sender, &self.next, self.to) {
            return Ok(None);
        }
        let id = waiting.id();
        let recorded = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        if recorded.input_hash.as_ref() != Some(&self.hash(terms)) {
            bail!(
                "transfer {id} offered this with another lane, reason or --own-model; retry it with tj handoff --retry {id}, or cancel it first"
            );
        }
        Ok(Some(recorded))
    }

    /// The offer as the transfer `id`, unless the item's work stays where it is or has no title.
    fn transfer(&self, id: TypedUuid<Transfer>) -> Result<Transfer> {
        let transfer = Transfer::offer(
            id,
            &self.item,
            self.sender,
            &self.next,
            self.to,
            self.waiting.as_ref(),
        )?;
        if self.item.title().is_none() && self.title.is_none() {
            bail!(
                "a handoff of {} needs --title: what the work is, in at most {} words and {} characters, to name its tab and session",
                self.item.name(),
                handoff::TabTitle::WORDS,
                handoff::TabTitle::CHARACTERS
            );
        }
        Ok(transfer)
    }

    /// Record the offer as the transfer `id`: on `terms`, for the first model with room, or
    /// without any, for a copy that keeps its original's model. Returns what to tell of the model,
    /// one line each.
    pub(super) fn record(
        &self,
        folders: &Folders,
        store: &mut Store,
        id: TypedUuid<Transfer>,
        terms: Option<&Terms>,
    ) -> Result<Vec<String>> {
        let item = &self.item;
        let transfer = self.transfer(id)?;
        let title = match (item.title(), &self.title) {
            (Some(kept), Some(given)) if kept != given => {
                eprintln!(
                    "tj: {} already has the tab title {:?}, so --title is ignored",
                    item.name(),
                    kept.as_str()
                );
                None
            }
            (Some(_), _) => None,
            (None, given) => given.as_ref(),
        };
        let (prompt, decision, notes) = match terms {
            Some(terms) => {
                let asked = Asked {
                    client: self.client,
                    lane: terms.lane,
                    own_model: terms.own_model,
                    own_client: self.to.is_some() || self.copy_of.is_some(),
                };
                let place = asked.place_now(folders, item.worktree())?;
                let decision = Decision {
                    lane: terms.lane,
                    setting: place.setting.clone(),
                    reason: terms.reason.as_str().to_owned(),
                };
                (
                    Handoff::prompt(&transfer, item, &place),
                    Some((decision, self.hash(terms))),
                    place.notes(OPENING),
                )
            }
            None => (transfer.assignment(item), None, Vec::new()),
        };
        store.record_offer(&Offer {
            // As the store holds it, so an item a session took meanwhile is told apart.
            item: self.existing.as_ref().unwrap_or(item),
            new_item: self.existing.is_none().then(|| NewItem {
                git_dir: self.tree.git_dir(),
            }),
            transfer: &transfer,
            decision: decision
                .as_ref()
                .map(|(decision, hash)| (decision, hash.as_str())),
            title: title.map(handoff::TabTitle::as_str),
            prompt: &prompt,
            directory: self.directory.as_deref().unwrap_or(item.worktree()),
            copy_of: self.copy_of,
        })?;
        Ok(notes)
    }
}

/// How a recipient opens from here.
pub(super) enum Opener {
    /// In a tab of its own.
    Tab(Tabs),
    /// In a chat of its own, which the relay of the sender's launch opens in the same app.
    Chat(TypedUuid<Launch>),
}

/// How a tab opens from here: the terminals to try, best first.
pub(super) struct Tabs {
    terminals: Vec<Box<dyn Terminal>>,
    sender: Sender,
    /// The recipient's variables, where one without a value is cleared.
    environment: Vec<(OsString, Option<OsString>)>,
}

/// An offer and what became of its tab or chat.
pub(super) struct Opened {
    handoff: handoffs::Handoff,
    title: String,
    /// The app's own name for the chat it opened in.
    thread: Option<String>,
    /// Whether the tab opened now, rather than for the same call before.
    now: bool,
    /// Why it runs on another model than its lane's own, and where it is when no screen shows it,
    /// one line each.
    notes: Vec<String>,
}

impl Opener {
    /// How the session `caller`, or a shell, opens a recipient.
    pub(super) fn find(
        invocation: &Invocation,
        store: &mut Store,
        caller: Option<Handle>,
    ) -> Result<Self> {
        if let (Some(host), Some(caller)) = (invocation.context.host(), caller) {
            let chat = store
                .session(caller)?
                .filter(|session| {
                    session.host() == Some(host)
                        && matches!(session.state(), session::State::Active)
                        && session.wrapper().is_some_and(relay::runs)
                })
                .and_then(|session| session.launch());
            if let Some(chat) = chat {
                return Ok(Self::Chat(chat));
            }
        }
        Tabs::find(invocation, store, caller).map(Self::Tab)
    }

    /// Make the offer `judgement` was answered with, once, and open its tab, once: the same
    /// answer again finishes only what is missing.
    pub(super) fn offer_judged(
        &self,
        folders: &Folders,
        store: &mut Store,
        assignment: Assignment,
        judgement: TypedUuid<Judgement>,
        terms: &Terms,
    ) -> Result<Opened> {
        let id = TypedUuid::from_untyped_uuid(judgement.into_untyped_uuid());
        let mut notes = Vec::new();
        if store.handoff(id)?.is_none() {
            let made = assignment
                .check(folders, store)
                .and_then(|checked| checked.record(folders, store, id, Some(terms)));
            match made {
                Ok(told) => notes = told,
                // The same answer given at the same moment may have made it first.
                Err(_) if store.handoff(id)?.is_some() => {}
                Err(error) => return Err(error),
            }
        }
        let handoff = store
            .handoff(id)?
            .with_context(|| format!("no transfer {id}"))?;
        if handoff.transfer.state() == State::Cancelled {
            bail!("transfer {id} was cancelled; ask again to offer the work");
        }
        let opening = Opening::take(folders.state()?, id)?;
        if handoff.transfer.state() == State::Accepted || opening.done()? {
            return Ok(Opened {
                title: Self::title(&handoff),
                handoff,
                thread: None,
                now: false,
                notes,
            });
        }
        let opened = self.open(folders, handoff, notes)?;
        opening.finish()?;
        Ok(opened)
    }

    /// The name of the tab of `handoff`'s recipient.
    fn title(handoff: &handoffs::Handoff) -> String {
        let item = &handoff.item;
        let items = items::offered(&handoff.transfer, item);
        let items = Items::new(&items, items::tracker(item.worktree()).as_ref());
        let title = item.title().map_or(item.name(), handoff::TabTitle::as_str);
        items.name(title, &items, &Items::default())
    }

    /// Open `handoff`'s recipient, of whose model there is `notes` to tell.
    pub(super) fn open(
        &self,
        folders: &Folders,
        handoff: handoffs::Handoff,
        mut notes: Vec<String>,
    ) -> Result<Opened> {
        let id = handoff.transfer.id();
        let title = Self::title(&handoff);
        eprintln!("TJ transfer {id}");
        let thread = match self {
            Self::Chat(launch) => {
                Some(app::open(folders.state()?, *launch, id).with_context(|| {
                    format!("cannot open the recipient chat. Retry with tj handoff --retry {id}")
                })?)
            }
            Self::Tab(tabs) => {
                notes.extend(tabs.open(folders, &handoff, &title)?);
                None
            }
        };
        Ok(Opened {
            handoff,
            title,
            thread,
            now: true,
            notes,
        })
    }
}

impl Tabs {
    /// How the session `caller`, or a shell, opens a tab.
    fn find(invocation: &Invocation, store: &mut Store, caller: Option<Handle>) -> Result<Self> {
        let sender = Sender::find(store, caller, invocation.folders.state()?)?;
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
        // A client may keep its profile's folder from the commands it runs, while the transfer is
        // in the store that this process's own folders name.
        let environment = PASSED
            .into_iter()
            .map(|name| {
                let value = std::env::var_os(name).or_else(|| {
                    let is_profile = ["CLAUDE_CONFIG_DIR", "CODEX_HOME"].contains(&name);
                    is_profile.then(|| sender.variable(name)).flatten()
                });
                (name.into(), value)
            })
            .chain(app::SESSION_VARIABLES.map(|name| (name.into(), None)))
            .collect();
        Ok(Self {
            terminals,
            sender,
            environment,
        })
    }

    /// Open the tab `title` of `handoff`'s recipient: where it is, when no screen shows it.
    fn open(
        &self,
        folders: &Folders,
        handoff: &handoffs::Handoff,
        title: &str,
    ) -> Result<Option<String>> {
        let id = handoff.transfer.id();
        let command: Vec<OsString> = vec![
            program::installed()?.into(),
            handoff.client.as_str().into(),
            "--handoff".into(),
            id.to_string().into(),
        ];
        let script = Script::write(
            &folders.state()?.join("transfers"),
            title,
            &command,
            &self.environment,
        )?;
        let tab = Tab {
            title,
            script: &script,
        };
        let mut left = self.terminals.iter();
        while let Some(terminal) = left.next() {
            match terminal::open(
                terminal.as_ref(),
                tab,
                &self.sender.environment,
                &AtomicBool::new(false),
            ) {
                Ok(()) => return Ok(terminal.whereabouts(tab)),
                // One that may have opened the tab isn't followed by another.
                Err(error @ (TabError::Run { .. } | TabError::Refused { .. }))
                    if left.len() > 0 =>
                {
                    eprintln!("tj: {:#}; trying another way", anyhow::Error::new(error));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }
}

impl Opened {
    /// What there is to tell beside that it opened, one line each.
    pub(super) fn notes(&self) -> &[String] {
        &self.notes
    }

    /// What `tj handoff` prints for the agent that ran it.
    fn receipt(&self) -> serde_json::Value {
        let lane = self.handoff.decision.as_ref().map(|decision| {
            json!({
                "lane": decision.lane.to_string(),
                "client": self.handoff.client.as_str(),
                "model": decision.setting.family().to_string(),
                "effort": decision.setting.effort().as_str(),
                "reason": decision.reason,
            })
        });
        let mut receipt = json!({
            "transfer": self.handoff.transfer.id().to_string(),
            "item": self.handoff.item.name(),
            "state": self.handoff.transfer.state().to_string(),
            "tab": self.title,
            "lane": lane,
        });
        if let Some(thread) = &self.thread {
            receipt["threadId"] = json!(thread);
        }
        receipt
    }
}

impl fmt::Display for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let had = if self.now { "Opened" } else { "Already opened" };
        write!(f, "{had} \"{}\"", self.title)?;
        if let Some(decision) = &self.handoff.decision {
            write!(f, " on {} · {}", decision.lane, decision.setting)?;
        }
        if self.handoff.copy_of.is_some() {
            write!(f, ", as a copy of this conversation")?;
        }
        write!(f, ".")
    }
}

/// The one opening of a judged offer's tab. The system releases its lock when this process ends,
/// however it ends, so a repeat finishes an opening that was cut short.
struct Opening(File);

impl Opening {
    /// Hold the opening of the tab of the transfer `id`, waiting for another call that does.
    fn take(state: &Path, id: TypedUuid<Transfer>) -> Result<Self> {
        let folder = state.join("transfers");
        let path = folder.join(format!("{id}.tab"));
        let opening = || {
            folder.create_private()?;
            let file = File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)?;
            file.lock()?;
            Ok::<_, io::Error>(file)
        };
        Ok(Self(opening().with_context(|| {
            format!("cannot hold {}", path.display())
        })?))
    }

    /// Whether the tab was opened before.
    fn done(&self) -> Result<bool> {
        Ok(self.0.metadata()?.len() > 0)
    }

    /// Record that the tab was opened.
    fn finish(mut self) -> Result<()> {
        writeln!(self.0, "opened").context("cannot record that the tab opened")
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
