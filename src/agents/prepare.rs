//! Opening a client's own screen, the session service every launcher runs: `tj claude`,
//! `tj codex`, `tj recover <id>` and a handoff's recipient, through the same [`Driver`] port;
//! the claim that recipient holds on its transfer; and whether something has a session open.

/// A subagent, run to its end without a screen.
pub mod headless;
/// A session's restart, as its tab carries it out.
mod restart;
/// A tab's subagents, from its side: starting each, and seeing to those that ended.
mod subagents;

#[cfg(unix)]
use std::io::IsTerminal as _;
use std::{
    collections::HashMap,
    error::Error as StdError,
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write as _},
    mem,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, TimeDelta, Utc};
use display_full_error::DisplayFullErrorExt as _;
#[cfg(unix)]
use newtype_uuid::GenericUuid as _;
use newtype_uuid::TypedUuid;
use thiserror::Error;
use url::Url;
use uuid::Uuid;

use self::subagents::Started;
use super::{
    codex::{self, Program, binding, server::Server},
    records::{self, Last},
};
use crate::{
    awake::{self, Awake, Sleeps, turns::Turns},
    development::CommandExt as _,
    domain::{
        client::Client,
        delivery::{Failure as Undelivered, Receipt, Submission},
        item::handoff::{State, TabTitle, Transfer},
        lane,
        message::{Body, Message, ports::Messages as _},
        owner::{Owner, ProfileError},
        plugin::{
            Selection,
            service::{self, Ports, Prepared, prepare},
        },
        report::{Failure, ports::Reports as _},
        session::{
            Caller, Conversation, EndReason, Group, Handle, Launch, Placement, Screen, Session,
            Start, State as Recorded, Title, Wrapper,
            fork::{Destination, Fork},
            ports::{Driver, ProcessTableError, Processes, Running},
            restart::{self as restarts, Restart},
        },
        standards::Skills,
        tab::{self, Items},
        tracker::{self, Reference},
    },
    folders::{Folders, PathExt as _, UnknownError},
    history::{self, claude::Profile as ClaudeProfile},
    ipc::{
        link::{ConnectError, Copies, Link},
        runtime::{ConnectorError, Runtime, TokioError, tokio},
    },
    notes::session::{self as notes, BriefError},
    plugins::{
        marketplace::remote::Followed,
        revisions::{Tree, TreeSkillsError},
        upstream::{AddressError, Upstream},
    },
    processes::{
        Ancestor, CodexScreens, Table,
        child::{self, Child, Seat, WaitError, Waited},
        ending,
        signals::{self, AtomicBoolExt as _, Endings, EndingsError},
    },
    project::{
        items,
        lanes::{self, Guide},
        pinned::{self, PrintError},
        selection::{self, Checkout},
    },
    sqlite::{
        self, Store, lock,
        waits::{self, Claim, Claimed},
        worker::{SpawnError, Stopped, Worker},
    },
    terminal::{self, Called, Renames},
    update::{gate, outdated::Outdated},
    worktree::{DiscoverError, LOCATION_VARIABLES, Worktree},
};

#[cfg(unix)]
use crate::terminal::tmux::{ServerFolder, ServerFolderError};

/// The exit code of a session TJ was asked to end: the client was ended with `SIGTERM`, so
/// 128 plus its number, as a shell gives it.
const ENDED: u8 = 128 + 15;

/// How often what a tab runs is looked at: a client for a restart it is due, and its subagents.
const LOOK: Duration = Duration::from_secs(1);

/// A failure of any kind, kept with its causes.
type Cause = Box<dyn StdError + Send + Sync>;

/// A session couldn't be opened.
#[derive(Debug, Error)]
pub enum OpenError {
    /// One of TJ's folders or the client's profile isn't known.
    #[error(transparent)]
    Folders(#[from] UnknownError),
    /// The folder it would start in is no folder.
    #[error("cannot start {} in {}, which is not a folder", .client.product(), .folder.display())]
    NotFolder {
        /// The client.
        client: Client,
        /// The folder.
        folder: PathBuf,
    },
    /// The signals that end this process couldn't be taken.
    #[error(transparent)]
    Endings(#[from] EndingsError),
    /// This process can't wait for the runtime and the store.
    #[error(transparent)]
    Tokio(#[from] TokioError),
    /// What reaches the background runtime couldn't be made.
    #[error(transparent)]
    Connector(#[from] ConnectorError),
    /// The background runtime didn't answer.
    #[error("cannot reach TJ's background runtime")]
    Runtime(#[source] ConnectError),
    /// The store couldn't be opened, or updated from an earlier build's.
    #[error(transparent)]
    Store(#[from] sqlite::OpenError),
    /// The store's thread couldn't be started.
    #[error(transparent)]
    Worker(#[from] SpawnError),
    /// The store's thread ended.
    #[error(transparent)]
    Stopped(#[from] Stopped),
    /// The transfer couldn't be held while its recipient opens.
    #[error(transparent)]
    Claim(#[from] ClaimError),
    /// Another recipient holds the transfer.
    #[error("transfer {0} already has a recipient opening it")]
    Claimed(TypedUuid<Transfer>),
    /// What it opens couldn't be read from the store, or can't be opened.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// Whether its folder is in a Git worktree couldn't be told.
    #[error("cannot identify the Git worktree of {}", .folder.display())]
    Worktree {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: DiscoverError,
    },
    /// The client's driver couldn't be made, or couldn't tell whether the folder is trusted.
    #[error(transparent)]
    Driver(Cause),
    /// What the project selects couldn't be read.
    #[error(transparent)]
    Selection(#[from] selection::ReadError),
    /// What the selection leaves out couldn't be said.
    #[error(transparent)]
    Print(#[from] PrintError),
    /// GitHub can't be read at the address given.
    #[error(transparent)]
    Address(#[from] AddressError),
    /// The plugins couldn't be held at their pins.
    #[error(transparent)]
    Prepare(#[from] service::PrepareError),
    /// That the pins are older ones couldn't be said.
    #[error(transparent)]
    Stale(io::Error),
    /// A plugin's skills couldn't be read.
    #[error(transparent)]
    Skills(#[from] TreeSkillsError),
    /// What its agents judge lanes by couldn't be read.
    #[error(transparent)]
    Lanes(#[from] lanes::ReadError),
    /// The session can't be told of the memory notes.
    #[error(transparent)]
    Notes(#[from] BriefError),
    /// The launch's own folder couldn't be created.
    #[error("cannot create {}", .folder.display())]
    Scratch {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The client's profile can't name the session's notices.
    #[error(transparent)]
    Owner(#[from] ProfileError),
    /// The notices and messages waiting for the session couldn't be claimed.
    #[error(transparent)]
    Notices(#[from] waits::ClaimError),
    /// The client couldn't be run.
    #[error(transparent)]
    Run(#[from] RunError),
}

/// What a launch opens couldn't be read from the store, or can't be opened.
#[derive(Debug, Error)]
pub enum ResolveError {
    /// The store's thread ended.
    #[error(transparent)]
    Stopped(#[from] Stopped),
    /// The transfer or the saved session couldn't be read.
    #[error(transparent)]
    Read(#[from] sqlite::ReadError),
    /// What the conversation to copy runs with couldn't be told.
    #[error("cannot tell what the conversation to copy runs with")]
    Last(#[from] records::ReadError),
    /// The store has no such transfer.
    #[error("no transfer {0}")]
    Unknown(TypedUuid<Transfer>),
    /// The transfer was taken or withdrawn.
    #[error("transfer {id} is {state}, not waiting for a recipient")]
    NotOffered {
        /// The transfer.
        id: TypedUuid<Transfer>,
        /// What became of it.
        state: State,
    },
    /// The transfer is for the other client.
    #[error("transfer {id} is for a {} session", .client.product())]
    OtherClient {
        /// The transfer.
        id: TypedUuid<Transfer>,
        /// The client it is for.
        client: Client,
    },
}

/// A client couldn't be run.
#[derive(Debug, Error)]
pub enum RunError {
    /// Its driver couldn't make its screen ready.
    #[error(transparent)]
    Start(Cause),
    /// The process table couldn't be read.
    #[error(transparent)]
    Processes(#[from] ProcessTableError),
    /// This process isn't in the process table.
    #[error("cannot find tj's own process")]
    NoProcess,
    /// The launch couldn't be recorded.
    #[error(transparent)]
    Record(Cause),
    /// The folder of the session's own tmux servers couldn't be created.
    #[cfg(unix)]
    #[error(transparent)]
    Tmux(#[from] ServerFolderError),
    /// The client's program couldn't be started.
    #[error(transparent)]
    Child(#[from] child::StartError),
    /// Whether the client has exited couldn't be told.
    #[error(transparent)]
    Wait(#[from] WaitError),
    /// What a client without a screen prints couldn't be kept.
    #[error("cannot keep what the client prints")]
    Output(#[source] io::Error),
}

/// A transfer couldn't be held for its recipient.
#[derive(Debug, Error)]
pub enum ClaimError {
    /// The folder of the claims couldn't be created.
    #[error("cannot create {}", .path.display())]
    Create {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The claim's lock file couldn't be opened.
    #[error("cannot open {}", .path.display())]
    Open {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The claim's lock file couldn't be locked.
    #[error("cannot lock {}", .path.display())]
    Lock {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// What an earlier holder recorded couldn't be removed.
    #[error("cannot clear {}", .path.display())]
    Clear {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The holder couldn't record itself.
    #[error("cannot write {}", .path.display())]
    Record {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// Which Codex thread a launch started first couldn't be told.
#[derive(Debug, Error)]
pub enum FirstThreadError {
    /// Codex's program couldn't be found.
    #[error(transparent)]
    Program(#[from] codex::FindError),
    /// Codex's app server couldn't be started.
    #[error("cannot start Codex to read its threads")]
    Server(#[source] codex::server::Error),
    /// Its threads couldn't be read.
    #[error("cannot find the launch's first Codex thread")]
    Threads(#[source] binding::SearchError),
}

/// What a launch opens: which conversation, in which folder, and how the tab is named.
pub struct Opening {
    /// The conversation.
    pub conversation: Conversation,
    /// The folder the client starts in.
    pub folder: PathBuf,
    /// What the tab says the work is, if TJ names it.
    pub title: Option<Title>,
    /// The tracker items the conversation works on, which start the tab's name.
    pub items: Vec<Reference>,
    /// Those of them a handoff gives it, which it comes to own once it takes the handoff.
    pub handed: Vec<Reference>,
    /// Every tracker item the conversation has had, which a name it has may start with.
    pub had: Vec<Reference>,
    /// The saved conversation `tj recover` found.
    pub saved: Option<history::Conversation>,
    /// The model family and effort of the lane a handoff chose; `None` keeps the client's own.
    pub setting: Option<lane::Setting>,
    /// The first prompt, as a handoff's assignment.
    pub prompt: Option<String>,
    /// The handoff this launch is the recipient of, which fills in the rest from the store.
    pub transfer: Option<TypedUuid<Transfer>>,
    /// Whether the tab was named as it opened, which only a handoff's is.
    tab_named: bool,
    /// The restart this launch carries out.
    restart: Option<TypedUuid<Restart>>,
    /// The conversation it opens a copy of, and where that works.
    fork: Option<Fork>,
}

impl Opening {
    /// A new conversation in `folder`.
    pub fn new(folder: &Path) -> Self {
        Self {
            conversation: Conversation::New,
            folder: folder.to_path_buf(),
            title: None,
            items: Vec::new(),
            handed: Vec::new(),
            had: Vec::new(),
            saved: None,
            setting: None,
            prompt: None,
            transfer: None,
            tab_named: false,
            restart: None,
            fork: None,
        }
    }

    /// The conversation `saved`, in the folder it was recorded in.
    pub fn resume(saved: history::Conversation) -> Self {
        let mut opening = Self::new(saved.directory());
        opening.conversation = Conversation::Resume(saved.handle());
        opening.saved = Some(saved);
        opening
    }

    /// The recipient of the transfer `id`, started from `folder` but opened in the item's
    /// worktree on the lane's model and effort with the assignment, once [`Self::resolve`] reads
    /// the offer from the store.
    pub fn handoff(folder: &Path, id: TypedUuid<Transfer>) -> Self {
        Self {
            transfer: Some(id),
            tab_named: true,
            ..Self::new(folder)
        }
    }

    /// Claim the review notices and messages waiting for the Codex thread this opening resumes in
    /// `client`, and add them to its first prompt. TJ can't yet wake a Codex thread, so what is
    /// for a Codex session waits until it is next opened through TJ. Claude's sessions receive
    /// theirs through `tj watch`.
    fn hold_notices(
        &mut self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        folders: &Folders,
        client: Client,
    ) -> Result<Held, OpenError> {
        let (Client::Codex, Conversation::Resume(handle)) = (client, self.conversation) else {
            return Ok(Held::default());
        };
        let owner = Owner::new(
            Client::Codex,
            folders.codex()?.to_path_buf(),
            handle.native_id(),
        )?;
        let Claimed { notices, messages } =
            runtime.block_on(worker.run(move |store| store.claim_all(&owner)))??;
        let (mut texts, notices): (Vec<String>, Vec<Claim>) = notices
            .into_iter()
            .map(|(notice, claim)| (notice.to_string(), claim))
            .unzip();
        texts.extend(
            messages
                .iter()
                .map(|message| message.body().as_str().to_owned()),
        );
        if !texts.is_empty() {
            let held = texts.join("\n\n");
            self.prompt = Some(match self.prompt.take() {
                Some(first) => format!("{first}\n\n{held}"),
                None => held,
            });
        }
        Ok(Held { notices, messages })
    }

    /// For a handoff's recipient, the conversation, folder, title, lane and first prompt its
    /// offer recorded; any other opening as it is.
    fn resolve(
        self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        folders: &Folders,
        client: Client,
    ) -> Result<Self, ResolveError> {
        let Some(id) = self.transfer else {
            return self.recorded(runtime, worker);
        };
        let handoff = runtime
            .block_on(worker.run(move |store| store.handoff(id)))??
            .ok_or(ResolveError::Unknown(id))?;
        if handoff.transfer.state() != State::Offered {
            return Err(ResolveError::NotOffered {
                id,
                state: handoff.transfer.state(),
            });
        }
        if handoff.client != client {
            return Err(ResolveError::OtherClient {
                id,
                client: handoff.client,
            });
        }
        // A named recipient keeps the items it owns, and comes to own these too.
        let requested = handoff.transfer.requested();
        let session = match requested {
            Some(handle) => runtime.block_on(worker.run(move |store| store.session(handle)))??,
            None => None,
        };
        let session = session.as_ref();
        let mut items: Vec<_> = session.map_or_default(|s| s.owned().cloned().collect());
        let mut had: Vec<_> = session.map_or_default(|s| s.ever_owned().cloned().collect());
        // A task's text that mentions an item is no item's name.
        let handed = items::offered(&handoff.transfer, &handoff.item);
        for item in &handed {
            for list in [&mut items, &mut had] {
                if !list.contains(item) {
                    list.push(item.clone());
                }
            }
        }
        Ok(Self {
            conversation: requested.map_or(Conversation::New, Conversation::Resume),
            folder: handoff
                .directory
                .unwrap_or_else(|| handoff.item.worktree().to_path_buf()),
            title: handoff.item.title().map(TabTitle::to_session_title),
            items,
            handed,
            had,
            saved: None,
            setting: match (handoff.decision, handoff.copy_of) {
                (Some(decision), _) => Some(decision.setting),
                // Given no lane, a copy runs on what its original does.
                (None, Some(original)) => Last::of(original, folders)?.setting,
                (None, None) => None,
            },
            prompt: handoff.prompt,
            transfer: Some(id),
            tab_named: true,
            restart: None,
            fork: handoff.copy_of.map(|from| Fork {
                from,
                into: Destination::Tab,
            }),
        })
    }

    /// This opening of a saved conversation with the items its session owns, and named when TJ
    /// named it before or it has any: by the name it was given, or else the title TJ recorded, or
    /// else the start of what its client calls it.
    fn recorded(
        mut self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
    ) -> Result<Self, ResolveError> {
        let Conversation::Resume(handle) = self.conversation else {
            return Ok(self);
        };
        let session = runtime.block_on(worker.run(move |store| store.session(handle)))??;
        let Some(session) = session else {
            return Ok(self);
        };
        self.items = session.owned().cloned().collect();
        self.had = session.ever_owned().cloned().collect();
        if session.title().is_none() && self.items.is_empty() {
            return Ok(self);
        }
        let had = Items::new(&self.had, items::tracker(&self.folder).as_ref());
        let saved = self.saved.as_ref();
        let words = saved
            .and_then(history::Conversation::name)
            .or(session.title().map(Title::as_str))
            .map(|name| had.strip(name).to_owned())
            .or_else(|| saved.map(|saved| tab::brief(saved.title())));
        self.title = words.and_then(|words| Title::parse(&words).ok());
        Ok(self)
    }
}

/// How often TJ looks at what its tab is called.
const NAME_POLL: Duration = Duration::from_secs(5);

/// How a launch names its tab.
struct Naming {
    /// What the work is.
    words: Option<Title>,
    /// The items the launch opened for.
    items: Vec<Reference>,
    /// Those of them a handoff gives its conversation.
    handed: Vec<Reference>,
    /// Whether the launch has tried to take that handoff, however that went.
    tried: AtomicBool,
    /// Every item its conversation has had.
    had: Vec<Reference>,
    /// The project's tracker, whose items need no repository in the name.
    tracker: Option<tracker::Selection>,
}

/// A name TJ gave a tab.
struct Put {
    /// The whole name.
    name: String,
    /// Those of this session's items that it starts with.
    own: Items,
    /// What it says after every session's items.
    words: String,
}

impl Put {
    /// The tab's name `name`, where `known` are the items this session may have put there and
    /// `others` those of the other sessions in the tab.
    fn new(name: &str, known: &Items, others: &Items) -> Self {
        let none = Items::default();
        Self {
            name: name.to_owned(),
            own: known.leading(name, others),
            words: none.name(name, &known.and(others), &none),
        }
    }
}

/// What a tab that TJ named is called without TJ, and what TJ called it.
struct Renamed {
    /// The name someone gave it, without any session's items, or `None` when it has its name from
    /// what runs in it.
    before: Option<String>,
    /// The names it may have from TJ: the last one, and until the terminal confirms that, the one
    /// it had.
    put: Vec<Put>,
}

impl Renamed {
    /// The tab `called` this, which is about to get the name `name`, where `known` are the
    /// items this session may have put there and `others` those of the other sessions in the tab.
    /// `before` is what it is without TJ, when that is known.
    fn giving(
        name: &str,
        called: &Called,
        known: &Items,
        others: &Items,
        before: Option<Self>,
    ) -> Self {
        let had = Put::new(&called.name, known, others);
        let before = match before {
            Some(renamed) => renamed.before,
            None => Some(had.words.clone()).filter(|words| called.given && !words.is_empty()),
        };
        Self {
            before,
            put: vec![Put::new(name, known, others), had],
        }
    }

    /// The tab is `called` this now, where `known` are the items this session put there and
    /// `others` those of the other sessions in it. A name that differs from TJ's only in their
    /// items is another `tj`'s, which never changes the words or this session's items. Any other
    /// is one that someone gave it.
    fn see(&mut self, called: &Called, known: &Items, others: &Items) {
        if self.put.iter().any(|put| put.name == called.name) {
            return;
        }
        let now = Put::new(&called.name, known, others);
        let theirs = |put: &Put| put.words == now.words && put.own == now.own;
        if !called.given {
            self.before = None;
        } else if !self.put.iter().any(theirs) {
            self.before = Some(now.words.clone()).filter(|words| !words.is_empty());
        }
        self.put = vec![now];
    }

    /// Call the tab in `terminal`, which is `called` this, what it is without this session, whose
    /// items are `known`. The items in it of `others`, the other sessions in the tab, stay in a
    /// name someone gave it. A name from what runs in the tab is released, which tells the
    /// others whose it is, and they put their items back.
    fn restore(mut self, terminal: &dyn Renames, called: &Called, known: &Items, others: &Items) {
        self.see(called, known, others);
        let name = self.before.map(|words| {
            let others = others.leading(&called.name, known);
            others.name(&words, &others, &Items::default())
        });
        let already = match &name {
            Some(name) => *name == called.name,
            None => !called.given,
        };
        if !already {
            // The client has ended, so nothing stops this but its own time limit.
            terminal::rename(terminal, name.as_deref(), &AtomicBool::new(false));
        }
    }
}

/// The items of the other sessions that run now and are named in the tab's name `called`, but
/// for those of `conversation`, as `tracker`'s project writes them.
fn others(
    store: &mut Store,
    conversation: Option<Handle>,
    called: &str,
    tracker: Option<&tracker::Selection>,
) -> Result<Items, Cause> {
    let mut found = Vec::new();
    for linked in store.items()? {
        let Some(owner) = linked.owner().filter(|owner| Some(*owner) != conversation) else {
            continue;
        };
        let written = linked.item.short(tracker);
        if !called.split_whitespace().any(|word| word == written) {
            continue;
        }
        let wrapper = store.session(owner)?.and_then(|session| session.wrapper());
        if wrapper.is_some_and(|wrapper| wrapper.is_running(&Table).unwrap_or(false)) {
            found.push(linked.item);
        }
    }
    Ok(Items::new(&found, tracker))
}

impl Naming {
    /// The tab's name as the launch opens, when TJ gives it one.
    fn name(&self) -> Option<Title> {
        let words = self.words.as_ref().map_or("", Title::as_str);
        let had = Items::new(&self.had, self.tracker.as_ref());
        let items = Items::new(&self.items, self.tracker.as_ref());
        Title::parse(&items.name(words, &had, &Items::default())).ok()
    }

    /// The items of the other sessions in the tab `called` this, or `None` when the store can't be
    /// read.
    fn others(
        &self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        conversation: Option<Handle>,
        called: &Called,
    ) -> Option<Items> {
        let (name, tracker) = (called.name.clone(), self.tracker.clone());
        runtime
            .block_on(worker.run(move |store| others(store, conversation, &name, tracker.as_ref())))
            .ok()?
            .ok()
    }

    /// Take this session's items, `known`, out of the name of the tab in `terminal`, as
    /// [`Renamed::restore`] does.
    fn restore(
        &self,
        terminal: &dyn Renames,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        conversation: Option<Handle>,
        (renamed, known): (Renamed, Items),
    ) {
        if let Some(called) = terminal::called(terminal, &AtomicBool::new(false)) {
            // A store that can't be read names no other session, and this one's items still go.
            let others = self.others(runtime, worker, conversation, &called);
            renamed.restore(terminal, &called, &known, &others.unwrap_or_default());
        }
    }

    /// Call the tab that this process runs in what [`Self::name`] says, as a program asks its
    /// terminal to, which holds until the client says something else.
    #[cfg(unix)]
    fn announce(&self) {
        let mut out = io::stdout().lock();
        if let Some(name) = self.name()
            && out.is_terminal()
        {
            // A control character would end the name and start a command to the terminal. The tab
            // is only called something else when this fails.
            let name: String = name.as_str().chars().filter(|c| !c.is_control()).collect();
            let _ = write!(out, "\x1b]2;{name}\x07").and_then(|()| out.flush());
        }
    }

    /// Keep the items that `conversation`'s session owns at the start of the tab's name in
    /// `terminal`, whoever changes either, until `ended` closes; until a handoff's recipient,
    /// which `recipient` says this is, has tried to take it, those the launch opened with. A tab
    /// `tj handoff` didn't open is first given the launch's own name, unless another session named it, and
    /// what it is without this session is returned with the items to take out of it, for
    /// [`Self::restore`].
    #[expect(clippy::too_many_arguments, reason = "what a launch's threads share")]
    fn keep(
        &self,
        terminal: &dyn Renames,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        conversation: Option<Handle>,
        recipient: bool,
        ended: &Receiver<()>,
        stopped: &AtomicBool,
    ) -> Option<(Renamed, Items)> {
        // `known` is the items this session may have put in the name: one it lost is taken out
        // once, since the session that has it now may be in the same tab.
        let (mut items, mut known) = (self.items.clone(), self.had.clone());
        // What the work is may name an item too, which goes for good once the session loses it.
        let mut ever = known.clone();
        let mut renamed: Option<Renamed> = None;
        if !recipient
            && let Some(name) = self.name()
            && let Some(called) = terminal::called(terminal, stopped)
            && let Some(others) = self.others(runtime, worker, conversation, &called)
        {
            let had = Items::new(&known, self.tracker.as_ref());
            if others.leading(&called.name, &had).is_empty() {
                renamed = Some(Renamed::giving(name.as_str(), &called, &had, &others, None));
                terminal::rename(terminal, Some(name.as_str()), stopped);
            }
        }
        loop {
            // A store that can't be read now leaves the items as they were.
            if let Some(handle) = conversation
                && (!recipient || self.tried.load(Ordering::Acquire))
                && let Ok(Ok(Some(session))) =
                    runtime.block_on(worker.run(move |store| store.session(handle)))
            {
                items = session.owned().cloned().collect();
            }
            known.extend(items.iter().cloned());
            for item in &items {
                if !ever.contains(item) {
                    ever.push(item.clone());
                }
            }
            if !known.is_empty() || (self.words.is_some() && !recipient) {
                let has = Items::new(&items, self.tracker.as_ref());
                let known_now = Items::new(&known, self.tracker.as_ref());
                let others = |called: &Called| self.others(runtime, worker, conversation, called);
                let words = self.words.as_ref().map(|words| {
                    let ever = Items::new(&ever, self.tracker.as_ref());
                    Items::default().name(words.as_str(), &ever, &Items::default())
                });
                let words = words.as_deref().filter(|words| !words.is_empty());
                if Self::look(
                    terminal,
                    words,
                    &has,
                    &known_now,
                    others,
                    &mut renamed,
                    stopped,
                ) {
                    known.clone_from(&items);
                }
            }
            if ended.recv_timeout(NAME_POLL) != Err(RecvTimeoutError::Timeout) {
                break;
            }
        }
        let known = Items::new(&known, self.tracker.as_ref());
        renamed
            .filter(|_| !recipient)
            .map(|renamed| (renamed, known))
    }

    /// Put `items` at the start of the tab's name if they aren't there, in place of any of
    /// `known`, before `words`, what the work is, when nobody named the tab, and return whether the name is now right. `others` gives the items of the other
    /// sessions in the tab. While it has any, no session changes the words, so what each sees
    /// change is what someone gave the tab.
    fn look(
        terminal: &dyn Renames,
        words: Option<&str>,
        items: &Items,
        known: &Items,
        others: impl Fn(&Called) -> Option<Items>,
        renamed: &mut Option<Renamed>,
        stopped: &AtomicBool,
    ) -> bool {
        let Some(called) = terminal::called(terminal, stopped) else {
            return false;
        };
        let Some(others) = others(&called) else {
            return false;
        };
        if let Some(renamed) = renamed {
            renamed.see(&called, known, &others);
        }
        let given = renamed
            .as_ref()
            .map_or(called.given, |renamed| renamed.before.is_some());
        // A tab that has its name from the client still says what the client does.
        let unnamed = words.is_none() && !given;
        if unnamed && items.is_empty() {
            let released = renamed.is_none() || terminal::rename(terminal, None, stopped);
            if released {
                *renamed = None;
            }
            return released;
        }
        let alone = others.leading(&called.name, known).is_empty();
        let from = match (words, &called.window) {
            (Some(words), _) if !given && alone => words,
            (None, Some(window)) if !given && alone => tab::unsigned(window),
            _ => &called.name,
        };
        let name = items.name(from, known, &others);
        if name == called.name {
            return true;
        }
        let new = Some(name.as_str()).filter(|name| !name.is_empty());
        // Recorded first, since a rename that is stopped may still have reached the terminal.
        let giving = Renamed::giving(&name, &called, known, &others, renamed.take());
        let giving = renamed.insert(giving);
        let done = terminal::rename(terminal, new, stopped);
        if done {
            giving.put.truncate(1);
        }
        done
    }
}

/// The folder of the launch `id`'s own files in TJ's state folder `state`, which goes when the
/// launch ends.
pub fn folder(state: &Path, id: TypedUuid<Launch>) -> PathBuf {
    state.join("launches").join(id.to_string())
}

/// Open `opening` in the client of the driver `make` builds on the launch's store and the flag
/// that says this process was asked to end, from the command `command` (`tj <command>`), which
/// `caller` runs with `folders`, reading GitHub through `api` where a development build is given
/// one: make sure this build is current, reach the runtime,
/// hold the selected plugins at their pins, record the launch, and run the client's own screen
/// in the foreground until it exits, ending everything it started. Returns the client's exit
/// code, or 128 plus the signal that ended it.
pub fn open<D: Driver, E: Into<Box<dyn StdError + Send + Sync>>>(
    make: impl FnOnce(Arc<Worker>, Arc<AtomicBool>) -> Result<D, E>,
    opening: Opening,
    command: &str,
    caller: &Caller,
    folders: &Folders,
    api: Option<&Url>,
) -> Result<ExitCode, OpenError> {
    let state = folders.state()?;
    if let ControlFlow::Break(code) =
        gate::require_current(caller, folders, command, ExitCode::FAILURE)
    {
        return Ok(code);
    }
    if !opening.folder.is_dir() {
        return Err(OpenError::NotFolder {
            client: D::CLIENT,
            folder: opening.folder,
        });
    }
    // Taken before anything starts, so a closed tab still ends what this launch started.
    let endings = Endings::take(signals::Work::Client, Store::refusing(state))?;
    let mut store = Store::open(state)?;
    Outdated::announce(&mut store);
    let (mut tab, link) = Tab::reach(folders, api, endings, store)?;
    // One recipient opens a transfer at a time, and its sender can't cancel it meanwhile.
    let claim = opening
        .transfer
        .map(|id| RecipientClaim::take(state, id)?.ok_or(OpenError::Claimed(id)))
        .transpose()?;
    let opening = opening.resolve(&tab.runtime, &tab.worker, folders, D::CLIENT)?;
    if !opening.folder.is_dir() {
        return Err(OpenError::NotFolder {
            client: D::CLIENT,
            folder: opening.folder,
        });
    }
    let launch = TypedUuid::<Launch>::new_v4();
    // Which launch and folder hold the claim, so only the client's first conversation takes the
    // item before the launch binds it.
    if let Some(claim) = &claim {
        claim.record(&Holder::new(
            launch,
            Utc::now().timestamp(),
            opening.folder.clone(),
        ))?;
    }
    // Outside Git is no failure, but a folder Git can't tell about, as with corrupt worktree
    // metadata, may hold a repository's rules the session would skip.
    let worktree =
        Worktree::discover_if_in_git(&opening.folder).map_err(|source| OpenError::Worktree {
            folder: opening.folder.clone(),
            source,
        })?;
    let mut driver = make(Arc::clone(&tab.worker), tab.endings.shared_flag())
        .map_err(|error| OpenError::Driver(error.into()))?;
    tab.admitted = tab
        .runtime
        .block_on(driver.admits(&opening.folder))
        .map_err(|error| OpenError::Driver(Box::new(error)))?;
    let ready = tab.ready(
        &driver,
        launch,
        opening,
        worktree.as_ref(),
        claim,
        &mut notes::aloud,
    )?;
    let Some(ready) = ready else {
        return Ok(ExitCode::from(ENDED));
    };
    tab.run(&mut driver, ready, link)
}

/// What every launch of one tab shares.
struct Tab<'a> {
    folders: &'a Folders,
    /// TJ's state folder.
    state: &'a Path,
    api: Option<&'a Url>,
    runtime: tokio::runtime::Runtime,
    background: Runtime,
    worker: Arc<Worker>,
    endings: Endings,
    /// This process, which its launches and their subagents belong to.
    wrapper: Wrapper,
    /// Whether the folder's own selection may load, which the user was asked once.
    admitted: bool,
    subagents: Started,
}

/// A launch with all its client starts with ready.
struct Ready {
    opened: Opened,
    start: Start,
    /// The root of its folder's Git worktree.
    worktree: Option<PathBuf>,
}

impl<'a> Tab<'a> {
    /// A tab on `store`, open already since updating it may take longer than the runtime waits,
    /// that no folder's selection loads in yet; and its link to TJ's background runtime, held
    /// while it runs, so the runtime polls its waits and sweeps whatever it leaves when this
    /// process is killed.
    fn reach(
        folders: &'a Folders,
        api: Option<&'a Url>,
        endings: Endings,
        store: Store,
    ) -> Result<(Self, Link), OpenError> {
        let state = folders.state()?;
        let background = Runtime::of(state);
        let runtime = tokio()?;
        let link = runtime
            .block_on(background.connector()?.connect(None))
            .map_err(OpenError::Runtime)?;
        let wrapper = Wrapper::running(std::process::id(), &Table)
            .map_err(RunError::from)?
            .ok_or(RunError::NoProcess)?;
        let tab = Self {
            folders,
            state,
            api,
            runtime,
            background,
            worker: Arc::new(Worker::spawn(store)?),
            endings,
            wrapper,
            admitted: false,
            subagents: Started::default(),
        };
        Ok((tab, link))
    }

    /// Record `child`'s process group under this process, so the runtime ends it if this process
    /// dies.
    fn record_group(&self, child: &Child) {
        let (wrapper, group) = (self.wrapper, child.group());
        let recorded = self.runtime.block_on(
            self.worker
                .run(move |store| store.record_group(wrapper, group)),
        );
        if let Err(error) = settled(recorded) {
            report(&format!(
                "recording a process group: {}",
                error.display_full()
            ));
        }
    }

    /// Forget `group`, once it has ended.
    fn forget_group(&self, group: Group) {
        let forgot = self
            .runtime
            .block_on(self.worker.run(move |store| store.forget_group(group)));
        if let Err(error) = settled(forgot) {
            report(&format!(
                "forgetting a process group: {}",
                error.display_full()
            ));
        }
    }

    /// Make `launch` ready to open `opening`, in the Git worktree `worktree` if its folder is in
    /// one, holding `claim`, with the plugins, skills and notes as they are now. What the user
    /// should know goes to `say`. `None` once this process is asked to end.
    fn ready<D: Driver>(
        &self,
        driver: &D,
        launch: TypedUuid<Launch>,
        mut opening: Opening,
        worktree: Option<&Worktree>,
        claim: Option<RecipientClaim>,
        say: &mut dyn FnMut(&str) -> io::Result<()>,
    ) -> Result<Option<Ready>, OpenError> {
        // Asked to end while starting: nothing has started that needs ending.
        if self.endings.asked() {
            return Ok(None);
        }
        let selection = match worktree {
            Some(tree) if self.admitted => Checkout::new(tree.clone()).selection()?,
            // Outside Git, or where the client won't load the repository's own selection, a session
            // loads no plugin of TJ's selection.
            _ => Selection::default(),
        };
        pinned::note(&selection, say)?;
        let personal = selection
            .personal()
            .map(|(identity, _)| identity.clone())
            .collect();
        let Some(prepared) = self.plugins(driver, selection)? else {
            return Ok(None);
        };
        if let Some(stale) = &prepared.stale {
            say(&format!(
                "used the tommystandards marketplace at {}, as last read, because GitHub \
                 couldn't be asked: {}",
                stale.commit.as_str(),
                stale.reason
            ))
            .map_err(OpenError::Stale)?;
        }
        let skills = prepared
            .replicas
            .iter()
            .map(|replica| Tree::new(replica.revision().clone(), replica.folder()).skills())
            .collect::<Result<Vec<_>, _>>()?;
        let listing = skills.iter().map(|skills| skills.listing).sum();
        let always_on = Skills::new(skills.into_iter().flat_map(|skills| skills.always_on));
        let notes = notes::brief(
            worktree,
            &opening.folder,
            self.folders,
            self.admitted,
            &self.runtime,
            &self.endings,
            say,
        )?;
        let guide = match worktree {
            Some(tree) if self.admitted => lanes::text(tree, &prepared.replicas)?,
            _ => lane::judgement::text(),
        };
        let scratch = folder(self.state, launch);
        let unwritten = |source| OpenError::Scratch {
            folder: scratch.clone(),
            source,
        };
        fs::create_dir_all(&scratch).map_err(unwritten)?;
        Guide::new(Some(scratch.clone()))
            .write(&guide)
            .map_err(unwritten)?;
        if self.endings.asked() {
            return Ok(None);
        }
        let held = opening.hold_notices(&self.runtime, &self.worker, self.folders, D::CLIENT)?;
        let naming = Naming {
            tracker: items::tracker(&opening.folder),
            words: opening.title,
            items: opening.items,
            handed: opening.handed,
            tried: AtomicBool::new(false),
            had: opening.had,
        };
        let title = naming.name();
        // On Windows only `tj handoff`, whose script does it, names a tab.
        let tab_named = title.is_some() && (cfg!(unix) || opening.tab_named);
        let opened = Opened {
            launch,
            naming,
            scratch,
            worker: Arc::clone(&self.worker),
            transfer: opening.transfer,
            held: Mutex::new(held),
            _claim: claim,
            recorded_in: (D::CLIENT == Client::Claude)
                .then(|| {
                    self.folders
                        .claude()
                        .map(|profile| ClaudeProfile::new(profile.to_path_buf()))
                })
                .transpose()?,
            restart: opening.restart,
        };
        let start = Start {
            launch,
            conversation: opening.conversation,
            folder: opening.folder,
            plugins: prepared.replicas,
            always_on,
            listing,
            personal,
            notes,
            setting: opening.setting,
            title,
            tab_named,
            prompt: opening.prompt,
            scratch: opened.scratch.clone(),
        };
        let start = match opening.fork {
            Some(fork) => fork.start(start),
            None => start,
        };
        Ok(Some(Ready {
            opened,
            start,
            worktree: worktree.map(|tree| tree.root().to_path_buf()),
        }))
    }

    /// Hold the plugins of `selection` at their pins where `driver`'s client loads them; `None`
    /// once this process is asked to end.
    fn plugins(
        &self,
        driver: &impl Driver,
        selection: Selection,
    ) -> Result<Option<Prepared>, OpenError> {
        let upstream = Upstream::new(self.api, &selection, &self.endings.shared_flag())?;
        let copies = Copies::new(self.background.connector()?, upstream.archives());
        let pins = Followed::new(upstream.remote(), &self.worker);
        let place = driver.place();
        // Raced against the ending, so a slow download, which may take minutes, stops at once when
        // this process is asked to end, which is no failure.
        let prepared: Option<Result<Prepared, _>> = self.runtime.block_on(async {
            tokio::select! {
                prepared = prepare(
                    selection,
                    &place,
                    Ports {
                        pins: &pins,
                        revisions: &copies,
                        reports: &*self.worker,
                    },
                    Utc::now,
                    env!("CARGO_PKG_VERSION"),
                ) => Some(prepared),
                () = self.endings.flag().until_set() => None,
            }
        });
        // One that finished as this process was asked to end changes nothing either.
        if self.endings.asked() {
            return Ok(None);
        }
        Ok(prepared.transpose()?)
    }

    /// Run `first`, then each launch that takes over from the one before, until a client exits or
    /// this process is asked to end. `link` holds TJ's background runtime meanwhile.
    fn run<D: Driver>(
        &self,
        driver: &mut D,
        first: Ready,
        link: Link,
    ) -> Result<ExitCode, OpenError> {
        let mut ready = first;
        let mut screen = self
            .runtime
            .block_on(driver.start(&ready.start))
            .map_err(|error| RunError::Start(Box::new(error)));
        loop {
            let ran = screen.and_then(|screen| ready.opened.run(self, driver, &screen, &ready));
            match ran {
                Ok(Ran::GaveWay(mut next)) => {
                    screen = Ok(next.take_over(driver));
                    ready = next.ready;
                }
                ended => {
                    self.end_subagents();
                    drop(link);
                    ready.opened.settle_held(&self.runtime, false);
                    if let Err(error) = &ended {
                        ready.lost(self, error);
                    }
                    let Ran::Exited(code) = ended? else {
                        unreachable!("a client that gave way was taken over from");
                    };
                    return Ok(code);
                }
            }
        }
    }
}

/// How a launch's client stopped.
enum Ran {
    /// It exited, or was ended as this process was asked to, with this code.
    Exited(ExitCode),
    /// It was closed for this launch to take over.
    GaveWay(Box<restart::Next>),
}

/// What a resumed Codex session's first prompt holds beside your own words, claimed until TJ
/// records what became of it.
#[derive(Default)]
struct Held {
    notices: Vec<Claim>,
    messages: Vec<Message>,
}

impl Held {
    /// How long TJ waits for another process to unlock the store, for what a client that never
    /// started was to get.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Record what became of each: given to the session when the client `started`, or pending
    /// again. Each is recorded on its own, so one that can't be keeps none of the others claimed,
    /// but once the store stays locked for longer than `patience`, no more are tried. Returns the
    /// failures.
    fn settle(&self, store: &mut Store, started: bool, patience: Duration) -> Vec<Cause> {
        let outcome = || -> Submission<NotStarted> {
            if started {
                Ok(Receipt::Prompted)
            } else {
                Err(Undelivered::Unsubmitted(NotStarted))
            }
        };
        // Once the client has started, its screen is up and it has what was held.
        let limit = if started { Duration::ZERO } else { patience };
        let notices = self.notices.iter().map(Kept::Notice);
        let mut failed = Vec::new();
        for kept in notices.chain(self.messages.iter().map(Kept::Message)) {
            let recorded = lock::outlast(Some(limit), || {
                match kept {
                    Kept::Notice(claim) => store.finish(claim, &outcome())?,
                    Kept::Message(message) => store.finish_message(message, &outcome())?,
                }
                Ok::<_, Cause>(())
            });
            if let Err(error) = recorded {
                let locked = lock::is_held(&*error);
                failed.push(error);
                if locked {
                    break;
                }
            }
        }
        failed
    }
}

/// One thing a first prompt held.
#[derive(Clone, Copy)]
enum Kept<'a> {
    Notice(&'a Claim),
    Message(&'a Message),
}

/// Why a launch ended whose client closed for a restart.
const GAVE_WAY: &str = "restarted";

/// How long a restart waits for a store that another process holds, since giving up leaves its
/// session closed.
const REOPENS: Duration = Duration::from_mins(1);

/// How often a handoff's recipient looks for its conversation's record in the client's history.
const RECORDED_POLL: Duration = Duration::from_millis(500);

/// How far a file's time may lag the clock: Linux stamps files with the kernel's last tick.
const CLOCK_TICK: TimeDelta = TimeDelta::milliseconds(10);

/// Claude's history of a handoff recipient's conversation, before Claude starts.
#[derive(Debug, Clone, Copy)]
enum Before {
    /// When the conversation last changed, or `None` for a new one. Compared only with itself,
    /// since a network file system may stamp files from another clock.
    Read(Option<DateTime<Utc>>),
    /// It couldn't be read, at this time.
    Unreadable(DateTime<Utc>),
}

impl Before {
    /// What `profile` holds of `handle`'s conversation now.
    fn read(profile: &ClaudeProfile, handle: Handle) -> Self {
        match profile.find(handle.native_id()) {
            Ok(found) => Self::Read(found.map(|conversation| conversation.updated_at())),
            // A read that keeps failing is reported once Claude runs.
            Err(_) => Self::Unreadable(Utc::now() - CLOCK_TICK),
        }
    }
}

/// How many of those looks in a row may fail before the recipient takes the item without them.
/// Claude can remove a file as TJ reads it, so one failure means nothing.
const UNREADABLE_POLLS: u32 = 20;

/// A launch from the moment it has a scratch folder, which it removes however it ends.
struct Opened {
    launch: TypedUuid<Launch>,
    naming: Naming,
    scratch: PathBuf,
    worker: Arc<Worker>,
    /// The handoff whose item becomes the conversation's once the conversation is known.
    transfer: Option<TypedUuid<Transfer>>,
    /// The review notices and messages claimed for a resumed Codex session's first prompt, until
    /// what became of them is recorded.
    held: Mutex<Held>,
    /// The hold on the transfer this launch is the recipient of, for as long as it runs.
    _claim: Option<RecipientClaim>,
    /// The Claude profile that says when a Claude session is working, and that a Claude
    /// recipient's conversation must be recorded in before it takes the item; `None` for a client
    /// TJ reads no history for.
    recorded_in: Option<ClaudeProfile>,
    /// The restart this launch carries out, which is done once its client has started.
    restart: Option<TypedUuid<Restart>>,
}

/// What a session is told when the computer slept through its turn.
const SLEPT: &str = "The computer went to sleep while you were working, and your last turn ended in an error before it finished. Go on from where it stopped.";

impl Opened {
    /// The hold on sleep while a turn or a subagent runs.
    const AWAKE: awake::System = awake::System {
        reason: "a TJ session is working",
    };

    /// Run `screen`, which opens what `ready` holds, until its client exits, this process is asked
    /// to end or it gives way to a restart, then end what it started.
    fn run<D: Driver>(
        &self,
        tab: &Tab<'_>,
        driver: &mut D,
        screen: &Screen,
        ready: &Ready,
    ) -> Result<Ran, RunError> {
        let ran = self.recorded(tab, driver, screen, ready, None, |driver| {
            let ran = self.foreground(tab, driver, screen, &ready.start)?;
            let reason = match ran {
                Ran::Exited(_) => "closed",
                Ran::GaveWay(_) => GAVE_WAY,
            };
            Ok((ran, reason))
        });
        ran.map(|(ran, _)| ran)
    }

    /// Record the launch of `screen` for what `ready` holds, as a subagent's of the conversation
    /// `parent` where it has one, have `client` run it and say why it ended, and record that.
    /// Returns what `client` did, and the conversation it opened.
    fn recorded<D: Driver, T>(
        &self,
        tab: &Tab<'_>,
        driver: &mut D,
        screen: &Screen,
        ready: &Ready,
        parent: Option<Handle>,
        client: impl FnOnce(&mut D) -> Result<(T, &'static str), RunError>,
    ) -> Result<(T, Option<Handle>), RunError> {
        let runtime = &tab.runtime;
        let placement = Placement {
            client: D::CLIENT,
            cwd: ready.start.folder.clone(),
            worktree: ready.worktree.clone(),
            terminal: None,
            title: self.naming.words.clone(),
            item: None,
            parent,
            copy_of: match ready.start.conversation {
                Conversation::Fork(original) => Some(original),
                Conversation::New | Conversation::Resume(_) => None,
            },
        };
        let record = Launch::start(self.launch, placement, tab.wrapper, Utc::now());
        let mut conversation = screen.conversation;
        let patience = |restarts: bool| Some(if restarts { REOPENS } else { Duration::ZERO });
        lock::outlast(patience(self.restart.is_some()), || {
            let record = record.clone();
            settled(
                runtime.block_on(
                    self.worker.run(move |store| {
                        store.open_launch(record, conversation, &Table, Utc::now())
                    }),
                ),
            )
        })
        .map_err(RunError::Record)?;
        let ran = client(driver);
        if conversation.is_none() && ran.is_ok() {
            conversation = self.bind(runtime, driver);
        }
        let reason = ran.as_ref().map_or("not-started", |(_, reason)| *reason);
        let restarts = reason == GAVE_WAY;
        let reason =
            EndReason::parse(reason).expect("each reason is lowercase words joined by hyphens");
        let launch = self.launch;
        let ended = lock::outlast(patience(restarts), || {
            let reason = reason.clone();
            settled(
                runtime.block_on(
                    self.worker
                        .run(move |store| store.end_launch(launch, &reason, Utc::now())),
                ),
            )
        });
        if let Err(error) = ended {
            report(&format!(
                "recording the launch's end: {}",
                error.display_full()
            ));
        }
        ran.map(|(ran, _)| (ran, conversation))
    }

    /// Bind the launch to the conversation its client opened without naming it first, as a new
    /// Codex thread, once `driver` can tell which, and return it; a launch that can't be bound
    /// records a report, and still ends.
    fn bind<D: Driver>(&self, runtime: &tokio::runtime::Runtime, driver: &mut D) -> Option<Handle> {
        let launch = self.launch;
        let found = runtime.block_on(driver.bind());
        let opened = found.as_ref().ok().copied().flatten();
        let bound = match found {
            Ok(Some(handle)) => {
                let bound = settled(
                    runtime.block_on(
                        self.worker
                            .run(move |store| store.bind_launch(launch, handle, &Table)),
                    ),
                )
                .map(drop);
                if bound.is_ok() {
                    self.accept(runtime, handle);
                }
                bound
            }
            // The client was closed before it opened any conversation.
            Ok(None) => Ok(()),
            Err(error) => Err(error.into()),
        };
        if let Err(error) = bound {
            let error = format!(
                "the launch {launch} couldn't be bound to its {} conversation: {}",
                D::CLIENT.product(),
                error.display_full()
            );
            report(&error);
            let failure = Failure {
                at: Utc::now(),
                session: None,
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: format!("tj {}", D::CLIENT.as_str()),
                output: error,
            };
            if let Err(error) = runtime.block_on(self.worker.record(&failure)) {
                report(&format!("recording the failure: {}", error.display_full()));
            }
        }
        opened
    }

    /// Record what became of the held review notices and messages: given to the session once the
    /// client has started with them, or pending again when it never started.
    fn settle_held(&self, runtime: &tokio::runtime::Runtime, started: bool) {
        let held = mem::take(&mut *self.held.lock().unwrap_or_else(PoisonError::into_inner));
        if held.notices.is_empty() && held.messages.is_empty() {
            return;
        }
        let failed = runtime.block_on(
            self.worker
                .run(move |store| held.settle(store, started, Held::PATIENCE)),
        );
        let what = "recording what became of the held review notices and messages";
        match failed {
            Ok(failed) => {
                for error in failed {
                    report(&format!("{what}: {}", error.display_full()));
                }
            }
            Err(error) => report(&format!("{what}: {}", error.display_full())),
        }
    }

    /// The handoff's recipient, `handle`, takes the item. When it can't, that is reported but
    /// the session goes on, since it is open either way.
    fn accept(&self, runtime: &tokio::runtime::Runtime, handle: Handle) {
        if let Some(id) = self.transfer {
            self.take(runtime, id, handle);
        }
    }

    /// The recipient `handle` takes transfer `id`'s item, and owns the tracker items it names,
    /// reported when it can't.
    fn take(&self, runtime: &tokio::runtime::Runtime, id: TypedUuid<Transfer>, handle: Handle) {
        let items = self.naming.handed.clone();
        let accepted = runtime.block_on(
            self.worker
                .run(move |store| store.accept_transfer(id, handle, &items, Utc::now())),
        );
        self.naming.tried.store(true, Ordering::Release);
        match settled(accepted) {
            Ok(kept) => {
                for item in kept {
                    let item = item.short(self.naming.tracker.as_ref());
                    report(&format!(
                        "another session came to own {item} while this offer waited, so this session doesn't own it"
                    ));
                }
            }
            Err(error) => {
                report(&format!(
                    "the recipient couldn't take transfer {id}: {}",
                    error.display_full()
                ));
            }
        }
    }

    /// Whether Claude has recorded anything of `handle`'s conversation in `profile` since
    /// `before`.
    fn recorded_since(
        profile: &ClaudeProfile,
        handle: Handle,
        before: Before,
    ) -> Result<bool, history::claude::ReadError> {
        let conversation = profile.find(handle.native_id())?;
        Ok(conversation.is_some_and(|conversation| {
            let updated = conversation.updated_at();
            match before {
                Before::Read(earlier) => earlier != Some(updated),
                Before::Unreadable(started) => updated >= started,
            }
        }))
    }

    /// Have the recipient `handle` take transfer `id`'s item once Claude records something of its
    /// conversation in `profile` after `before`: a new one appears, and one it resumes changes.
    /// A Claude that ends first, as when it refuses an argument or the user declines what it
    /// asks, leaves the offer waiting. A history that stays unreadable can't show that, so while
    /// Claude runs on the recipient takes the item, rather than do work nobody sees it owns.
    /// `stopped` is set once Claude has exited.
    fn take_once_recorded(
        &self,
        runtime: &tokio::runtime::Runtime,
        id: TypedUuid<Transfer>,
        handle: Handle,
        profile: &ClaudeProfile,
        before: Before,
        stopped: &AtomicBool,
    ) {
        let mut unreadable = 0;
        loop {
            // Read before the check, so a conversation recorded as the client exits is still
            // taken.
            let last = stopped.load(Ordering::Acquire);
            match Self::recorded_since(profile, handle, before) {
                Ok(true) => return self.take(runtime, id, handle),
                Ok(false) => unreadable = 0,
                Err(error) => {
                    unreadable += 1;
                    if last {
                        report(&format!(
                            "TJ can't tell whether the recipient started, so transfer {id} is still offered; check what it did before you retry or cancel it: {}",
                            error.display_full()
                        ));
                    } else if unreadable == UNREADABLE_POLLS {
                        report(&format!(
                            "cannot read Claude's history, so the recipient takes the item without it: {}",
                            error.display_full()
                        ));
                        return self.take(runtime, id, handle);
                    }
                }
            }
            if last {
                return;
            }
            std::thread::sleep(RECORDED_POLL);
        }
    }

    /// Tell the Claude session of process `pid`, started at or after `since`, to go on when the
    /// computer slept through its turn and the turn ended in an error, as Claude ends one it can't
    /// reach its model for. The message goes to the conversation Claude has open now, which its
    /// `tj watch` serves. `stopped` is set once Claude has exited or `tj` is asked to end.
    fn go_on_after_sleep(
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        profile: &ClaudeProfile,
        (pid, since): (u32, DateTime<Utc>),
        stopped: &AtomicBool,
    ) {
        let sleeps = Sleeps::watch();
        let mut turns = Turns::default();
        let mut reported = false;
        loop {
            std::thread::sleep(awake::LOOK);
            if stopped.load(Ordering::Acquire) {
                return;
            }
            let activity = profile.activity(pid, since);
            let working = activity.map(|activity| activity.working);
            let due = turns.look(Instant::now(), sleeps.slept(), working);
            let Some(activity) = activity.filter(|_| due) else {
                continue;
            };
            let told = || -> Result<bool, Cause> {
                if !profile.turn_failed(activity.conversation)? {
                    return Ok(false);
                }
                let body = Body::new(SLEPT.to_owned())?;
                let open = Handle::new(Client::Claude, activity.conversation);
                let message = Message::new(TypedUuid::new_v4(), open, body);
                runtime.block_on(worker.send(&message))?;
                Ok(true)
            };
            match told() {
                Ok(told) => turns.settled(told),
                Err(error) => {
                    turns.postpone(Instant::now());
                    // Once, since it lands on Claude's screen.
                    if !reported {
                        reported = true;
                        report(&format!(
                            "telling the session that the computer slept: {}",
                            error.display_full()
                        ));
                    }
                }
            }
        }
    }

    /// The folder of the tmux servers its agent starts, named for `conversation`, so recovering
    /// that finds one its agent left running.
    #[cfg(unix)]
    fn servers(
        &self,
        tab: &Tab<'_>,
        conversation: Option<Handle>,
    ) -> Result<ServerFolder, ServerFolderError> {
        let id = conversation.map_or(*self.launch.as_untyped_uuid(), Handle::native_id);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        ServerFolder::create(id, runtime.as_deref(), tab.state)
    }

    /// Run `screen` for `start`, in the foreground in a process group of its own, until it exits,
    /// this process is asked to end, or a restart it is due is ready to take over; then end
    /// everything it started.
    /// Once the client has started, a handoff's recipient whose conversation is already known
    /// takes the item.
    fn foreground<D: Driver>(
        &self,
        tab: &Tab<'_>,
        driver: &mut D,
        screen: &Screen,
        start: &Start,
    ) -> Result<Ran, RunError> {
        let (runtime, endings) = (&tab.runtime, &tab.endings);
        let conversation = screen.conversation;
        let mut command = screen.command(start);
        #[cfg(unix)]
        let servers = self.servers(tab, conversation)?;
        #[cfg(unix)]
        command.env(ServerFolder::VARIABLE, servers.path());
        if let Some(conversation) = conversation {
            endings.runs(conversation);
        }
        // Asked first, since a terminal can be slow to answer.
        let terminal = terminal::renames(|name| std::env::var_os(name), &Ancestor::all());
        // The last moment an ending stops the client before it starts; held notices then stay
        // pending, which `run` records.
        if endings.asked() {
            return Ok(Ran::Exited(ExitCode::from(ENDED)));
        }
        let recipient = self.transfer.zip(conversation);
        let taking = recipient.zip(self.recorded_in.as_ref());
        let taking = taking
            .map(|((id, handle), profile)| (id, handle, profile, Before::read(profile, handle)));
        // The tab `tj handoff` opened has its name already.
        #[cfg(unix)]
        if self.transfer.is_none() {
            self.naming.announce();
        }
        let since = Utc::now();
        let mut child = Child::start(command, Seat::Terminal)?;
        self.settle_held(runtime, true);
        if let Some(restart) = self.restart {
            tab.end_restart(restart, restarts::State::Done);
        }
        if let (Some((id, handle)), None) = (recipient, &taking) {
            self.take(runtime, id, handle);
        }
        tab.record_group(&child);
        let group = child.group();
        let stopped = AtomicBool::new(false);
        let (waited, (closed, ended), renamed) = std::thread::scope(|scope| {
            if let Some((id, handle, profile, before)) = taking {
                let stopped = &stopped;
                scope.spawn(move || {
                    self.take_once_recorded(runtime, id, handle, profile, before, stopped);
                });
            }
            let (running, ended) = mpsc::channel();
            let named = terminal.as_deref().map(|terminal| {
                let (naming, worker, stop) = (&self.naming, &self.worker, &stopped);
                let recipient = self.transfer.is_some();
                scope.spawn(move || {
                    naming.keep(
                        terminal,
                        runtime,
                        worker,
                        conversation,
                        recipient,
                        &ended,
                        stop,
                    )
                })
            });
            if let Some(profile) = &self.recorded_in {
                let (worker, stopped) = (&self.worker, &stopped);
                let pid = group.leader();
                scope.spawn(move || {
                    let working = || profile.activity(pid, since).map(|now| now.working);
                    awake::while_working(&Self::AWAKE, working, stopped);
                });
                scope.spawn(move || {
                    let process = (pid, since);
                    Self::go_on_after_sleep(runtime, worker, profile, process, stopped);
                });
            }
            let client = Running {
                launch: self.launch,
                folder: &start.folder,
                process: group.leader(),
                since,
            };
            #[cfg(unix)]
            let (with_servers, no_client) = mpsc::channel();
            #[cfg(unix)]
            scope.spawn({
                let servers = &servers;
                move || servers.keep(&no_client)
            });
            let waited = tab.wait(driver, &mut child, client, self, start, conversation);
            stopped.store(true, Ordering::Release);
            drop(running);
            #[cfg(unix)]
            drop(with_servers);
            // At once, since a client that gives way may begin another turn. The threads take up
            // to half a second to stop.
            let closed = ending::close(child);
            let renamed = named.and_then(|named| named.join().ok().flatten());
            (waited, closed, renamed)
        });
        if let Err(error) = ended {
            report(&format!(
                "ending what the client started: {}",
                error.display_full()
            ));
        }
        #[cfg(unix)]
        if let Err(error) = servers.remove_unused() {
            report(&format!(
                "removing the folder of the session's tmux: {}",
                error.display_full()
            ));
        }
        tab.forget_group(group);
        if let (Some(terminal), Some(renamed)) = (terminal, renamed) {
            self.naming
                .restore(&*terminal, runtime, &self.worker, conversation, renamed);
        }
        let mut ran = waited?;
        if let Ran::GaveWay(next) = &mut ran {
            next.closed = closed;
        }
        Ok(ran)
    }
}

impl Drop for Opened {
    /// The launch's files go once it has ended.
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.scratch)
            && error.kind() != io::ErrorKind::NotFound
        {
            report(&format!(
                "cannot remove the launch's folder {}: {}",
                self.scratch.display(),
                error.display_full()
            ));
        }
    }
}

impl Screen {
    /// The command that runs it for `start`.
    fn command(&self, start: &Start) -> Command {
        let mut command = Command::new(&self.program);
        command.on_own_profiles();
        command.args(&self.arguments).current_dir(&start.folder);
        // No parent session's markers: the client marks its own session. Nor Git's location
        // variables, which a hook or alias that started `tj` exports: the client's own Git
        // commands would act on that repository, not the folder's.
        // Nor the terminal's address, by which it could close another session's tab.
        for name in Caller::MARKERS
            .into_iter()
            .chain(LOCATION_VARIABLES)
            .chain(terminal::ADDRESS)
        {
            command.env_remove(name);
        }
        command.envs(self.environment.iter().map(|(name, value)| (name, value)));
        command
    }
}

/// The client never started, so a held notice didn't reach it.
#[derive(Debug, Error)]
#[error("the client never started")]
struct NotStarted;

/// The value of work run on the store's worker, or why the work or the worker failed.
fn settled<T, E, W>(worked: Result<Result<T, E>, W>) -> Result<T, Cause>
where
    E: StdError + Send + Sync + 'static,
    W: StdError + Send + Sync + 'static,
{
    worked?.map_err(Into::into)
}

/// Tell the developer about a failure that doesn't change how the session ended.
fn report(failure: &str) {
    // A failed write is ignored, because nothing is left to report it to.
    let _ = writeln!(io::stderr().lock(), "tj: {failure}");
}

/// The exit code `tj` passes on for a client that exited with `status`: its own, or 128 plus the
/// signal that ended it.
fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return u8::try_from(signal)
            .ok()
            .and_then(|signal| 128_u8.checked_add(signal))
            .map_or(ExitCode::FAILURE, ExitCode::from);
    }
    status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

/// A recipient's hold on a transfer while its session opens: one recipient at a time, and no
/// cancel meanwhile. The system's file lock is released when the recipient's `tj` ends, however
/// it ends.
pub struct RecipientClaim {
    /// The locked file, held to keep the lock.
    _lock: File,
    /// Where the holder records itself, a file of its own since a lock keeps other processes
    /// from reading the locked file on Windows.
    record: PathBuf,
}

/// What the launch holding a claim records of itself, for the session that runs under it to
/// find, as one line in the claim's record file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Holder {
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
    fn new(launch: TypedUuid<Launch>, since: i64, folder: PathBuf) -> Self {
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

    /// Whether `thread` is the first conversation the launch started: no subagent, later copy or
    /// `/new` thread of it is.
    pub fn started(&self, thread: Uuid) -> Result<bool, FirstThreadError> {
        let program = Program::find()?;
        let mut server = Server::start(program.command(), env!("CARGO_PKG_VERSION"))
            .map_err(FirstThreadError::Server)?;
        let first = binding::first(&mut server, &self.folder, self.since, self.launch)
            .map_err(FirstThreadError::Threads)?;
        server.close();
        Ok(first == Some(thread))
    }
}

impl fmt::Display for Holder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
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
    pub fn take(state: &Path, id: TypedUuid<Transfer>) -> Result<Option<Self>, ClaimError> {
        let folder = state.join("transfers");
        folder
            .create_private()
            .map_err(|source| ClaimError::Create {
                path: folder.clone(),
                source,
            })?;
        let path = folder.join(format!("{id}.lock"));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|source| ClaimError::Open {
                path: path.clone(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => {
                let record = folder.join(format!("{id}.holder"));
                // What an earlier holder recorded isn't this one's.
                match fs::remove_file(&record) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(source) => {
                        return Err(ClaimError::Clear {
                            path: record,
                            source,
                        });
                    }
                }
                Ok(Some(Self {
                    _lock: file,
                    record,
                }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(source)) => Err(ClaimError::Lock { path, source }),
        }
    }

    /// Record who holds the claim, for the session that runs under this process to find.
    fn record(&self, holder: &Holder) -> Result<(), ClaimError> {
        fs::write(&self.record, holder.to_string()).map_err(|source| ClaimError::Record {
            path: self.record.clone(),
            source,
        })
    }

    /// The launch holding transfer `id`'s claim in the state folder `state`, when this process
    /// runs under it and its lock is still held. A record whose launch was killed without
    /// clearing it holds nothing: the system released the lock.
    pub fn holder(state: &Path, id: TypedUuid<Transfer>) -> Option<Holder> {
        let folder = state.join("transfers");
        let holder = Holder::parse(&fs::read_to_string(folder.join(format!("{id}.holder"))).ok()?)?;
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
        let _ = fs::remove_file(&self.record);
    }
}

/// Whether this process runs under the process `pid`, as a Codex session's `tj mcp` runs under
/// the `tj` that launched Codex.
fn runs_under(pid: u32) -> bool {
    Ancestor::all().iter().any(|ancestor| ancestor.pid == pid)
}

/// Whether something has a recorded session open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Its `tj` runs, or it runs this command.
    Running,
    /// Its client has it open with no `tj`.
    Outside,
    /// Nothing has it open.
    Closed,
    /// TJ can't tell: its process can't be read, or it is a Codex session no `tj` is recorded for
    /// and a Codex runs that ran when TJ recorded it, or that was opened with `codex resume` and
    /// no session ID.
    Unknown,
}

impl Presence {
    /// How TJ writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Outside => "outside TJ",
            Self::Closed => "closed",
            Self::Unknown => "unknown",
        }
    }
}

/// What the clients have open at one moment, read once for all the sessions a command shows.
pub struct Snapshot {
    /// The session that runs this command.
    caller: Option<Handle>,
    /// The conversations Claude has open, by its own record, each with whether its process could
    /// be read. `None` when the record couldn't be.
    claude: Option<HashMap<Uuid, bool>>,
    /// The Codex screens, `None` when the process table couldn't be read.
    codex: Option<CodexScreens>,
}

impl Snapshot {
    /// Read what runs now. What can't be read leaves the sessions it would tell of unknown.
    pub fn read(folders: &Folders, caller: Option<Handle>) -> Self {
        Self {
            caller,
            claude: folders
                .claude()
                .ok()
                .and_then(|profile| ClaudeProfile::new(profile.to_path_buf()).open(&Table).ok()),
            codex: Table.codex_screens().ok(),
        }
    }

    /// Whether something has `session` open.
    pub fn of(&self, session: &Session) -> Presence {
        self.with(session, &Table)
    }

    fn with(&self, session: &Session, processes: &impl Processes) -> Presence {
        if self.caller == Some(session.id()) {
            return Presence::Running;
        }
        let active = *session.state() == Recorded::Active;
        let wrapper = session.wrapper().filter(|_| active);
        let ran = wrapper.map(|wrapper| wrapper.is_running(processes));
        if let Some(Ok(true)) = ran {
            return Presence::Running;
        }
        let id = session.id().native_id();
        let open = match session.id().client() {
            Client::Claude => match &self.claude {
                Some(open) => open.get(&id).map(|read| {
                    if *read {
                        Presence::Outside
                    } else {
                        Presence::Unknown
                    }
                }),
                None => Some(Presence::Unknown),
            },
            Client::Codex => match &self.codex {
                Some(screens) if screens.name(id) => Some(Presence::Outside),
                // A new Codex session is bound to its `tj` only once its screen exits.
                Some(screens)
                    if active && wrapper.is_none() && screens.may_show(session.started_at()) =>
                {
                    Some(Presence::Unknown)
                }
                Some(_) => None,
                None => Some(Presence::Unknown),
            },
        };
        open.unwrap_or(match ran {
            Some(Err(_)) => Presence::Unknown,
            _ => Presence::Closed,
        })
    }

    /// Whether `launch`, whose conversation isn't known yet, still runs.
    pub fn of_launch(launch: &Launch) -> Presence {
        Self::of_wrapper(launch.wrapper(), &Table)
    }

    fn of_wrapper(wrapper: Wrapper, processes: &impl Processes) -> Presence {
        match wrapper.is_running(processes) {
            Ok(true) => Presence::Running,
            Ok(false) => Presence::Closed,
            Err(ProcessTableError(_)) => Presence::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use diesel::{Connection as _, connection::SimpleConnection as _};
    use tempfile::TempDir;

    use crate::domain::item::{Created, Title as ItemTitle, assignment::Assignment};

    use super::*;

    #[test]
    fn a_rename_that_was_cut_short_is_still_known_for_tj_s_own() {
        let item = Reference::parse("https://github.com/paper/widget/issues/620", None).unwrap();
        let items = Items::new([&item], None);
        let called = |name: &str, given| Called {
            name: name.to_owned(),
            given,
            window: None,
        };
        let name = items.name("Fix it", &items, &Items::default());

        // Whether or not the terminal took the name before the command was stopped.
        for now in [called(&name, true), called("Fix it", false)] {
            let mut renamed = Renamed::giving(
                &name,
                &called("Fix it", false),
                &items,
                &Items::default(),
                None,
            );
            renamed.see(&now, &items, &Items::default());
            assert_eq!(renamed.before, None);
        }
        let mut renamed = Renamed::giving(
            &name,
            &called("Fix it", false),
            &items,
            &Items::default(),
            None,
        );
        renamed.see(&called("Release", true), &items, &Items::default());
        assert_eq!(renamed.before.as_deref(), Some("Release"));
    }

    #[test]
    fn a_name_that_only_lost_this_session_s_item_is_one_someone_gave() {
        let [own, other] = [620, 7].map(|number| {
            let item = format!("https://github.com/paper/widget/issues/{number}");
            Items::new([&Reference::parse(&item, None).unwrap()], None)
        });
        let called = |name: String, given| Called {
            name,
            given,
            window: None,
        };
        let name = own.name("Fix it", &own, &other);
        for (now, before) in [
            // Another session's `tj` adds its item, and leaves this one's.
            (other.name(&name, &other, &own), None),
            ("Fix it".to_owned(), Some("Fix it")),
        ] {
            let first = called("Parser".to_owned(), false);
            let mut renamed = Renamed::giving(&name, &first, &own, &other, None);
            renamed.see(&called(now, true), &own, &other);
            assert_eq!(renamed.before.as_deref(), before);
        }
    }

    /// A message claimed for a session, in the store of `state`.
    fn claimed(state: &Path) -> (Store, Handle, Held) {
        let mut store = Store::open(state).unwrap();
        let session = Handle::parse("codex:019a0000-0000-7000-8000-0000000000c1").unwrap();
        store
            .register_discovered(session, state, Utc::now())
            .unwrap();
        let item = "https://github.com/paper/widget/issues/8";
        let assignment = Assignment::filed(
            TypedUuid::new_v4(),
            &Created::new(Reference::parse(item, None).unwrap(), None),
            &ItemTitle::parse("Review never settles").unwrap(),
            session,
            None,
            Utc::now(),
        );
        store.assign(&assignment, Utc::now()).unwrap();
        let message = assignment.message().unwrap().clone();
        assert!(store.claim_message(&message).unwrap());
        let held = Held {
            notices: Vec::new(),
            messages: vec![message],
        };
        (store, session, held)
    }

    /// Another process's lock on the store of `state`, until it is dropped.
    fn lock(state: &Path) -> diesel::SqliteConnection {
        let file = Store::file_in(state).unwrap();
        let mut other = diesel::SqliteConnection::establish(file.to_str().unwrap()).unwrap();
        other.batch_execute("BEGIN EXCLUSIVE").unwrap();
        other
    }

    #[test]
    fn what_a_client_that_never_started_was_to_get_waits_again_after_a_long_lock() {
        let state = tempfile::tempdir().unwrap();
        let (mut store, session, held) = claimed(state.path());
        let other = lock(state.path());
        // Longer than a statement waits.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(12));
            drop(other);
        });

        let failed = held.settle(&mut store, false, Held::PATIENCE);

        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(store.pending_messages(session).unwrap().len(), 1);
    }

    #[test]
    fn a_lock_that_never_ends_doesn_t_keep_a_launch_that_failed_from_ending() {
        let state = tempfile::tempdir().unwrap();
        let (mut store, _, mut held) = claimed(state.path());
        // More to record, which isn't tried once the first has met the lock.
        held.messages.push(held.messages[0].clone());
        let _other = lock(state.path());

        let failed = held.settle(&mut store, false, Duration::from_secs(1));

        assert_eq!(failed.len(), 1);
    }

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

    /// A process table that can't read any process, as Windows can't one of another account.
    struct Unreadable;

    impl Processes for Unreadable {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Err(ProcessTableError("access is denied".into()))
        }
    }

    /// A process table that holds nothing.
    struct Empty;

    impl Processes for Empty {
        fn started_at(&self, _: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
            Ok(None)
        }
    }

    fn nothing_open() -> Snapshot {
        Snapshot {
            caller: None,
            claude: Some(HashMap::new()),
            codex: Some(CodexScreens::default()),
        }
    }

    /// The Claude session a launch under this process's ID opened in `folder`.
    fn opened(folder: &Path) -> Session {
        let handle = Handle::parse("claude:019a0000-0000-7000-8000-0000000000a1").unwrap();
        let wrapper = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        let placement = Placement {
            client: Client::Claude,
            cwd: folder.to_path_buf(),
            worktree: None,
            terminal: None,
            title: None,
            item: None,
            parent: None,
            copy_of: None,
        };
        let launch = Launch::start(TypedUuid::new_v4(), placement, wrapper, Utc::now());
        let mut store = Store::open(folder).unwrap();
        store
            .open_launch(launch, Some(handle), &Table, Utc::now())
            .unwrap();
        store.session(handle).unwrap().unwrap()
    }

    #[test]
    fn a_session_whose_process_cannot_be_read_is_unknown_and_stops_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let session = opened(folder.path());
        let snapshot = nothing_open();

        assert_eq!(snapshot.with(&session, &Unreadable), Presence::Unknown);
        let wrapper = session.wrapper().unwrap();
        assert_eq!(
            Snapshot::of_wrapper(wrapper, &Unreadable),
            Presence::Unknown
        );
        assert_eq!(snapshot.with(&session, &Table), Presence::Running);
    }

    #[test]
    fn a_session_claude_has_open_without_tj_is_open_outside_it() {
        let folder = tempfile::tempdir().unwrap();
        let session = opened(folder.path());
        let id = session.id().native_id();
        let claude = |read| Snapshot {
            claude: Some(HashMap::from([(id, read)])),
            ..nothing_open()
        };

        assert_eq!(claude(true).with(&session, &Empty), Presence::Outside);
        assert_eq!(claude(false).with(&session, &Empty), Presence::Unknown);
        assert_eq!(nothing_open().with(&session, &Empty), Presence::Closed);
        let unread = Snapshot {
            claude: None,
            ..nothing_open()
        };
        assert_eq!(unread.with(&session, &Empty), Presence::Unknown);
        let its_own = Snapshot {
            caller: Some(session.id()),
            ..nothing_open()
        };
        assert_eq!(its_own.with(&session, &Empty), Presence::Running);
    }
}
