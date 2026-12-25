use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    error::Error as StdError,
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

use chrono::Utc;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use uuid::Uuid;

use super::{
    Agents, UnknownError,
    part::{Cause, Part},
    prepare::RecipientClaim,
};
use crate::{
    domain::{
        agent::NativeId,
        delivery::{Notice, Submission},
        forge::{self, IssueRef},
        message::Message,
        owner::Owner,
        session::{Handle, Role},
        tracker::{self, Reference},
        wait::{self, Candidate, EmptyItemError, ItemName},
    },
    escape::StrExt as _,
    github,
    ipc::runtime::Runtime,
    project::items,
    sqlite::{
        OpenError, Store,
        handoffs::AcceptError,
        lock,
        sessions::{LinkError, WriteError},
        waits::{BindError, Binding},
    },
    update::program,
    worktree::{DiscoverError, HeadError, Worktree},
};

/// How long the poller waits between rounds at first, and at most.
const FIRST_INTERVAL: Duration = Duration::from_secs(15);
const LAST_INTERVAL: Duration = Duration::from_mins(2);
/// How long the poller waits for the starting session's request before its first round.
const FIRST_ROUND_WAIT: Duration = Duration::from_secs(1);

/// Gives one agent's sessions what waits for them.
pub trait Transport: Sync {
    /// Whether `notice` can be sent now, which [`Self::send`] does.
    fn prepare(&self, notice: &Notice) -> Result<(), TransportError>;
    /// Give `notice` to the session it is for.
    fn send(&self, notice: &Notice) -> Submission<TransportError>;

    /// Whether a running session can be given anything now: a message, which [`Self::tell`]
    /// does, or a notice.
    fn can_tell(&self) -> Result<(), TransportError>;
    /// Give `message` to the session it is for.
    fn tell(&self, message: &Message) -> Submission<TransportError>;

    /// How a session is told to run `command`, a `tj watch` of its own, in the background, for
    /// an agent whose sessions receive what waits for them that way. `None` for one that TJ
    /// itself wakes.
    fn watching(&self, command: &str) -> Option<String>;
}

/// An agent couldn't be given something, in its own words.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct TransportError(Box<dyn StdError + Send + Sync>);

impl TransportError {
    /// The failure `error`.
    pub fn new(error: impl StdError + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }
}

/// Give `owner`, or every session of `part`'s agent for `None`, each review notice that waits, and
/// say whether any was given; only the first when `once`. One that can't be given doesn't keep the
/// others back.
fn deliver(
    db: &mut Store,
    part: &dyn Part,
    owner: Option<&Owner>,
    once: bool,
) -> Result<bool, GiveError> {
    let transport = part.transport();
    let mut delivered = false;
    let mut last_failure = None;
    for notice in db
        .notices(part.agent(), owner)
        .map_err(GiveError::unavailable)?
    {
        // A notice remains pending during the read-only preflight, including across crashes.
        let source: Cause = if let Err(error) = transport.prepare(&notice) {
            error.into()
        } else {
            let Some(claim) = db
                .begin_submission(&notice)
                .map_err(GiveError::unavailable)?
            else {
                continue;
            };
            let submission = transport.send(&notice);
            lock::outlast(None, || db.finish(&claim, &submission).map_err(Cause::from))
                .map_err(GiveError::Store)?;
            match submission {
                Ok(_) => {
                    delivered = true;
                    if once {
                        break;
                    }
                    continue;
                }
                Err(error) => error.into(),
            }
        };
        let failure = GiveError::Notice {
            id: notice.id().get(),
            item: notice.item().clone(),
            source,
        };
        if let Some(previous) = last_failure.replace(failure) {
            eprintln!("{}", previous.display_full());
        }
    }
    match last_failure {
        Some(error) if once && delivered => eprintln!("{}", error.display_full()),
        Some(error) => return Err(error),
        None => {}
    }
    Ok(delivered)
}

/// Give `session` each message waiting for it, and say whether it was given any; only the first
/// when `once`. Nothing is claimed where `transport` can't reach a running session.
fn tell(
    db: &mut Store,
    transport: &dyn Transport,
    session: &Handle,
    once: bool,
) -> Result<bool, GiveError> {
    let mut told = false;
    for message in db
        .pending_messages(session)
        .map_err(GiveError::unavailable)?
    {
        transport.can_tell().map_err(GiveError::Unreachable)?;
        if !db.claim_message(&message).map_err(GiveError::unavailable)? {
            continue;
        }
        let submission = transport.tell(&message);
        lock::outlast(None, || {
            db.finish_message(&message, &submission)
                .map_err(Cause::from)
        })
        .map_err(GiveError::Store)?;
        submission.map_err(|source| GiveError::Message {
            id: message.id(),
            session: session.clone(),
            source: source.into(),
        })?;
        told = true;
        if once {
            break;
        }
    }
    Ok(told)
}

/// What the runtime tells its poller thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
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

/// What a state folder's sessions wait for: review notices and messages, and the pull requests
/// they come from.
pub struct Notices {
    state: PathBuf,
    /// The background runtime of the state folder, which polls.
    runtime: Runtime,
    github: github::Client,
    agents: Agents,
}

/// A session couldn't be given what waits for it.
#[derive(Debug, Error)]
pub enum GiveError {
    /// What waits couldn't be read, or what became of it recorded.
    #[error("cannot use TJ's store")]
    Store(#[source] Cause),
    /// The agent couldn't be given a review notice.
    #[error("review notice {id} for {}", item.as_str())]
    Notice {
        /// The notice.
        id: u64,
        /// The item it is about.
        item: ItemName,
        /// Why, in the agent's words.
        #[source]
        source: Cause,
    },
    /// The agent can't be given a message now.
    #[error(transparent)]
    Unreachable(TransportError),
    /// The agent couldn't be given a message.
    #[error("message {id} for {session}")]
    Message {
        /// The message.
        id: TypedUuid<Message>,
        /// The session it is for.
        session: Handle,
        /// Why, in the agent's words.
        #[source]
        source: Cause,
    },
}

impl GiveError {
    fn unavailable(cause: impl Into<Cause>) -> Self {
        Self::Store(cause.into())
    }
}

/// A lock file of the state folder can't be used.
#[derive(Debug, Error)]
#[error("cannot lock {}", .path.display())]
pub struct LockError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// The pull requests sessions wait for couldn't be read.
#[derive(Debug, Error)]
pub enum ObserveError {
    /// The waits couldn't be read or saved.
    #[error("cannot use TJ's store")]
    Store(#[source] Cause),
    /// A pull request changed in a way a wait can't follow.
    #[error(transparent)]
    Wait(#[from] wait::ObserveError),
}

/// The poller had to stop.
#[derive(Debug, Error)]
pub enum PollError {
    /// Whether another process polls can't be told.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// The store can't be opened.
    #[error(transparent)]
    Store(#[from] OpenError),
    /// No thread could be started to give a session its notices.
    #[error("cannot start a delivery")]
    Thread(#[source] io::Error),
}

/// One session's notices couldn't be delivered.
#[derive(Debug, Error)]
enum DeliverError {
    #[error(transparent)]
    Lock(#[from] LockError),
    #[error(transparent)]
    Store(#[from] OpenError),
    #[error(transparent)]
    Agent(#[from] UnknownError),
    #[error(transparent)]
    Give(#[from] GiveError),
}

/// A session's watch ended.
#[derive(Debug, Error)]
pub enum WatchError {
    /// The lock that says it watches can't be held.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// This process doesn't drive the session's agent.
    #[error(transparent)]
    Agent(#[from] UnknownError),
    /// What waits couldn't be printed.
    #[error("cannot give the session what waits for it")]
    Give(#[source] Cause),
}

/// The waits couldn't be read and delivered once.
#[derive(Debug, Error)]
pub enum ReconcileError {
    /// The pull requests couldn't be read.
    #[error(transparent)]
    Observe(#[from] ObserveError),
    /// A session couldn't be given what waits for it.
    #[error(transparent)]
    Give(#[from] GiveError),
}

/// A handoff's recipient couldn't take its item as it registered a wait on it.
#[derive(Debug, Error)]
pub enum TakeError {
    /// The offer couldn't be read, or the recipient recorded.
    #[error("cannot use TJ's store")]
    Store(#[source] Cause),
    /// This process doesn't drive the session's agent.
    #[error(transparent)]
    Agent(#[from] UnknownError),
    /// Whether it is its launch's first conversation can't be told.
    #[error(transparent)]
    First(Cause),
    /// The item can't be handed to it.
    #[error("{thread} couldn't take the item {}", item.as_str())]
    Refused {
        /// The recipient's conversation.
        thread: NativeId,
        /// The item.
        item: ItemName,
        /// Why.
        #[source]
        source: AcceptError,
    },
}

/// That a session owns an issue couldn't be recorded.
#[derive(Debug, Error)]
enum OwnError {
    #[error(transparent)]
    Reference(#[from] tracker::ParseError),
    #[error(transparent)]
    Session(#[from] WriteError),
    #[error(transparent)]
    Link(#[from] LinkError),
}

/// A wait couldn't be registered.
#[derive(Debug, Error)]
pub enum RegisterError {
    /// The issue isn't one of GitHub's.
    #[error(transparent)]
    Issue(#[from] forge::ReferenceError),
    /// The item has no name.
    #[error(transparent)]
    Item(#[from] EmptyItemError),
    /// The folder isn't in a worktree.
    #[error(transparent)]
    Worktree(#[from] DiscoverError),
    /// The worktree's commit can't be read.
    #[error(transparent)]
    Head(#[from] HeadError),
    /// The issue's pull requests can't be read.
    #[error(transparent)]
    Read(#[from] github::ReadError),
    /// None of them can be waited for.
    #[error(transparent)]
    Candidate(#[from] wait::AcceptError),
    /// The session couldn't take the item a handoff gave it.
    #[error(transparent)]
    Take(#[from] TakeError),
    /// The issue isn't one of those a handoff of several names.
    #[error("{issue} is not one of the items {items}")]
    NotOne {
        /// The issue.
        issue: IssueRef,
        /// The items' name.
        items: String,
    },
    /// The issue's name can't be read as an item's.
    #[error(transparent)]
    Reference(#[from] tracker::ParseError),
    /// The wait couldn't be bound to the item.
    #[error(transparent)]
    Bind(#[from] BindError),
    /// The pull request changed in a way the wait can't follow.
    #[error(transparent)]
    Observe(#[from] wait::ObserveError),
    /// The wait couldn't be read or saved.
    #[error("cannot use TJ's store")]
    Store(#[source] Cause),
    /// Whether the session watches can't be told.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// This process doesn't drive the session's agent.
    #[error(transparent)]
    Agent(#[from] UnknownError),
}

impl RegisterError {
    fn unavailable(cause: impl Into<Cause>) -> Self {
        Self::Store(cause.into())
    }
}

/// A lock file of the state folder, whose lock the system frees when the process ends.
struct Lock {
    path: PathBuf,
    file: File,
}

impl Lock {
    /// Take it alone, and say whether nobody else held it.
    fn taken(&self) -> Result<bool, LockError> {
        match self.file.try_lock() {
            Ok(()) => Ok(true),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(source)) => Err(LockError {
                path: self.path.clone(),
                source,
            }),
        }
    }

    /// Wait for it, to hold it beside others that share it.
    fn shared(self) -> Result<Self, LockError> {
        match self.file.lock_shared() {
            Ok(()) => Ok(self),
            Err(source) => Err(LockError {
                path: self.path,
                source,
            }),
        }
    }
}

/// The name of a file that belongs to `what`, which may hold what no file's name can, such as the
/// `/` of an agent's own conversation ID.
fn file_name(what: impl fmt::Display) -> Uuid {
    const FILES: Uuid = Uuid::from_u128(0x3f0b_8a51_9c2e_4d67_b1a4_52f8_0e6d_79c3);
    Uuid::new_v5(&FILES, what.to_string().as_bytes())
}

impl Notices {
    /// Those of the state folder `state`, for sessions of `agents`.
    pub fn at(state: &Path, agents: &Agents) -> Self {
        Self {
            state: state.to_path_buf(),
            runtime: Runtime::of(state),
            github: github::Client,
            agents: agents.clone(),
        }
    }

    /// The background runtime of the state folder.
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Read every wait's pull request, and give each session TJ wakes itself what waits for it,
    /// once.
    pub fn reconcile(&self, db: &mut Store) -> Result<(), ReconcileError> {
        self.observe(db)?;
        for part in self.agents.iter() {
            if part.transport().watching("").is_none() {
                deliver(db, part, None, false)?;
            }
        }
        Ok(())
    }

    /// Read the pull request of each wait, and record what changed.
    fn observe(&self, db: &mut Store) -> Result<(), ObserveError> {
        let unavailable = |cause: Cause| ObserveError::Store(cause);
        for mut wait in db.waits().map_err(|error| unavailable(error.into()))? {
            match self.github.read(wait.issue()) {
                Ok(links) => {
                    wait.observe(&links)?;
                    db.save(&mut wait)
                        .map_err(|error| unavailable(error.into()))?;
                }
                Err(error) => {
                    db.record_error(&wait, &error.display_full().to_string())
                        .map_err(|error| unavailable(error.into()))?;
                }
            }
        }
        Ok(())
    }

    /// The lock file `name` of the state folder, made where it is missing.
    fn lock_file(&self, name: &str) -> Result<Lock, LockError> {
        let path = self.state.join(name);
        let opened = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| {
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(&path)
            });
        match opened {
            Ok(file) => Ok(Lock { path, file }),
            Err(source) => Err(LockError { path, source }),
        }
    }

    /// Poll the waits and deliver the review notices of each agent TJ wakes itself, every 15
    /// seconds while waits remain and doubling to two minutes, until told to stop.
    pub fn poll(&self, signals: &mpsc::Receiver<Signal>) -> Result<(), PollError> {
        // One poller polls a state folder's waits: a leaving runtime's poller finishes its round
        // under this lock while the next runtime's waits for it. Builds whose store is
        // `workflows.sqlite3` poll their own database under a lock of their own.
        let mut waiting = false;
        let polling = loop {
            let lock = self.lock_file("store-poller.lock")?;
            if lock.taken()? {
                break lock;
            }
            if !waiting {
                waiting = true;
                eprintln!(
                    "another process holds store-poller.lock, so waits are polled once it ends"
                );
            }
            match signals.recv_timeout(Duration::from_secs(1)) {
                Ok(Signal::Poll) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Signal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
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
                    "{} review notices stay pending: {}",
                    part.product(),
                    error.display_full()
                ),
            }
        }
        let held = &Mutex::new(HashSet::new());
        thread::scope(|scope| {
            let mut sending: HashMap<Owner, thread::ScopedJoinHandle<'_, ()>> = HashMap::new();
            let mut interval = FIRST_INTERVAL;
            loop {
                if let Err(error) = self.observe(&mut db) {
                    eprintln!("{}", error.display_full());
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
                                let worker = thread::Builder::new()
                                    .spawn_scoped(scope, move || {
                                        if let Err(error) = self.deliver_to(&owner, held) {
                                            eprintln!("{}", error.display_full());
                                        }
                                    })
                                    .map_err(PollError::Thread)?;
                                slot.insert(worker);
                            }
                        }
                    }
                    Err(error) => {
                        eprintln!("reading the review notices: {}", error.display_full());
                    }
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
    fn deliver_to(&self, owner: &Owner, held: &Mutex<HashSet<Owner>>) -> Result<(), DeliverError> {
        // One delivery to a session at a time, across runtimes: a leaving runtime's poller may
        // still be sending to it, and its next notice mustn't overtake that one. The lock is the
        // system's, so a crash releases it; a delivery held back waits for a later round.
        let sending = self.lock_file(&format!("deliveries/{}.lock", file_name(owner.handle())))?;
        if !sending.taken()? {
            if held.lock().is_ok_and(|mut held| held.insert(owner.clone())) {
                eprintln!(
                    "holding back review notices for {} session {}: another runtime is still sending to it",
                    owner.agent().as_str(),
                    owner.thread()
                );
            }
            return Ok(());
        }
        if let Ok(mut held) = held.lock() {
            held.remove(owner);
        }
        let mut db = Store::open(&self.state)?;
        deliver(&mut db, self.agents.of(owner.agent())?, Some(owner), false)?;
        Ok(())
    }

    /// The lock that `owner`'s watch holds shared while it runs.
    fn subscription(&self, owner: &Owner) -> Result<Lock, LockError> {
        let watch = format!("{}\n{}", owner.handle(), owner.profile().display());
        self.lock_file(&format!("watch-{}.lock", file_name(watch)))
    }

    /// Whether a watch runs for `owner`.
    pub fn subscribed(&self, owner: &Owner) -> Result<bool, LockError> {
        Ok(!self.subscription(owner)?.taken()?)
    }

    /// Print what waits for `owner` as it arrives; only the first when `once`.
    pub fn watch(&self, db: &mut Store, owner: &Owner, once: bool) -> Result<(), WatchError> {
        let part = self.agents.of(owner.agent())?;
        let _subscription = self.subscription(owner)?.shared()?;
        let session = owner.handle();
        let mut round = || -> Result<bool, GiveError> {
            let given = deliver(db, part, Some(owner), once)?;
            if once && given {
                return Ok(true);
            }
            Ok(tell(db, part.transport(), &session, once)? && once)
        };
        // A session whose watch ends hears of nothing more, so a locked store never ends it. Any
        // other failure, such as an output nobody reads any more, does.
        while !lock::outlast(None, || round().map_err(Cause::from)).map_err(WatchError::Give)? {
            thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    /// Some agents' new conversation isn't known until its screen exits, so a handoff's recipient hasn't taken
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
    ) -> Result<(), TakeError> {
        let unavailable = |cause: Cause| TakeError::Store(cause);
        let recipient = owner.handle();
        let Some(item) = db
            .handoff_item(tree.root(), name.as_str())
            .map_err(|error| unavailable(error.into()))?
        else {
            return Ok(());
        };
        if item.agent() != owner.agent() || item.owner() == Some(&recipient) {
            return Ok(());
        }
        let Some(offer) = db
            .waiting_offer(item.key(), owner.agent())
            .map_err(|error| unavailable(error.into()))?
        else {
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
        if !started.map_err(TakeError::First)? {
            return Ok(());
        }
        let items = items::offered(&offer, &item);
        let now = Utc::now();
        db.register_discovered(recipient.clone(), item.worktree(), now)
            .map_err(|error| unavailable(error.into()))?;
        db.accept_transfer(offer.id(), &recipient, &items, now)
            .map_err(|source| TakeError::Refused {
                thread: owner.thread().clone(),
                item: name.clone(),
                source,
            })?;
        Ok(())
    }

    /// Record that `owner`, which waits to finish `issue`, owns it now, whoever did before.
    fn own(
        db: &mut Store,
        owner: &Owner,
        issue: &IssueRef,
        directory: &Path,
    ) -> Result<(), OwnError> {
        let session = owner.handle();
        let item = Reference::parse(&issue.to_string(), None)?;
        let now = Utc::now();
        db.register_discovered(session.clone(), directory, now)?;
        db.link(&session, item, Role::owner(), now)?;
        Ok(())
    }

    /// Wait, for `owner`, for the pull request that closes `issue`, from the worktree of
    /// `directory`, and say what was recorded and what the session does next, one line each.
    /// `from_shell` says no session's agent called, so the session can't see where the wait is.
    pub fn register(
        &self,
        db: &mut Store,
        owner: &Owner,
        item: &str,
        issue: &str,
        directory: &Path,
        from_shell: bool,
    ) -> Result<String, RegisterError> {
        let issue = IssueRef::parse(issue)?;
        let name = ItemName::parse(item)?;
        let tree = Worktree::discover(directory)?;
        let links = self.github.read(&issue)?;
        let candidate = Candidate::accept(&links, &tree.head()?)?;
        self.take_the_offer_opening(db, owner, &name, &tree)?;
        // A handoff of several items has one name, and each item's own pull request finishes it.
        let several = items::named(item, tree.root()).unwrap_or_default();
        let (item, name) = if several.len() > 1 {
            if !several.contains(&Reference::parse(issue.as_str(), None)?) {
                return Err(RegisterError::NotOne {
                    issue,
                    items: item.to_owned(),
                });
            }
            // The wait goes under the issue's own name, so the name of them all is checked here.
            let owner = owner.handle();
            let handed = db
                .handoff_item(tree.root(), name.as_str())
                .map_err(RegisterError::unavailable)?;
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
        db.save(&mut wait).map_err(RegisterError::unavailable)?;
        if db.has_closeout(&wait).map_err(RegisterError::unavailable)? {
            return Ok(format!(
                "Local closeout recorded for {item} at {}.",
                candidate.revision().as_str()
            ));
        }
        // The wait is saved whatever follows: the runtime is only what polls it, and the owner is
        // what `tj item list` shows. The owner comes first, since a runtime that finds the pull
        // request merged leaves the issue with none.
        let unowned = Self::own(db, owner, &issue, directory).err();
        let unreached = self.runtime.ensure().err();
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
            owner.thread().as_str().shell_word()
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
                "TJ couldn't record that this session owns {issue}, so tj item list won't show it: {}",
                error.display_full()
            ));
        }
        if let Some(error) = unreached {
            lines.push(format!(
                "Checking the background runtime failed, so the wait may not be polled until a session starts one: {}",
                error.display_full()
            ));
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::item::{Created, Title, assignment::Assignment};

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

        fn tell(&self, _: &Message) -> Submission<TransportError> {
            use diesel::{Connection as _, connection::SimpleConnection as _};
            let file = self.0.join("store.sqlite3");
            let mut other = diesel::SqliteConnection::establish(file.to_str().unwrap()).unwrap();
            other.batch_execute("BEGIN EXCLUSIVE").unwrap();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(12));
                other.batch_execute("COMMIT").unwrap();
            });
            Ok(crate::domain::delivery::Receipt::Emitted)
        }
    }

    #[test]
    fn a_message_given_as_the_store_locks_is_recorded_and_still_ends_a_watch_for_one_event() {
        let state = tempfile::tempdir().unwrap();
        let mut store = Store::open(state.path()).unwrap();
        let session = Handle::parse("claude:019a0000-0000-7000-8000-0000000000a1").unwrap();
        let now = Utc::now();
        store
            .register_discovered(session.clone(), state.path(), now)
            .unwrap();
        let item = "https://github.com/paper/widget/issues/8";
        let assignment = Assignment::filed(
            TypedUuid::new_v4(),
            &Created::new(Reference::parse(item, None).unwrap(), None),
            &Title::parse("Review never settles").unwrap(),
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
