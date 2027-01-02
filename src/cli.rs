//! Routes TJ commands to the services that manage projects, sessions and delegated work.

mod arguments;
mod codex;
mod fork;
mod handoff;
mod hook;
mod items;
mod lane;
mod lanes;
mod mcp;
mod recover;
mod report;
mod restart;
mod review;
mod runtime;
mod selection;
mod sessions;
mod skills;
mod subagent;
#[cfg(unix)]
mod terminal;
mod trust;
mod usage;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Args, Parser, Subcommand};
use comfy_table::{Table, presets};
use easy_ext::ext;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::Entry},
    fs::{File, OpenOptions, TryLockError},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use tj::{
    agents::{
        self,
        claude::{self, questions::consent::Consent, watch::Monitor},
        codex::watch::{PrepareError, Queue},
        notices::Transport,
        trust::Trust,
    },
    domain::{
        client::Client,
        forge::IssueRef,
        owner::Owner,
        session::{Caller, Handle, Role},
        tracker::Reference,
        wait::{Candidate, ItemName},
    },
    escape::StrExt as _,
    folders::Folders,
    gates::{items::ownership::Change, pull_requests::overlap},
    github,
    history::claude::Profile,
    ipc::{link::Failure, runtime::Runtime},
    processes::{Ancestor, Table as Processes, signals::refuse_other_agents},
    session::{
        open::{FindError, Session},
        startup::{self, Opening, RecipientClaim},
    },
    sqlite::{
        Store, Superseded, lock,
        waits::{BindError, Binding},
    },
    update::{outdated::Outdated, program},
    worktree::Worktree,
};
use uuid::Uuid;

/// How long the poller waits between rounds at first, and at most.
const FIRST_INTERVAL: Duration = Duration::from_secs(15);
const LAST_INTERVAL: Duration = Duration::from_mins(2);
/// How long the poller waits for the starting session's request before its first round.
const FIRST_ROUND_WAIT: Duration = Duration::from_secs(1);

// `tj`'s arguments: no doc comment, which clap would show as `tj --help`'s description.
#[derive(Parser)]
#[command(name = "tj", version = concat!(env!("CARGO_PKG_VERSION"), " ", env!("TJ_COMMIT")))]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Action,
}

/// What every command runs with, which `main` resolves once.
pub(crate) struct Invocation {
    pub(crate) context: tj::session::context::Context,
    /// Who runs the command.
    pub(crate) caller: Caller,
    /// TJ's folders and the clients' profiles.
    pub(crate) folders: Folders,
    /// The folder the command runs from, which a command that doesn't use it may run without.
    pub(crate) directory: std::io::Result<PathBuf>,
}

impl Invocation {
    /// A thread without its agent ID must not inherit a person's permission to move work.
    fn identified(&self, command: &str) -> Result<Option<Handle>> {
        let caller = self.caller.conversation();
        if caller.is_none() && (self.caller.client().is_some() || self.context.host().is_some()) {
            bail!("{command} runs inside a session whose ID is missing, so TJ can't tell who asks");
        }
        Ok(caller)
    }

    /// The folder the command runs from, for the commands that use it.
    pub(crate) fn directory(&self) -> Result<&Path> {
        self.directory
            .as_deref()
            .map_err(|error| anyhow::anyhow!("cannot read the current folder: {error}"))
    }
}

/// The session a wait or a watch is for: the caller's own, unless a plain shell names one.
#[derive(Args)]
struct Address {
    /// The session's client [default: the client whose session runs tj]
    #[arg(long, value_parser = Client::parse)]
    host: Option<Client>,
    /// The session's conversation ID [default: the conversation that runs tj]
    #[arg(long)]
    thread: Option<Uuid>,
}

impl Address {
    /// The session these arguments and the caller name, in its client's profile.
    fn owner(self, invocation: &Invocation) -> Result<Owner> {
        let client = client(&invocation.caller, self.host)?;
        let calling = invocation
            .caller
            .conversation()
            .filter(|conversation| conversation.client() == client)
            .map(tj::domain::session::Handle::native_id);
        let thread = match (calling, self.thread) {
            (Some(calling), Some(named)) if calling != named => bail!(
                "tj runs in {client} conversation {calling}, so --thread {named} names another"
            ),
            (Some(thread), _) | (None, Some(thread)) => thread,
            (None, None) => {
                bail!("no {client} conversation runs tj, so pass --thread with the session's ID")
            }
        };
        let profile = match client {
            Client::Claude => invocation.folders.claude()?,
            Client::Codex => invocation.folders.codex()?,
        };
        Ok(Owner::new(client, profile.to_path_buf(), thread)?)
    }
}

/// The client a command acts for: the caller's, or the one `named` from a plain shell.
fn client(caller: &Caller, named: Option<Client>) -> Result<Client> {
    match (caller.client(), named) {
        (Some(calling), Some(named)) if calling != named => bail!(
            "tj runs in a {} session, so --host {named} names another client",
            calling.product()
        ),
        (Some(client), _) | (None, Some(client)) => Ok(client),
        (None, None) => bail!("no client's session runs tj, so pass --host"),
    }
}

/// Text printed as part of a command to run.
#[ext(StrExt)]
impl str {
    /// This text as one POSIX shell word, quoted when it holds anything but plain characters.
    fn shell_word(&self) -> String {
        // Only a NUL can't be quoted, and no path holds one.
        shlex::try_quote(self).map_or_else(|_| self.to_owned(), Cow::into_owned)
    }
}

/// The tables that commands print.
#[ext(TableExt)]
impl Table {
    /// The rows as aligned columns two spaces apart, without borders or trailing spaces.
    fn aligned(&self) -> String {
        let mut table = self.clone();
        table.load_style(presets::NOTHING);
        for column in table.column_iter_mut() {
            column.set_padding((0, 2));
        }
        table.trim_fmt()
    }
}

#[derive(Subcommand)]
enum Action {
    /// Prepare terminal and app commands and check this project's pinned standards.
    Setup(arguments::GitHubApi),
    /// Refresh the agent programs to choose in an app, and print their paths.
    Agents,
    #[command(hide = true)]
    Relay {
        #[arg(long)]
        protocol: u32,
        #[arg(long)]
        prepare: bool,
        #[command(flatten)]
        api: arguments::GitHubApi,
    },
    /// Open Claude Code in the current folder, with the project's plugins at their pins and TJ's
    /// tools.
    ///
    /// The plugins are the ones the project and the clone's personal layer select from the
    /// marketplace either declares, at the commits it pins; TJ adds no standards plugin of its
    /// own. TJ asks once whether you trust the repository, for every agent, and starts nothing
    /// until you do. A plugin that can't be had at its pin stops the start, naming it. Exits with
    /// Claude Code's own exit code. Resume a session with `tj recover`.
    Claude(arguments::Launch),
    /// Open Codex in the current folder, with the project's plugins at their pins and TJ's
    /// tools.
    ///
    /// The plugins are the ones the project and the clone's personal layer select from the
    /// marketplace either declares, at the commits it pins; TJ adds no standards plugin of its
    /// own. TJ asks once whether you trust the repository, for every agent, and starts nothing
    /// until you do. A plugin that can't be had at its pin stops the start, naming it. Exits with
    /// Codex's own exit code. Resume a session with `tj recover`.
    Codex(arguments::Launch),
    /// Say whether you trust every project on this computer, or everything in one folder.
    ///
    /// TJ starts no agent in a project you haven't trusted, because what it holds can run commands
    /// as you. Without a folder, one yes covers every project on this computer, now and later, for
    /// every agent TJ starts. With one, it covers that folder and everything in it, and TJ also
    /// asks about any folder above it that needs a yes of its own.
    ///
    /// Run it again and answer no to take the yes back. Other yeses stay, and TJ lists them. Where
    /// a wider yes covers the folder, TJ names that one, and asks only about what that leaves.
    /// Conversations already open go on until they next start.
    Trust(trust::Trusting),
    /// List saved Claude and Codex conversations, or search their text.
    Recover(recover::Recover),
    /// Give a task, or an item no session owns, to a new session in a terminal tab of its own.
    ///
    /// The recipient runs on the sender's client, in the item's worktree, on the model and
    /// effort TJ sets from --lane, with the assignment as its first prompt. It takes the item
    /// once its client records the session. An item a session owns stays in that session's tab.
    ///
    /// It works in any terminal, on Linux, macOS and Windows: the tab opens beside yours where the
    /// terminal lets TJ open one, and otherwise in a window of your default terminal. To open it
    /// another way, set `command` in the [terminal] table of your config.toml.
    Handoff(handoff::Handoff),
    /// Query recorded sessions, their tracker links and worktree claims.
    #[command(subcommand)]
    Sessions(sessions::Command),
    /// Create tracker items once, in the tracker the project selects.
    #[command(name = "item")]
    Items(Box<items::Items>),
    /// Judge who does a piece of work, and on which lane, before a session starts it, or list what
    /// was judged.
    ///
    /// A session's agent runs it twice: with WORK, which starts nothing and prints what to judge
    /// it by, then with --judgement and the answer, which TJ acts on. Without either it lists each
    /// judgement, and what the sessions that made it, or that it started, have spent.
    Lane(lane::Arguments),
    /// Copy a conversation, with all it knows, to do one task: in a tab of its own, or as a
    /// subagent.
    ///
    /// The copy knows everything the conversation holds so far, may do without asking what that
    /// session may, and does only TASK. The session it copies goes on as it was, and keeps its
    /// items. An agent copies its own conversation, and judges the task's lane first. From any
    /// shell, copy a session with --from.
    Fork(fork::Arguments),
    /// Restart a session in its tab, with its project's skills and settings as they are now.
    ///
    /// It waits for the session's turn to end, closes the client and opens the same conversation
    /// again in the same tab, on the newest model of the family it ran on, with the effort and
    /// permissions it had. An agent restarts its own session and then goes on. Name another
    /// session to restart it from any shell. What the session runs in the background ends with it,
    /// and so does a message half typed in it.
    Restart(restart::Arguments),
    /// Print each lane's model and effort for each client, after the [lanes] table of your
    /// config.toml.
    ///
    /// Only the [lanes] table of tjentic/config.toml in your settings folder is read here. Its
    /// [claude] table, which sets the permission mode TJ opens Claude Code in, is read by
    /// `tj claude`, `tj recover` and a handoff's recipient, and its [terminal] table, which sets
    /// how a tab opens, by `tj handoff`.
    Lanes,
    /// Print how much of your Claude and Codex plans is used and left, and when each window resets.
    ///
    /// TJ asks each client about the account it is signed in with, which takes a few seconds and
    /// uses no model. Times are in your time zone. A client that isn't installed, isn't signed in
    /// or has no plan says so, and the other is still shown.
    Usage(usage::Arguments),
    /// Print the plugins this project's sessions load, and the commit the marketplace pins each
    /// to.
    ///
    /// The project is the Git worktree of the current folder. Its selection is read from
    /// .claude/settings.json and .codex/config.toml, which must enable the same plugins unless
    /// Codex's enables none: those of the default branch, and those this branch adds. They come
    /// from the marketplace on GitHub that .claude/settings.json declares under
    /// extraKnownMarketplaces; plugins of any other are left out and named. The plugins listed in
    /// tjentic/config.toml in the repository's Git folder are added, and it can declare a
    /// marketplace too. The pins are the marketplace's on GitHub now, or as TJ last read them when
    /// GitHub can't be asked.
    Selection(arguments::GitHubApi),
    /// Check when a publisher's skills load, or ask which skills a step brings.
    #[command(subcommand)]
    Skills(skills::Command),
    /// Print every error TJ recorded, by number, with its session, the tj and client versions,
    /// the command and its output.
    Report,
    /// Review a pull request's head and set its review status.
    ///
    /// The first review reads the whole pull request, from its merge base to its head, in a new
    /// detached checkout. A later one reads only what changed since the last review, and the
    /// whole pull request again after a rebase, a retarget or a conflicted merge, or on a more
    /// capable lane than it was reviewed on when nothing new was pushed. It posts the findings
    /// as a comment, which tracks them by ID until they're fixed, waived or filed, and sets the
    /// head's `review` status. Run it from a clone of the pull request's repository.
    /// Exits 0 when nothing blocks, 1 when a finding does, and 2 when the review didn't finish.
    Review(review::Review),
    /// Serve TJ's tools to the client that starts it, over MCP on standard input and output.
    #[command(hide = true)]
    Mcp(mcp::Mcp),
    /// Run a subagent to its end, as the tab whose agent asked for it starts it.
    #[command(hide = true)]
    Subagent(subagent::Arguments),
    /// Start a terminal so that it runs under no session.
    #[cfg(unix)]
    #[command(name = tj::terminal::stay::unix::COMMAND, hide = true)]
    Terminal(terminal::Arguments),
    /// Answer a client that asks before it runs a tool, as the hook TJ gives it.
    #[command(hide = true)]
    Hook(hook::Hook),
    #[command(flatten)]
    Workflow(Workflow),
}

#[derive(Subcommand)]
enum Workflow {
    Init,
    /// Connect to the runtime for the state folder, starting it when none answers.
    Ensure,
    /// Run as the background runtime: the one process every session connects to.
    #[command(hide = true)]
    Runtime {
        /// Seconds to stay with no session and no wait before exiting.
        #[arg(long, default_value_t = 30)]
        grace: u64,
    },
    Reconcile,
    /// Wait for the pull request that closes an item, from the current folder's worktree.
    Register {
        #[command(flatten)]
        owner: Address,
        #[arg(long)]
        item: String,
        #[arg(long)]
        issue: String,
    },
    /// Print a session's review notices, and the items filed for it, as lines of JSON as they
    /// arrive: the calling session's, or the one a shell names.
    Watch {
        #[command(flatten)]
        owner: Address,
        /// Return after the first notice or message.
        #[arg(long)]
        once: bool,
    },
}

fn deliver<T: Transport>(
    db: &mut Store,
    adapter: &T,
    owner: Option<&Owner>,
    once: bool,
) -> Result<bool> {
    let mut delivered = false;
    let mut last_failure = None;
    for notice in db.notices(T::HOST, owner)? {
        // A notice remains pending during the read-only preflight, including across crashes.
        let failure = if let Err(error) = adapter.prepare(&notice) {
            anyhow::Error::new(error)
        } else {
            let Some(claim) = db.begin_submission(&notice)? else {
                continue;
            };
            let submission = adapter.send(&notice);
            lock::outlast(None, || {
                db.finish(&claim, &submission).map_err(anyhow::Error::from)
            })?;
            match submission {
                Ok(_) => {
                    delivered = true;
                    if once {
                        break;
                    }
                    continue;
                }
                Err(error) => anyhow::Error::new(error),
            }
        }
        .context(format!(
            "review notice {} for {}",
            notice.id().get(),
            notice.item().as_str()
        ));
        if let Some(previous) = last_failure.replace(failure) {
            eprintln!("{previous:#}");
        }
    }
    if let Some(error) = last_failure {
        if once && delivered {
            eprintln!("{error:#}");
        } else {
            return Err(error);
        }
    }
    Ok(delivered)
}

/// Give `session` each message waiting for it, and say whether it was given any; only the first
/// when `once`. Nothing is claimed where `adapter` can't reach a running session.
fn tell<T: Transport>(db: &mut Store, adapter: &T, session: Handle, once: bool) -> Result<bool> {
    let mut told = false;
    for message in db.pending_messages(session)? {
        adapter.can_tell()?;
        if !db.claim_message(&message)? {
            continue;
        }
        let submission = adapter.tell(&message);
        lock::outlast(None, || {
            db.finish_message(&message, &submission)
                .map_err(anyhow::Error::from)
        })?;
        submission.with_context(|| format!("message {} for {session}", message.id()))?;
        told = true;
        if once {
            break;
        }
    }
    Ok(told)
}

/// What the runtime tells its poller thread.
enum Signal {
    /// Read the waits now: a session connected, and may have registered one.
    Poll,
    /// Finish the round and any delivery in progress, then return.
    Stop,
}

impl Signal {
    /// The signal to act on, given the ones queued behind this one: a `Stop` behind a `Poll`
    /// wins, so a runtime that is leaving starts no new round.
    fn settle(self, queued: &mpsc::Receiver<Self>) -> Self {
        if matches!(self, Self::Stop) {
            return Self::Stop;
        }
        loop {
            match queued.try_recv() {
                Ok(Self::Poll) => {}
                Ok(Self::Stop) | Err(mpsc::TryRecvError::Disconnected) => return Self::Stop,
                Err(mpsc::TryRecvError::Empty) => return Self::Poll,
            }
        }
    }
}

/// The Claude whose session runs this process, as it records what it has open.
struct Showing {
    profile: Profile,
    /// This process and those above it, one of which it is.
    above: Vec<u32>,
}

impl Showing {
    /// The one that keeps its conversations in `profile`.
    fn under(profile: &Path) -> Self {
        Self {
            profile: Profile::new(profile.to_path_buf()),
            above: Ancestor::all().iter().map(|above| above.pid).collect(),
        }
    }

    /// The conversation it has open now, and the process that started it, unless a plain shell
    /// runs this process.
    fn conversation(&self) -> Option<(Uuid, Option<u32>)> {
        self.above.iter().enumerate().find_map(|(at, &pid)| {
            let open = self.profile.conversation_of(&[pid], &Processes)?;
            Some((open, self.above.get(at + 1).copied()))
        })
    }

    /// Whether a Claude has `owner`'s conversation open.
    fn is_elsewhere(&self, owner: &Owner) -> bool {
        let running = self.profile.running(owner.thread(), &Processes);
        running.is_ok_and(|process| process.is_some())
    }
}

struct Service {
    state: PathBuf,
    /// The background runtime of the state folder.
    runtime: Runtime,
    github: github::Client,
}

impl Service {
    /// The service of the state folder `state`.
    fn at(state: &Path) -> Self {
        Self {
            state: state.to_path_buf(),
            runtime: Runtime::of(state),
            github: github::Client,
        }
    }

    fn observe(&self, db: &mut Store) -> Result<()> {
        for mut wait in db.waits()? {
            match self.github.read(wait.issue()) {
                Ok(links) => {
                    wait.observe(&links)?;
                    db.save(&mut wait)?;
                }
                Err(error) => {
                    db.record_error(&wait, &format!("{:#}", anyhow::Error::new(error)))?;
                }
            }
        }
        Ok(())
    }

    fn lock_file(&self, name: &str) -> io::Result<File> {
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.state.join(name))
    }

    /// Poll the waits and deliver review notices to Codex sessions, every 15 seconds while
    /// waits remain and doubling to two minutes, until told to stop.
    fn poll(&self, signals: &mpsc::Receiver<Signal>) -> Result<()> {
        // One poller polls a state folder's waits: a leaving runtime's poller finishes its round
        // under this lock while the next runtime's waits for it. Builds whose store is
        // `workflows.sqlite3` poll their own database under a lock of their own.
        let mut waiting = false;
        let polling = loop {
            let lock = self.lock_file("store-poller.lock")?;
            match lock.try_lock() {
                Ok(()) => break lock,
                Err(TryLockError::WouldBlock) => {
                    if !waiting {
                        waiting = true;
                        eprintln!(
                            "another process holds store-poller.lock, so waits are polled once it ends"
                        );
                    }
                    match signals.recv_timeout(Duration::from_secs(1)) {
                        Ok(Signal::Poll) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Ok(Signal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Ok(());
                        }
                    }
                }
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        };
        // The session that started the runtime asks for a round as it connects: wait briefly for
        // it, so that it is the first round rather than a second straight after one.
        match signals
            .recv_timeout(FIRST_ROUND_WAIT)
            .map(|signal| signal.settle(signals))
        {
            Ok(Signal::Poll) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Signal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
        let mut db = Store::open(&self.state)?;
        if !Queue::CHECKS_THREADS {
            eprintln!(
                "Codex review notices stay pending: {}",
                PrepareError::Unchecked
            );
        }
        let held = &Mutex::new(HashSet::new());
        thread::scope(|scope| {
            let mut sending: HashMap<Owner, thread::ScopedJoinHandle<'_, ()>> = HashMap::new();
            let mut interval = FIRST_INTERVAL;
            loop {
                if let Err(error) = self.observe(&mut db) {
                    // Its store's successor has the waits, for that build's runtime to poll.
                    if Superseded::among(error.chain()).is_some() {
                        // That runtime's poller needn't wait for this one's deliveries to end.
                        drop(polling);
                        return Err(error);
                    }
                    eprintln!("{error:#}");
                }
                sending.retain(|_, worker| !worker.is_finished());
                let notices = if Queue::CHECKS_THREADS {
                    db.notices(Client::Codex, None)
                } else {
                    Ok(Vec::new())
                };
                match notices {
                    Ok(notices) => {
                        for notice in notices {
                            if let Entry::Vacant(slot) = sending.entry(notice.owner().clone()) {
                                let owner = slot.key().clone();
                                let worker =
                                    thread::Builder::new().spawn_scoped(scope, move || {
                                        if let Err(error) = self.deliver_to(&owner, held) {
                                            eprintln!("{error:#}");
                                        }
                                    })?;
                                slot.insert(worker);
                            }
                        }
                    }
                    Err(error) => eprintln!("reading the review notices: {error:#}"),
                }
                // A store that can't be read counts as waiting, so the interval still grows.
                let waiting = !db.waits().is_ok_and(|waits| waits.is_empty());
                match signals
                    .recv_timeout(interval)
                    .map(|signal| signal.settle(signals))
                {
                    Ok(Signal::Poll) => interval = FIRST_INTERVAL,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if waiting {
                            interval = (interval * 2).min(LAST_INTERVAL);
                        } else {
                            interval = FIRST_INTERVAL;
                        }
                    }
                    Ok(Signal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        // A delivery can wait on a Codex session without end, so the next
                        // runtime's poller starts now; each notice's claim keeps it from sending
                        // one this poller is still sending.
                        drop(polling);
                        for (_, worker) in sending.drain() {
                            if worker.join().is_err() {
                                eprintln!("a delivery to a native session panicked");
                            }
                        }
                        return Ok(());
                    }
                }
            }
        })
    }

    /// Deliver `owner`'s review notices, unless another runtime is still sending to that session;
    /// `held` names the sessions already logged as held back, so each hold is logged once.
    fn deliver_to(&self, owner: &Owner, held: &Mutex<HashSet<Owner>>) -> Result<()> {
        // One delivery to a session at a time, across runtimes: a leaving runtime's poller may
        // still be sending to it, and its next notice mustn't overtake that one. The lock is the
        // system's, so a crash releases it; a delivery held back waits for a later round.
        std::fs::create_dir_all(self.state.join("deliveries"))?;
        let sending = self.lock_file(&format!(
            "deliveries/{}-{}.lock",
            owner.client().as_str(),
            owner.thread()
        ))?;
        match sending.try_lock() {
            Ok(()) => {
                if let Ok(mut held) = held.lock() {
                    held.remove(owner);
                }
            }
            Err(TryLockError::WouldBlock) => {
                if held.lock().is_ok_and(|mut held| held.insert(owner.clone())) {
                    eprintln!(
                        "holding back review notices for {} session {}: another runtime is still sending to it",
                        owner.client().as_str(),
                        owner.thread()
                    );
                }
                return Ok(());
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let mut db = Store::open(&self.state)?;
        deliver(&mut db, &Queue, Some(owner), false)?;
        Ok(())
    }

    fn subscription(&self, owner: &Owner) -> io::Result<File> {
        let mut hash = DefaultHasher::new();
        owner.profile().hash(&mut hash);
        self.lock_file(&format!(
            "watch-{}-{}-{:x}.lock",
            owner.client().as_str(),
            owner.thread(),
            hash.finish()
        ))
    }

    fn subscribed(&self, owner: &Owner) -> io::Result<bool> {
        match self.subscription(owner)?.try_lock() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Hold `owner`'s subscription, which says that something gives it its notices, while the
    /// result lives.
    fn subscribe(&self, owner: &Owner) -> io::Result<File> {
        let subscription = self.subscription(owner)?;
        subscription.lock_shared()?;
        Ok(subscription)
    }

    /// Give `owner`'s session its notices and messages, and those of each other conversation that
    /// its tab has had, before a restart too, or opens while this runs, as `/clear` does.
    fn watch<T: Transport>(
        &self,
        db: &mut Store,
        adapter: &T,
        owner: &Owner,
        folders: &Folders,
        once: bool,
    ) -> Result<()> {
        // Each with the subscription that says it is served, while it is.
        let mut watched = vec![(owner.clone(), Some(self.subscribe(owner)?))];
        let client = (owner.client() == Client::Claude).then(|| Showing::under(owner.profile()));
        let (mut known, mut tab, mut changed) = (None, None, None);
        let mut round = || -> Result<bool> {
            // Claude's record can't be read while Claude writes it.
            let showing = client.as_ref().and_then(Showing::conversation).or(known);
            if let Some((open, starter)) = showing
                && known != showing
            {
                // A round that fails is run again, when others may have opened what this one left.
                let left_at = *changed.get_or_insert_with(Utc::now);
                let session = Session::calling(Handle::new(owner.client(), open), folders, db);
                match session {
                    Ok(session) => {
                        let shows = starter.and_then(|starter| session.tab_of(starter));
                        // Each is its own tab's: the Claude read now may be one that this one's
                        // Claude runs in.
                        let left = known.map(|(left, _)| (tab, left, left_at));
                        for (tab, conversation, at) in
                            left.into_iter().chain([(shows, open, Utc::now())])
                        {
                            if let Some(tab) = tab {
                                db.note_caller(tab, Handle::new(owner.client(), conversation), at)?;
                            }
                        }
                        (known, tab, changed) = (showing, shows, None);
                    }
                    // Claude's records can't tell yet.
                    Err(FindError::Records(_)) => {}
                    Err(error) => return Err(error.into()),
                }
            } else {
                changed = None;
            }
            let now = showing.map(|(open, _)| open);
            let had = match tab {
                Some(tab) => db.had(tab)?,
                None => Vec::new(),
            };
            for conversation in had.iter().map(|had| had.native_id()).chain(now) {
                if watched.iter().all(|(o, _)| o.thread() != conversation) {
                    let profile = owner.profile().to_path_buf();
                    watched.push((Owner::new(owner.client(), profile, conversation)?, None));
                }
            }
            for (owner, subscription) in &mut watched {
                let session = Handle::new(owner.client(), owner.thread());
                // One the client left may be open in another tab, or have been since, whose own
                // watch serves it.
                let left = now.is_some_and(|now| now != owner.thread());
                if left
                    && (client.as_ref().is_some_and(|c| c.is_elsewhere(owner))
                        || tab.is_some() && !had.contains(&session))
                {
                    *subscription = None;
                    continue;
                }
                if subscription.is_none() {
                    *subscription = Some(self.subscribe(owner)?);
                }
                let given = deliver(db, adapter, Some(owner), once)?;
                if once && given {
                    return Ok(true);
                }
                if tell(db, adapter, session, once)? && once {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        // A session whose watch ends hears of nothing more, so a locked store never ends it. Any
        // other failure, such as an output nobody reads any more, does.
        loop {
            match lock::outlast(None, &mut round) {
                Ok(true) => return Ok(()),
                Ok(false) => thread::sleep(Duration::from_secs(1)),
                Err(error) => {
                    // The client shows its agent what a watch prints, and not why it failed.
                    if let Some(superseded) = Superseded::among(error.chain()) {
                        writeln!(io::stdout(), "{superseded}")?;
                    }
                    return Err(error);
                }
            }
        }
    }

    /// A Codex thread isn't known until its screen exits, so a handoff's recipient hasn't taken
    /// its item while it runs, and its own wait on the item would be refused as another
    /// owner's. When `owner` is a Codex session whose process runs under a launch that still
    /// holds the claim of a waiting offer of the item `name` in `tree`, and its thread is the
    /// first that launch's Codex started, it is that recipient, and takes the item here, as its
    /// launch does again once Codex exits. Another session's wait, a subagent's, a fork's or a
    /// later thread's, and a recipient named at the offer, change nothing.
    fn take_the_offer_opening(
        &self,
        db: &mut Store,
        owner: &Owner,
        name: &ItemName,
        tree: &Worktree,
        host: Option<&tj::domain::session::Host>,
    ) -> Result<()> {
        let recipient = Handle::new(owner.client(), owner.thread());
        let Some(item) = db.handoff_item(tree.root(), name.as_str())? else {
            return Ok(());
        };
        if owner.client() != Client::Codex || item.owner() == Some(recipient) {
            return Ok(());
        }
        let Some(offer) = db.waiting_offer(item.key())? else {
            return Ok(());
        };
        // The offer may open on Codex though a Claude session sent it.
        let opens_on_codex = db
            .handoff(offer.id())?
            .is_some_and(|handoff| handoff.client == Client::Codex);
        if !opens_on_codex || offer.requested().is_some() {
            return Ok(());
        }
        // Only the client's first conversation is the recipient, not a subagent, a fork or a
        // thread opened later in the same screen.
        let Some(holder) = RecipientClaim::holder(&self.state, offer.id()) else {
            return Ok(());
        };
        if !holder.started(owner.thread())? {
            return Ok(());
        }
        let items = tj::project::items::offered(&offer, &item);
        let now = chrono::Utc::now();
        db.register_in_host(recipient, item.worktree(), host, now)?;
        db.accept_transfer(offer.id(), recipient, &items, now)
            .with_context(|| {
                format!(
                    "{} couldn't take the item {}",
                    owner.thread(),
                    name.as_str()
                )
            })?;
        Ok(())
    }

    /// Record that `owner`, which waits to finish its issue, owns it now, as `change` says.
    fn own(
        db: &mut Store,
        owner: &Owner,
        change: Change,
        directory: &Path,
        host: Option<&tj::domain::session::Host>,
    ) -> Result<()> {
        let session = Handle::new(owner.client(), owner.thread());
        let now = chrono::Utc::now();
        db.register_in_host(session, directory, host, now)?;
        change.record(db, now)?;
        Ok(())
    }

    /// Wait, for `owner`, for the pull request that closes `issue`, from the worktree that
    /// `invocation` is in, and say what was recorded and what the session does next, one line each.
    /// `named` is the conversation of the agent that called, whose session waits with the one it
    /// has open now, or `None` from a shell, whose session can't see where the wait is.
    fn register(
        &self,
        db: &mut Store,
        owner: &Owner,
        item: &str,
        issue: &str,
        invocation: &Invocation,
        named: Option<Handle>,
    ) -> Result<String> {
        let folders = &invocation.folders;
        let directory = invocation.directory()?;
        let caller = named
            .map(|named| Session::calling(named, folders, db))
            .transpose()?;
        let live = caller
            .as_ref()
            .map(|caller| {
                let now = caller.conversation();
                Owner::new(now.client(), owner.profile().to_path_buf(), now.native_id())
            })
            .transpose()?;
        let owner = live.as_ref().unwrap_or(owner);
        let issue = IssueRef::parse(issue)?;
        // The issue's own form, since a tracker's reference takes fewer spellings of a URL.
        let reference = Reference::parse(&issue.to_string(), None)?;
        let name = ItemName::parse(item)?;
        if let Some(caller) = &caller {
            caller.may_have(folders, db, &reference)?;
        }
        let tree = Worktree::discover(directory)?;
        let links = self.github.read(&issue)?;
        let head = tree
            .head()
            .context("could not read the checked-out Git revision")?;
        let candidate = Candidate::accept(&links, &head)?;
        self.take_the_offer_opening(db, owner, &name, &tree, invocation.context.host())?;
        // Asked before anything is recorded, so a refused wait leaves nothing behind.
        // The gate that reads GitHub goes first, so who owns the item is still true at the write.
        let unrecorded = overlap::on_wait(&tree, &candidate)?;
        let own = Handle::new(owner.client(), owner.thread());
        let asks = match &caller {
            Some(caller) => Some(caller.acts_as(&reference, folders, db)?),
            None => None,
        };
        let change = Change::check(db, folders, own, reference.clone(), Role::owner(), asks)?;
        let warning = change.warning().map(ToString::to_string);
        // A handoff of several items has one name, and each item's own pull request finishes it. The
        // wait goes under the issue's own name.
        let several = tj::project::items::named(item, tree.root()).unwrap_or_default();
        let (item, names) = if several.len() > 1 {
            if !several.contains(&reference) {
                bail!("{issue} is not one of the items {item}");
            }
            (issue.as_str(), vec![ItemName::parse(issue.as_str())?, name])
        } else {
            (item, vec![name])
        };
        let mut passed = Vec::new();
        for name in &names {
            let Some(had) = db.handoff_item(tree.root(), name.as_str())? else {
                continue;
            };
            if had.owner() == Some(own) {
                continue;
            }
            let follows = match (&caller, had.owner()) {
                (Some(caller), Some(before)) => caller.follows(before, folders, db)?,
                _ => false,
            };
            if !follows {
                return Err(BindError::Owner.into());
            }
            passed.push(had);
        }
        let mut wait = db.bind(&Binding {
            item: &names[0],
            issue: &issue,
            candidate: &candidate,
            owner,
            worktree: &tree,
            passed: &passed,
        })?;
        wait.observe(&links)?;
        db.save(&mut wait)?;
        if db.has_closeout(&wait)? {
            return Ok(format!(
                "Local closeout recorded for {item} at {}.",
                candidate.revision().as_str()
            ));
        }
        // The wait is saved whatever follows: the runtime is only what polls it, and the owner is
        // what `tj item list` shows. The owner comes first, since a runtime that finds the pull
        // request merged leaves the issue with none.
        let unowned = Self::own(db, owner, change, directory, invocation.context.host()).err();
        let unreached = self.runtime.ensure().err().map(anyhow::Error::from);
        let mut lines = Vec::new();
        if owner.client() == Client::Claude && !self.subscribed(owner)? {
            // The running program, which may not be the `tj` on PATH.
            let program = program::installed().map_or_else(
                |_| "tj".to_owned(),
                |path| path.to_string_lossy().shell_word(),
            );
            let watch = [
                program.as_str(),
                "watch",
                "--host",
                "claude",
                "--thread",
                &owner.thread().to_string(),
                "--once",
            ]
            .join(" ");
            lines.push(format!(
                "For this session, start native Bash with run_in_background=true and command `{watch}` to receive an event if the PR needs attention or an item is filed for this session. It ends after one event: start it again after one that isn't about this PR."
            ));
            // The watch finds its profile and store from the session's environment, which a
            // shell can't see, so a shell says which ones the wait is in.
            if caller.is_none() {
                lines.push(format!(
                    "The wait is in TJ's state folder {} for Claude's profile {}: the session's watch finds it only where it finds those too.",
                    self.state.display(),
                    owner.profile().display()
                ));
            }
        }
        lines.push(format!(
            "Registered {item} at {} for {}.",
            candidate.revision().as_str(),
            candidate.pr()
        ));
        if owner.client() == Client::Codex && !Queue::CHECKS_THREADS {
            lines.push(format!(
                "TJ can't wake a Codex session yet: it gives the session any notice when you next open it with tj recover {}.",
                owner.thread()
            ));
        }
        if let Some(warning) = warning.filter(|_| unowned.is_none()) {
            lines.push(format!(
                "This session has taken the issue from another, which TJ hasn't told: {warning}."
            ));
        }
        lines.extend(unrecorded);
        if let Some(error) = unowned {
            lines.push(format!(
                "TJ couldn't record that this session owns {issue}, so tj item list won't show it: {error:#}"
            ));
        }
        if let Some(error) = unreached {
            lines.push(format!(
                "Checking the background runtime failed, so the wait may not be polled until a session starts one: {error:#}"
            ));
        }
        Ok(lines.join("\n"))
    }

    fn run(self, command: Workflow, invocation: &Invocation) -> Result<()> {
        if let Workflow::Watch { .. } = command {
            refuse_other_agents(Store::refusing(&self.state))?;
        }
        // Only `ensure` and `watch` fail without the runtime: `register` saves its wait either
        // way and says so.
        let mut db = match command {
            // This is the runtime, so it reaches none.
            Workflow::Runtime { grace } => {
                return Store::open(&self.state)
                    .map_err(anyhow::Error::from)
                    .and_then(|_| self.serve_until_idle(Duration::from_secs(grace)))
                    .context(Failure::of(std::process::id()));
            }
            Workflow::Watch { .. } => lock::outlast(None, || {
                Store::open(&self.state).map_err(anyhow::Error::from)
            })?,
            Workflow::Ensure => Store::open(&self.state)?,
            Workflow::Init | Workflow::Reconcile | Workflow::Register { .. } => {
                self.runtime.store()?
            }
        };
        match command {
            Workflow::Init | Workflow::Runtime { .. } => Ok(()),
            Workflow::Ensure => {
                Outdated::announce(&mut db);
                Ok(self.runtime.ensure()?)
            }
            Workflow::Reconcile => {
                self.observe(&mut db)?;
                deliver(&mut db, &Queue, None, false)?;
                Ok(())
            }
            Workflow::Register { owner, item, issue } => {
                let owner = owner.owner(invocation)?;
                let named = invocation.identified("tj register")?;
                let report = self.register(&mut db, &owner, &item, &issue, invocation, named)?;
                println!("{report}");
                Ok(())
            }
            Workflow::Watch { owner, once } => {
                let owner = owner.owner(invocation)?;
                Outdated::announce(&mut db);
                // Only the runtime polls the waits whose notices this prints.
                self.runtime
                    .ensure()
                    .context("tj watch needs the background runtime, which it couldn't reach")?;
                match owner.client() {
                    Client::Claude => {
                        self.watch(&mut db, &Monitor, &owner, &invocation.folders, once)
                    }
                    Client::Codex => self.watch(&mut db, &Queue, &owner, &invocation.folders, once),
                }
            }
        }
    }
}

/// The Azure DevOps credential: a personal access token from the environment, or the Azure
/// CLI's sign-in.
fn credential() -> tj::azure::Credential {
    match std::env::var("AZURE_DEVOPS_EXT_PAT") {
        Ok(pat) if !pat.is_empty() => tj::azure::Credential::Pat(pat),
        _ => tj::azure::Credential::AzureCli,
    }
}

impl Action {
    /// This command as `tj <command>`, if it starts no session but asks the repository's gates.
    fn asks_gates(&self) -> Option<&'static str> {
        match self {
            Self::Lane(_) => Some("lane"),
            Self::Items(items) if items.creates() => Some("item create"),
            Self::Sessions(sessions::Command::Link { .. }) => Some("sessions link"),
            Self::Workflow(Workflow::Register { .. }) => Some("register"),
            _ => None,
        }
    }
}

impl Cli {
    /// The exit code when what `main` resolves before the command fails: `tj review` keeps 1 for
    /// a finding that blocks the merge, so a review that never ran exits as an unfinished one.
    pub(crate) fn failure(&self) -> ExitCode {
        match self.command {
            Action::Review(_) => review::Review::unfinished(),
            _ => ExitCode::FAILURE,
        }
    }

    /// Answer a client's hook, when this is `tj hook`. A client waits for it before each call of a
    /// tool, so nothing is resolved first that could take time or fail.
    pub(crate) fn hook(&self) -> Option<ExitCode> {
        match &self.command {
            Action::Hook(hook) => Some(hook.run()),
            _ => None,
        }
    }

    /// The answer to a judgement that this command gives, and the command's name.
    fn reply(&self) -> Option<(&'static str, &lane::Reply)> {
        match &self.command {
            Action::Lane(lane) => Some(("lane", &lane.reply)),
            Action::Items(items) => Some(("item create", items.reply()?)),
            Action::Sessions(command) => Some(("sessions link", command.reply()?)),
            _ => None,
        }
    }

    /// Run the command, with what `main` resolved. TJ is updated before an answer that opens a tab.
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        if let Some((command, reply)) = self.reply()
            && reply.opens_a_tab()
            && let std::ops::ControlFlow::Break(code) = tj::update::gate::require_current(
                &invocation.caller,
                &invocation.folders,
                command,
                ExitCode::FAILURE,
            )
        {
            return Ok(code);
        }
        let state = || invocation.folders.state();
        let service = || -> Result<Service> { Ok(Service::at(state()?)) };
        let done = |()| ExitCode::SUCCESS;
        if let Some(command) = self.command.asks_gates()
            && let Ok(directory) = invocation.directory()
            && let std::ops::ControlFlow::Break(code) = tj::update::gate::require_known(
                &invocation.caller,
                &invocation.folders,
                directory,
                command,
            )
        {
            return Ok(code);
        }
        match self.command {
            Action::Setup(api) => {
                if invocation.caller.client().is_some() || invocation.context.host().is_some() {
                    bail!("run tj setup in a terminal of your own, outside an agent session");
                }
                let report =
                    tj::setup::run(&invocation.folders, invocation.directory()?, api.url());
                let mut out = io::stdout().lock();
                for line in report.lines() {
                    writeln!(out, "{}", line.for_terminal())?;
                }
                Ok(if report.complete() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                })
            }
            Action::Agents => {
                for path in tj::agents::relay::install(&tj::update::program::installed()?)? {
                    println!("{}", path.display());
                }
                Ok(ExitCode::SUCCESS)
            }
            Action::Relay {
                protocol,
                prepare,
                api,
            } => {
                if prepare
                    && let std::ops::ControlFlow::Break(code) = tj::update::gate::require_current(
                        &invocation.caller,
                        &invocation.folders,
                        "relay",
                        ExitCode::FAILURE,
                    )
                {
                    return Ok(code);
                }
                tj::agents::relay::serve(protocol, prepare, &invocation.folders, api.url())
                    .map_err(anyhow::Error::from_boxed)
                    .map(done)
            }
            Action::Review(review) => Ok(review.run(invocation, &credential())),
            Action::Claude(arguments) => {
                claude(invocation, arguments.opening(invocation)?, &arguments.api)
            }
            Action::Codex(arguments) => {
                codex::run(invocation, arguments.opening(invocation)?, &arguments.api)
            }
            Action::Handoff(handoff) => handoff.run(invocation),
            Action::Lane(lane) => lane.run(invocation).map(done),
            Action::Fork(fork) => fork.run(invocation),
            Action::Restart(restart) => restart.run(invocation),
            Action::Lanes => lanes::run(invocation.folders.config()?).map(done),
            Action::Usage(usage) => usage.run(&invocation.folders).map(done),
            Action::Selection(api) => selection::run(invocation, &api).map(done),
            Action::Skills(command) => command.run(invocation),
            Action::Report => report::run(state()?).map(done),
            Action::Trust(trusting) => trusting.run(invocation).map(done),
            Action::Recover(recover) => recover::run(&recover, invocation),
            Action::Sessions(command) => {
                sessions::run(command, invocation, chrono::Utc::now()).map(done)
            }
            Action::Items(command) => command
                .run(invocation, credential(), chrono::Utc::now)
                .map(done),
            Action::Mcp(mcp) => mcp.run(service()?, invocation).map(done),
            Action::Subagent(subagent) => subagent.run(invocation),
            #[cfg(unix)]
            Action::Terminal(terminal) => Ok(terminal.run()),
            Action::Hook(hook) => Ok(hook.run()),
            Action::Workflow(command) => service()?.run(command, invocation).map(done),
        }
    }
}

/// Claude Code's driver, with the permission mode your settings give it and your yes to TJ to pass
/// on.
fn claude_driver(invocation: &Invocation) -> Result<claude::Driver> {
    let folders = &invocation.folders;
    let settings = tj::config::File::new(folders.config()?).claude()?;
    let trust = Trust::new(folders.state()?, folders.home(), agents::files());
    Ok(
        claude::Driver::locate(&program::installed()?, folders.claude()?, folders.cache()?)?
            .with_permission_mode(settings.permission_mode)
            .with_consent(Consent::new(
                folders.claude()?,
                folders.claude_answers()?,
                trust,
            )),
    )
}

/// Open `opening` in Claude Code, and pass on how it exited.
fn claude(
    invocation: &Invocation,
    opening: Opening,
    api: &arguments::GitHubApi,
) -> Result<ExitCode> {
    Ok(startup::open(
        |_| claude_driver(invocation),
        opening,
        &invocation.context,
        "claude",
        &invocation.caller,
        &invocation.folders,
        api.url(),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_queued_behind_a_poll_wins() {
        let (signals, queued) = mpsc::channel();
        signals.send(Signal::Poll).unwrap();
        signals.send(Signal::Stop).unwrap();
        signals.send(Signal::Poll).unwrap();

        assert!(matches!(Signal::Poll.settle(&queued), Signal::Stop));
    }

    /// A client that locks the store as it is given a message, for longer than a statement waits.
    struct Locking(PathBuf);

    impl Transport for Locking {
        const HOST: Client = Client::Claude;
        type PreflightError = std::convert::Infallible;
        type SendError = std::convert::Infallible;

        fn prepare(&self, _: &tj::domain::delivery::Notice) -> Result<(), Self::PreflightError> {
            Ok(())
        }

        fn send(
            &self,
            _: &tj::domain::delivery::Notice,
        ) -> tj::domain::delivery::Submission<Self::SendError> {
            unreachable!("nothing but a message waits")
        }

        fn can_tell(&self) -> Result<(), Self::PreflightError> {
            Ok(())
        }

        fn tell(
            &self,
            _: &tj::domain::message::Message,
        ) -> tj::domain::delivery::Submission<Self::SendError> {
            use diesel::{Connection as _, connection::SimpleConnection as _};
            let file = Store::file_in(&self.0).unwrap();
            let mut other = diesel::SqliteConnection::establish(file.to_str().unwrap()).unwrap();
            other.batch_execute("BEGIN EXCLUSIVE").unwrap();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(12));
                other.batch_execute("COMMIT").unwrap();
            });
            Ok(tj::domain::delivery::Receipt::Emitted)
        }
    }

    #[test]
    fn a_message_given_as_the_store_locks_is_recorded_and_still_ends_a_watch_for_one_event() {
        let state = tempfile::tempdir().unwrap();
        let mut store = Store::open(state.path()).unwrap();
        let session = Handle::parse("claude:019a0000-0000-7000-8000-0000000000a1").unwrap();
        let now = chrono::Utc::now();
        store
            .register_discovered(session, state.path(), now)
            .unwrap();
        let item = "https://github.com/paper/widget/issues/8";
        let assignment = tj::domain::item::assignment::Assignment::filed(
            newtype_uuid::TypedUuid::new_v4(),
            &tj::domain::item::Created::new(Reference::parse(item, None).unwrap(), None),
            &tj::domain::item::Title::parse("Review never settles").unwrap(),
            session,
            None,
            chrono::Utc::now(),
        );
        assert!(store.assign(&assignment, now).unwrap());

        let told = tell(
            &mut store,
            &Locking(state.path().to_path_buf()),
            session,
            true,
        );

        assert!(told.unwrap());
        assert!(store.pending_messages(session).unwrap().is_empty());
        // Delivered, so its receipt isn't the claim any more.
        let message = assignment.message().unwrap();
        assert!(!store.claim_message(message).unwrap());
    }

    #[test]
    fn polls_queued_behind_a_poll_are_one_poll() {
        let (signals, queued) = mpsc::channel();
        signals.send(Signal::Poll).unwrap();
        signals.send(Signal::Poll).unwrap();

        assert!(matches!(Signal::Poll.settle(&queued), Signal::Poll));
        assert!(queued.try_recv().is_err());
    }
}
