mod arguments;
mod handoff;
mod items;
mod lanes;
mod mcp;
mod recover;
mod report;
mod review;
mod runtime;
mod selection;
mod sessions;
mod trust;

use anyhow::{Context, Result, bail};
use clap::{ArgMatches, Args, FromArgMatches, Parser, Subcommand};
use comfy_table::{Table, presets};
use easy_ext::ext;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::Entry},
    fs::{File, OpenOptions, TryLockError},
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use tj::{
    agents::{Agents, notices::Transport, part::Part, prepare::RecipientClaim},
    domain::{
        agent::NativeId,
        forge::IssueRef,
        owner::Owner,
        session::{Caller, Handle, Role},
        tracker::Reference,
        wait::{Candidate, ItemName},
    },
    folders::Folders,
    github,
    ipc::runtime::Runtime,
    sqlite::{
        Store, lock,
        waits::{BindError, Binding},
    },
    update::program,
    worktree::Worktree,
};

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
    /// The agents TJ drives, the only list a command finds one in.
    pub(crate) agents: Agents,
    /// Who runs the command.
    pub(crate) caller: Caller,
    /// TJ's folders and the agents' profiles.
    pub(crate) folders: Folders,
    /// The folder the command runs from, which a command that doesn't use it may run without.
    pub(crate) directory: std::io::Result<PathBuf>,
}

impl Invocation {
    /// The folder the command runs from, for the commands that use it.
    pub(crate) fn directory(&self) -> Result<&Path> {
        self.directory
            .as_deref()
            .map_err(|error| anyhow::anyhow!("cannot read the current folder: {error}"))
    }

    /// The agent a command acts for: the caller's, or the one `named` from a plain shell.
    pub(crate) fn agent(&self, named: Option<&str>) -> Result<&'static dyn Part> {
        let named = named.map(|name| self.agents.find(name)).transpose()?;
        let calling = self.caller.agent().map(|agent| self.agents.of(agent));
        match (calling.transpose()?, named) {
            (Some(calling), Some(named)) if calling.agent() != named.agent() => bail!(
                "tj runs in a {} session, so --host {} names another agent",
                calling.product(),
                named.agent()
            ),
            (Some(part), _) | (None, Some(part)) => Ok(part),
            (None, None) => bail!("no agent's session runs tj, so pass --host"),
        }
    }
}

/// The session a wait or a watch is for: the caller's own, unless a plain shell names one.
#[derive(Args)]
struct Address {
    /// The session's agent [default: the agent whose session runs tj]
    #[arg(long)]
    host: Option<String>,
    /// The session's conversation ID [default: the conversation that runs tj]
    #[arg(long)]
    thread: Option<NativeId>,
}

impl Address {
    /// The session these arguments and the caller name, in its agent's profile.
    fn owner(self, invocation: &Invocation) -> Result<Owner> {
        let part = invocation.agent(self.host.as_deref())?;
        let agent = part.agent();
        let calling = invocation
            .caller
            .conversation()
            .filter(|conversation| conversation.agent() == agent)
            .map(|conversation| conversation.native_id().clone());
        let named = self
            .thread
            .map(|thread| part.known().id(thread.as_str()))
            .transpose()?;
        let thread = match (calling, named) {
            (Some(calling), Some(named)) if calling != named => bail!(
                "tj runs in {agent} conversation {calling}, so --thread {named} names another"
            ),
            (Some(thread), _) | (None, Some(thread)) => thread,
            (None, None) => {
                bail!("no {agent} conversation runs tj, so pass --thread with the session's ID")
            }
        };
        Ok(part.owner(thread, &invocation.folders)?)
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
    /// Say whether you trust a repository or folder, for every agent TJ starts.
    ///
    /// TJ starts no agent in a repository you haven't trusted, because what it holds can run
    /// commands as you. `tj claude` and `tj codex` ask as they start; an app can't, so run this
    /// first. It asks each time, and a no takes back an earlier yes. Conversations already open
    /// go on until they next start.
    Trust(trust::Trusting),
    /// List saved Claude and Codex conversations, or search their text.
    Recover(recover::Recover),
    /// Give a task, or an item no session owns, to a new session in a terminal tab of its own.
    ///
    /// The recipient runs on the sender's agent, in the item's worktree, on the model and
    /// effort TJ sets from --lane, with the assignment as its first prompt. It takes the item
    /// once its agent records the session. An item a session owns stays in that session's tab.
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
    Items(items::Items),
    /// Print each lane's model and effort for each agent, after the [lanes] table of your
    /// config.toml.
    ///
    /// Only the [lanes] table of tjentic/config.toml in your settings folder is read here. Its
    /// [claude] table, which sets the permission mode TJ opens Claude Code in, is read by
    /// `tj claude`, `tj recover` and a handoff's recipient, and its [terminal] table, which sets
    /// how a tab opens, by `tj handoff`.
    Lanes,
    /// Print the plugins this project's sessions load, and the commit the marketplace pins each
    /// to.
    ///
    /// The project is the Git worktree of the current folder. Its selection is read from
    /// .claude/settings.json and .codex/config.toml, which must enable the same plugins: those of
    /// the default branch, and those this branch adds. Plugins of marketplaces that tommystandards
    /// replaced, and of other marketplaces, are left out and named. The plugins listed in
    /// tjentic/config.toml in the repository's Git folder are added. The pins are the
    /// tommystandards marketplace's on GitHub now, or as TJ last read them when GitHub can't be asked.
    Selection(arguments::GitHubApi),
    /// Print every error TJ recorded, by number, with its session, the tj and agent versions,
    /// the command and its output.
    Report,
    /// Review a pull request's head and set its review status.
    ///
    /// The first review reads the whole pull request, from its merge base to its head, in a new
    /// detached checkout. A later one reads only what changed since the last review, and the
    /// whole pull request again after a rebase, a retarget or a conflicted merge. It posts the
    /// findings as a comment, which tracks them by ID until they're fixed, waived or filed, and
    /// sets the head's `review` status. Run it from a clone of the pull request's repository.
    /// Exits 0 when nothing blocks, 1 when a finding does, and 2 when the review didn't finish.
    Review(review::Review),
    /// Serve TJ's tools to the agent that starts it, over MCP on standard input and output.
    #[command(hide = true)]
    Mcp(mcp::Mcp),
    #[command(flatten)]
    Workflow(Workflow),
    #[command(flatten)]
    Launch(Launching),
}

/// Opening an agent's screen: `tj <agent>`, one command for each agent TJ drives.
struct Launching {
    agent: String,
    arguments: arguments::Launch,
}

impl Launching {
    /// `tj <agent>`, for the agent of `part`.
    fn command(part: &'static dyn Part) -> clap::Command {
        let product = part.product();
        let about = format!(
            "Open {product} in the current folder, with the project's plugins at their pins and \
             TJ's tools"
        );
        let more = format!(
            "The plugins are the ones the project and the clone's personal layer select, the \
             tommystandards marketplace's at the commits it pins; TJ adds no standards plugin of \
             its own. TJ asks once whether you trust the repository, for every agent, and starts \
             nothing until you do. A plugin that can't be had at its pin stops the start, naming \
             it. Exits with {product}'s own exit code. Resume a session with `tj recover`."
        );
        arguments::Launch::augment_args(clap::Command::new(part.agent().as_str()))
            .long_about(format!("{about}.\n\n{more}"))
            .about(about)
    }
}

impl FromArgMatches for Launching {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let (agent, matches) = matches
            .subcommand()
            .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::MissingSubcommand))?;
        Ok(Self {
            agent: agent.to_owned(),
            arguments: arguments::Launch::from_arg_matches(matches)?,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Subcommand for Launching {
    fn augment_subcommands(command: clap::Command) -> clap::Command {
        command.subcommands(Agents::built_in().iter().map(Self::command))
    }

    fn augment_subcommands_for_update(command: clap::Command) -> clap::Command {
        Self::augment_subcommands(command)
    }

    fn has_subcommand(name: &str) -> bool {
        Agents::built_in().find(name).is_ok()
    }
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

fn deliver(db: &mut Store, part: &dyn Part, owner: Option<&Owner>, once: bool) -> Result<bool> {
    let adapter = part.transport();
    let mut delivered = false;
    let mut last_failure = None;
    for notice in db.notices(part.agent(), owner)? {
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
fn tell(db: &mut Store, adapter: &dyn Transport, session: &Handle, once: bool) -> Result<bool> {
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

struct Service {
    state: PathBuf,
    /// The background runtime of the state folder.
    runtime: Runtime,
    github: github::Client,
    agents: Agents,
}

impl Service {
    /// The service of the state folder `state`, for `agents`.
    fn at(state: &Path, agents: &Agents) -> Self {
        Self {
            state: state.to_path_buf(),
            runtime: Runtime::of(state),
            github: github::Client,
            agents: agents.clone(),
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

    /// Poll the waits and deliver the review notices of each agent TJ wakes itself, every 15 seconds while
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
        let mut woken = Vec::new();
        for part in self.agents.iter() {
            if part.transport().watching("").is_some() {
                continue;
            }
            match part.transport().can_tell() {
                Ok(()) => woken.push(part),
                Err(error) => eprintln!(
                    "{} review notices stay pending: {:#}",
                    part.product(),
                    anyhow::Error::from(error)
                ),
            }
        }
        let held = &Mutex::new(HashSet::new());
        thread::scope(|scope| {
            let mut sending: HashMap<Owner, thread::ScopedJoinHandle<'_, ()>> = HashMap::new();
            let mut interval = FIRST_INTERVAL;
            loop {
                if let Err(error) = self.observe(&mut db) {
                    eprintln!("{error:#}");
                }
                sending.retain(|_, worker| !worker.is_finished());
                let notices: Result<Vec<_>, _> = woken
                    .iter()
                    .map(|part| db.notices(part.agent(), None))
                    .collect();
                match notices {
                    Ok(notices) => {
                        for notice in notices.into_iter().flatten() {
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
                        // A delivery can wait on a session without end, so the next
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
            owner.agent().as_str(),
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
                        owner.agent().as_str(),
                        owner.thread()
                    );
                }
                return Ok(());
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let mut db = Store::open(&self.state)?;
        deliver(&mut db, self.agents.of(owner.agent())?, Some(owner), false)?;
        Ok(())
    }

    fn subscription(&self, owner: &Owner) -> io::Result<File> {
        let mut hash = DefaultHasher::new();
        owner.profile().hash(&mut hash);
        self.lock_file(&format!(
            "watch-{}-{}-{:x}.lock",
            owner.agent().as_str(),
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

    fn watch(&self, db: &mut Store, part: &dyn Part, owner: &Owner, once: bool) -> Result<()> {
        let subscription = self.subscription(owner)?;
        subscription.lock_shared()?;
        let session = owner.handle();
        let mut round = || -> Result<bool> {
            let given = deliver(db, part, Some(owner), once)?;
            if once && given {
                return Ok(true);
            }
            Ok(tell(db, part.transport(), &session, once)? && once)
        };
        // A session whose watch ends hears of nothing more, so a locked store never ends it. Any
        // other failure, such as an output nobody reads any more, does.
        while !lock::outlast(None, &mut round)? {
            thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    /// A new Codex thread isn't known until its screen exits, so a handoff's recipient hasn't taken
    /// its item while it runs, and its own wait on the item would be refused as another
    /// owner's. When `owner` is a session whose process runs under a launch that still holds the
    /// claim of a waiting offer of the item `name` in `tree`, and it is the first conversation
    /// that launch's agent started, it is that recipient, and takes the item here, as its
    /// launch does again once the agent exits. Another session's wait, a subagent's, a fork's or a
    /// later thread's, and a recipient named at the offer, change nothing.
    fn take_the_offer_opening(
        &self,
        db: &mut Store,
        owner: &Owner,
        name: &ItemName,
        tree: &Worktree,
    ) -> Result<()> {
        let recipient = owner.handle();
        let Some(item) = db.handoff_item(tree.root(), name.as_str())? else {
            return Ok(());
        };
        if item.agent() != owner.agent() || item.owner() == Some(&recipient) {
            return Ok(());
        }
        let Some(offer) = db.waiting_offer(item.key(), owner.agent())? else {
            return Ok(());
        };
        if offer.requested().is_some() {
            return Ok(());
        }
        // Only the agent's first conversation is the recipient, not a subagent, a fork or a
        // thread opened later in the same screen.
        let Some(holder) = RecipientClaim::holder(&self.state, offer.id()) else {
            return Ok(());
        };
        let started = holder.started(self.agents.of(owner.agent())?, owner.thread());
        if !started.map_err(|error| anyhow::anyhow!(error))? {
            return Ok(());
        }
        let items = tj::project::items::offered(&offer, &item);
        let now = chrono::Utc::now();
        db.register_discovered(recipient.clone(), item.worktree(), now)?;
        db.accept_transfer(offer.id(), &recipient, &items, now)
            .with_context(|| {
                format!(
                    "{} couldn't take the item {}",
                    owner.thread(),
                    name.as_str()
                )
            })?;
        Ok(())
    }

    /// Record that `owner`, which waits to finish `issue`, owns it now, whoever did before.
    fn own(db: &mut Store, owner: &Owner, issue: &IssueRef, directory: &Path) -> Result<()> {
        let session = owner.handle();
        let item = Reference::parse(&issue.to_string(), None)?;
        let now = chrono::Utc::now();
        db.register_discovered(session.clone(), directory, now)?;
        db.link(&session, item, Role::owner(), now)?;
        Ok(())
    }

    /// Wait, for `owner`, for the pull request that closes `issue`, from the worktree of
    /// `directory`, and say what was recorded and what the session does next, one line each.
    /// `from_shell` says no session's agent called, so the session can't see where the wait is.
    fn register(
        &self,
        db: &mut Store,
        owner: &Owner,
        item: &str,
        issue: &str,
        directory: &Path,
        from_shell: bool,
    ) -> Result<String> {
        let issue = IssueRef::parse(issue)?;
        let name = ItemName::parse(item)?;
        let tree = Worktree::discover(directory)?;
        let links = self.github.read(&issue)?;
        let candidate = Candidate::accept(&links, &tree.head()?)?;
        self.take_the_offer_opening(db, owner, &name, &tree)?;
        // A handoff of several items has one name, and each item's own pull request finishes it.
        let several = tj::project::items::named(item, tree.root()).unwrap_or_default();
        let (item, name) = if several.len() > 1 {
            if !several.contains(&Reference::parse(issue.as_str(), None)?) {
                bail!("{issue} is not one of the items {item}");
            }
            // The wait goes under the issue's own name, so the name of them all is checked here.
            let owner = owner.handle();
            let handed = db.handoff_item(tree.root(), name.as_str())?;
            if handed.is_some_and(|handed| handed.owner() != Some(&owner)) {
                return Err(BindError::Owner.into());
            }
            (issue.as_str(), ItemName::parse(issue.as_str())?)
        } else {
            (item, name)
        };
        let mut wait = db.bind(&Binding {
            item: &name,
            issue: &issue,
            candidate: &candidate,
            owner,
            worktree: &tree,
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
        let unowned = Self::own(db, owner, &issue, directory).err();
        let unreached = self.runtime.ensure().err().map(anyhow::Error::from);
        let mut lines = Vec::new();
        let part = self.agents.of(owner.agent())?;
        // The running program, which may not be the `tj` on PATH.
        let program = program::installed().map_or_else(
            |_| "tj".to_owned(),
            |path| path.to_string_lossy().shell_word(),
        );
        let watching = part.transport().watching(&format!(
            "{program} watch --host {} --thread {} --once",
            owner.agent(),
            owner.thread()
        ));
        let watches = watching.is_some();
        if let Some(watching) = watching
            && !self.subscribed(owner)?
        {
            lines.push(format!(
                "For this session, {watching} to receive an event if the PR needs attention or an item is filed for this session. It ends after one event: start it again after one that isn't about this PR."
            ));
            // The watch finds its profile and store from the session's environment, which a
            // shell can't see, so a shell says which ones the wait is in.
            if from_shell {
                lines.push(format!(
                    "The wait is in TJ's state folder {} for {}'s profile {}: the session's watch finds it only where it finds those too.",
                    self.state.display(),
                    part.product(),
                    owner.profile().display()
                ));
            }
        }
        lines.push(format!(
            "Registered {item} at {} for {}.",
            candidate.revision().as_str(),
            candidate.pr()
        ));
        if !watches && part.transport().can_tell().is_err() {
            lines.push(format!(
                "TJ can't wake a {} session yet: it gives the session any notice when you next open it with tj recover {}.",
                part.product(),
                owner.thread()
            ));
        }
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
        // The runtime is reached first, so an older build's runtime has retired before the store
        // is opened. Only `ensure` and `watch` fail without it: `register` saves its wait
        // either way and says so.
        let reached = match command {
            Workflow::Ensure | Workflow::Watch { .. } => self.runtime.ensure(),
            Workflow::Register { .. } => {
                self.runtime.reach_running();
                Ok(())
            }
            Workflow::Init | Workflow::Reconcile | Workflow::Runtime { .. } => Ok(()),
        };
        let mut db = match command {
            Workflow::Watch { .. } => lock::outlast(None, || {
                Store::open(&self.state).map_err(anyhow::Error::from)
            })?,
            _ => Store::open(&self.state)?,
        };
        match command {
            Workflow::Init => Ok(()),
            Workflow::Ensure => Ok(reached?),
            Workflow::Runtime { grace } => {
                drop(db);
                self.serve_until_idle(Duration::from_secs(grace))
            }
            Workflow::Reconcile => {
                self.observe(&mut db)?;
                for part in self.agents.iter() {
                    if part.transport().watching("").is_none() {
                        deliver(&mut db, part, None, false)?;
                    }
                }
                Ok(())
            }
            Workflow::Register { owner, item, issue } => {
                let owner = owner.owner(invocation)?;
                let report = self.register(
                    &mut db,
                    &owner,
                    &item,
                    &issue,
                    invocation.directory()?,
                    invocation.caller.agent().is_none(),
                )?;
                println!("{report}");
                Ok(())
            }
            Workflow::Watch { owner, once } => {
                let owner = owner.owner(invocation)?;
                // Only the runtime polls the waits whose notices this prints.
                // The runtime can't start while the store is locked, which it no longer is.
                reached
                    .or_else(|_| self.runtime.ensure())
                    .context("tj watch needs the background runtime, which it couldn't reach")?;
                self.watch(&mut db, self.agents.of(owner.agent())?, &owner, once)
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

impl Cli {
    /// The exit code when what `main` resolves before the command fails: `tj review` keeps 1 for
    /// a finding that blocks the merge, so a review that never ran exits as an unfinished one.
    pub(crate) fn failure(&self) -> ExitCode {
        match self.command {
            Action::Review(_) => review::Review::unfinished(),
            _ => ExitCode::FAILURE,
        }
    }

    /// Run the command, with what `main` resolved.
    pub(crate) fn run(self, invocation: &Invocation) -> Result<ExitCode> {
        let state = || invocation.folders.state();
        let service = || -> Result<Service> { Ok(Service::at(state()?, &invocation.agents)) };
        let done = |()| ExitCode::SUCCESS;
        match self.command {
            Action::Review(review) => Ok(review.run(invocation, &credential())),
            Action::Launch(Launching { agent, arguments }) => {
                let part = invocation.agents.find(&agent)?;
                let opening = arguments.opening(invocation)?;
                Ok(part.open(opening, arguments.api.from(invocation))?)
            }
            Action::Handoff(handoff) => handoff.run(invocation),
            Action::Lanes => lanes::run(invocation.folders.config()?, &invocation.agents).map(done),
            Action::Selection(api) => selection::run(invocation, &api).map(done),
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
            Action::Workflow(command) => service()?.run(command, invocation).map(done),
        }
    }
}

#[cfg(test)]
mod tests {
    use tj::{
        agents::notices::TransportError,
        domain::delivery::{Notice, Submission},
    };

    use super::*;

    #[test]
    fn a_stop_queued_behind_a_poll_wins() {
        let (signals, queued) = mpsc::channel();
        signals.send(Signal::Poll).unwrap();
        signals.send(Signal::Stop).unwrap();
        signals.send(Signal::Poll).unwrap();

        assert!(matches!(Signal::Poll.settle(&queued), Signal::Stop));
    }

    /// An agent that locks the store as it is given a message, for longer than a statement waits.
    struct Locking(PathBuf);

    impl Transport for Locking {
        fn prepare(&self, _: &Notice) -> Result<(), TransportError> {
            Ok(())
        }

        fn send(&self, _: &Notice) -> Submission<TransportError> {
            unreachable!("nothing but a message waits")
        }

        fn can_tell(&self) -> Result<(), TransportError> {
            Ok(())
        }

        fn watching(&self, _: &str) -> Option<String> {
            None
        }

        fn tell(&self, _: &tj::domain::message::Message) -> Submission<TransportError> {
            use diesel::{Connection as _, connection::SimpleConnection as _};
            let file = self.0.join("store.sqlite3");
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
            .register_discovered(session.clone(), state.path(), now)
            .unwrap();
        let item = "https://github.com/paper/widget/issues/8";
        let assignment = tj::domain::item::assignment::Assignment::filed(
            newtype_uuid::TypedUuid::new_v4(),
            &tj::domain::item::Created::new(Reference::parse(item, None).unwrap(), None),
            &tj::domain::item::Title::parse("Review never settles").unwrap(),
            session.clone(),
            None,
        );
        assert!(store.assign(&assignment, now).unwrap());

        let told = tell(
            &mut store,
            &Locking(state.path().to_path_buf()),
            &session,
            true,
        );

        assert!(told.unwrap());
        assert!(store.pending_messages(&session).unwrap().is_empty());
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
