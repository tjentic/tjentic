//! Opening a client's own screen, the session service every launcher runs: `tj claude`,
//! `tj codex`, `tj recover <id>` and a handoff's recipient, through the same [`Driver`] port.

#[cfg(unix)]
use std::io::IsTerminal as _;
use std::{
    fs,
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

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, TimeDelta, Utc};
use newtype_uuid::{GenericUuid as _, TypedUuid};
use tj::{
    awake::{self, Sleeps, turns::Turns},
    domain::{
        client::Client,
        delivery::{Failure as Undelivered, Receipt, Submission},
        item::handoff::{State, TabTitle, Transfer},
        lane,
        message::{Body, Message, ports::Messages as _},
        owner::Owner,
        plugin::{
            Selection,
            service::{Ports, Prepared, prepare},
        },
        report::{Failure, ports::Reports as _},
        session::{
            Caller, Conversation, EndReason, Handle, Launch, Placement, Screen, Start, Title,
            Wrapper, ports::Driver,
        },
        standards::Skills,
        tab::{self, Items},
        tracker::{self, Reference},
    },
    history::{self, claude::Profile as ClaudeProfile},
    ipc::{
        link::{Copies, Link},
        runtime::{Runtime, tokio},
    },
    notes,
    plugins::{marketplace::remote::Followed, revisions::Tree, upstream::Upstream},
    processes::{
        Ancestor, Table,
        child::{Child, Seat},
        ending,
        signals::{AtomicBoolExt as _, Endings},
    },
    project::{items, pinned::print_notes, selection::Checkout},
    sqlite::{
        Store, lock,
        waits::{Claim, Claimed},
        worker::Worker,
    },
    terminal::{self, Called, Renames},
    update::gate,
    worktree::{LOCATION_VARIABLES, Worktree},
};

use super::handoff::{Holder, RecipientClaim};
use super::{Invocation, arguments::GitHubApi};

/// The exit code of a session TJ was asked to end: the client was ended with `SIGTERM`, so
/// 128 plus its number, as a shell gives it.
const ENDED: u8 = 128 + 15;

/// `tj claude`'s and `tj codex`'s arguments.
#[derive(clap::Args)]
pub(super) struct Arguments {
    #[command(flatten)]
    pub(super) api: GitHubApi,
    /// Open as the recipient of this transfer, as the tab `tj handoff` opens does.
    #[arg(long, hide = true, value_name = "TRANSFER_ID")]
    handoff: Option<uuid::Uuid>,
}

impl Arguments {
    /// What these arguments open: a new conversation in the current folder, or a handoff's.
    pub(super) fn opening(&self, invocation: &Invocation) -> Result<Opening> {
        match self.handoff {
            Some(id) => Opening::handoff(invocation, TypedUuid::from_untyped_uuid(id)),
            None => Opening::new(invocation),
        }
    }
}

/// What a launch opens: which conversation, in which folder, and how the tab is named.
pub(super) struct Opening {
    /// The conversation.
    pub(super) conversation: Conversation,
    /// The folder the client starts in.
    pub(super) folder: PathBuf,
    /// What the tab says the work is, if TJ names it.
    pub(super) title: Option<Title>,
    /// The tracker items the conversation works on, which start the tab's name.
    pub(super) items: Vec<Reference>,
    /// Every tracker item the conversation has had, which a name it has may start with.
    pub(super) had: Vec<Reference>,
    /// The saved conversation `tj recover` found.
    pub(super) saved: Option<history::Conversation>,
    /// The model family and effort of the lane a handoff chose; `None` keeps the client's own.
    pub(super) setting: Option<lane::Setting>,
    /// The first prompt, as a handoff's assignment.
    pub(super) prompt: Option<String>,
    /// The handoff this launch is the recipient of, which fills in the rest from the store.
    pub(super) transfer: Option<TypedUuid<Transfer>>,
}

impl Opening {
    /// A new conversation in the current folder.
    pub(super) fn new(invocation: &Invocation) -> Result<Self> {
        Ok(Self {
            conversation: Conversation::New,
            folder: invocation.directory()?.to_path_buf(),
            title: None,
            items: Vec::new(),
            had: Vec::new(),
            saved: None,
            setting: None,
            prompt: None,
            transfer: None,
        })
    }

    /// The recipient of the transfer `id`, opened in the item's worktree on the lane's model
    /// and effort with the assignment, once [`Self::resolve`] reads the offer from the store.
    pub(super) fn handoff(invocation: &Invocation, id: TypedUuid<Transfer>) -> Result<Self> {
        Ok(Self {
            transfer: Some(id),
            ..Self::new(invocation)?
        })
    }

    /// Claim the review notices and messages waiting for the Codex thread this opening resumes in
    /// `client`, and add them to its first prompt. TJ can't yet wake a Codex thread, so what is
    /// for a Codex session waits until it is next opened through TJ. Claude's sessions receive
    /// theirs through `tj watch`.
    fn hold_notices(
        &mut self,
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        invocation: &Invocation,
        client: Client,
    ) -> Result<Held> {
        let (Client::Codex, Conversation::Resume(handle)) = (client, self.conversation) else {
            return Ok(Held::default());
        };
        let owner = Owner::new(
            Client::Codex,
            invocation.folders.codex()?.to_path_buf(),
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
        client: Client,
    ) -> Result<Self> {
        let Some(id) = self.transfer else {
            return self.recorded(runtime, worker);
        };
        let handoff = runtime
            .block_on(worker.run(move |store| store.handoff(id)))??
            .with_context(|| format!("no transfer {id}"))?;
        if handoff.transfer.state() != State::Offered {
            bail!(
                "transfer {id} is {}, not waiting for a recipient",
                handoff.transfer.state()
            );
        }
        if handoff.item.client() != client {
            bail!(
                "transfer {id} is for a {} session",
                handoff.item.client().product()
            );
        }
        // A task's text that mentions an item is no item's name.
        let items = items::named(handoff.item.name(), handoff.item.worktree());
        let items = items.unwrap_or_default();
        Ok(Self {
            conversation: handoff
                .transfer
                .requested()
                .map_or(Conversation::New, Conversation::Resume),
            folder: handoff
                .directory
                .unwrap_or_else(|| handoff.item.worktree().to_path_buf()),
            title: handoff.item.title().map(TabTitle::to_session_title),
            items: items.clone(),
            had: items,
            saved: None,
            setting: handoff.decision.map(|decision| decision.setting),
            prompt: handoff.prompt,
            transfer: Some(id),
        })
    }

    /// This opening of a saved conversation with the items its session owns, and named when TJ
    /// named it before or it has any: by the name it was given, or else the title TJ recorded, or
    /// else the start of what its client calls it.
    fn recorded(mut self, runtime: &tokio::runtime::Runtime, worker: &Worker) -> Result<Self> {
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
    /// Every item its conversation has had.
    had: Vec<Reference>,
    /// The project's tracker, whose items need no repository in the name.
    tracker: Option<tracker::Selection>,
}

/// What a tab that TJ named is called without TJ, and what it was last seen called.
struct Renamed {
    before: Called,
    last: String,
}

impl Renamed {
    /// The tab is `called` this now. A name that anyone else gave it since is its own, but for
    /// `known`, the items this session put there.
    fn see(&mut self, called: &Called, known: &Items) {
        if called.name == self.last {
            return;
        }
        let name = Items::default().name(&called.name, known);
        self.before = Called {
            given: called.given && !name.is_empty(),
            name,
            window: None,
        };
        self.last.clone_from(&called.name);
    }

    /// Call the tab in `terminal` what it is without this session, whose items are `known`.
    fn restore(mut self, terminal: &dyn Renames, known: &Items) {
        // The client has ended, so nothing stops these but their own time limit.
        let running = AtomicBool::new(false);
        if let Some(called) = terminal::called(terminal, &running) {
            self.see(&called, known);
            let name = self.before.given.then_some(self.before.name.as_str());
            if name != Some(called.name.as_str()) {
                terminal::rename(terminal, name, &running);
            }
        }
    }
}

impl Naming {
    /// The tab's name as the launch opens, when TJ gives it one.
    fn name(&self) -> Option<Title> {
        let words = self.words.as_ref().map_or("", Title::as_str);
        let had = Items::new(&self.had, self.tracker.as_ref());
        let items = Items::new(&self.items, self.tracker.as_ref());
        Title::parse(&items.name(words, &had)).ok()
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
    /// which `recipient` says this is, owns any, those it was handed. A tab `tj handoff` didn't
    /// open is first given the launch's own name, and what it is without this session is
    /// returned with the items to take out of it, for [`Renamed::restore`].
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
        let mut renamed: Option<Renamed> = None;
        if !recipient
            && let Some(name) = self.name()
            && let Some(before) = terminal::called(terminal, stopped)
            && terminal::rename(terminal, Some(name.as_str()), stopped)
        {
            let last = name.as_str().to_owned();
            renamed = Some(Renamed { before, last });
        }
        let mut taken = !recipient;
        loop {
            // A store that can't be read now leaves the items as they were.
            if let Some(handle) = conversation
                && let Ok(Ok(Some(session))) =
                    runtime.block_on(worker.run(move |store| store.session(handle)))
            {
                taken |= session.owned().next().is_some();
                if taken {
                    items = session.owned().cloned().collect();
                }
            }
            known.extend(items.iter().cloned());
            if !known.is_empty() {
                let has = Items::new(&items, self.tracker.as_ref());
                let known_now = Items::new(&known, self.tracker.as_ref());
                if self.look(terminal, &has, &known_now, &mut renamed, stopped) {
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
    /// `known`, and return whether the name is now right.
    fn look(
        &self,
        terminal: &dyn Renames,
        items: &Items,
        known: &Items,
        renamed: &mut Option<Renamed>,
        stopped: &AtomicBool,
    ) -> bool {
        let Some(called) = terminal::called(terminal, stopped) else {
            return false;
        };
        if let Some(renamed) = renamed {
            renamed.see(&called, known);
        }
        let given = renamed
            .as_ref()
            .map_or(called.given, |renamed| renamed.before.given);
        // A tab that has its name from the client still says what the client does.
        let follows = self.words.is_none() && !given;
        if follows && items.is_empty() {
            let released = renamed.is_none() || terminal::rename(terminal, None, stopped);
            if released {
                *renamed = None;
            }
            return released;
        }
        let from = match &called.window {
            Some(window) if follows => window,
            _ => &called.name,
        };
        let name = items.name(from, known);
        if name == called.name {
            return true;
        }
        let new = Some(name.as_str()).filter(|name| !name.is_empty());
        if !terminal::rename(terminal, new, stopped) {
            return false;
        }
        let before = renamed.take().map_or(called, |renamed| renamed.before);
        *renamed = Some(Renamed { before, last: name });
        true
    }
}

/// Open `opening` in the client of the driver `make` builds on the launch's store and the flag
/// that says this process was asked to end, from the
/// command `command` (`tj <command>`): make sure this build is current, reach the runtime,
/// hold the selected plugins at their pins, record the launch, and run the client's own screen
/// in the foreground until it exits, ending everything it started. Returns the client's exit
/// code, or 128 plus the signal that ended it.
pub(super) fn open<D: Driver>(
    make: impl FnOnce(Arc<Worker>, Arc<AtomicBool>) -> Result<D>,
    opening: Opening,
    command: &str,
    invocation: &Invocation,
    api: &GitHubApi,
) -> Result<ExitCode> {
    let state = invocation.folders.state()?;
    if let ControlFlow::Break(code) = gate::require_current(
        &invocation.caller,
        &invocation.folders,
        command,
        ExitCode::FAILURE,
    ) {
        return Ok(code);
    }
    if !opening.folder.is_dir() {
        bail!(
            "cannot start {} in {}, which is not a folder",
            D::CLIENT.product(),
            opening.folder.display()
        );
    }
    // Taken before anything starts, so a closed tab still ends what this launch started.
    let endings = Endings::take()?;
    let background = Runtime::of(state);
    let runtime = tokio()?;
    // Held while the session runs, so the runtime polls its waits, and sweeps whatever it leaves
    // when this process is killed. It is reached first, so an older build's runtime has retired
    // before the store is opened.
    let link: Link = runtime
        .block_on(background.connector()?.connect(None))
        .context("cannot reach TJ's background runtime")?;
    let worker = Arc::new(Worker::spawn(Store::open(state)?)?);
    // One recipient opens a transfer at a time, and its sender can't cancel it meanwhile.
    let claim = opening
        .transfer
        .map(|id| {
            RecipientClaim::take(state, id)?
                .with_context(|| format!("transfer {id} already has a recipient opening it"))
        })
        .transpose()?;
    let opening = opening.resolve(&runtime, &worker, D::CLIENT)?;
    if !opening.folder.is_dir() {
        bail!(
            "cannot start {} in {}, which is not a folder",
            D::CLIENT.product(),
            opening.folder.display()
        );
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
    let worktree = Worktree::discover_if_in_git(&opening.folder).with_context(|| {
        format!(
            "cannot identify the Git worktree of {}",
            opening.folder.display()
        )
    })?;
    let mut driver = make(Arc::clone(&worker), endings.shared_flag())?;
    let admitted = runtime.block_on(driver.admits(&opening.folder))?;
    // Asked to end while starting: nothing has started that needs ending.
    if endings.asked() {
        return Ok(ExitCode::from(ENDED));
    }
    let selection = match &worktree {
        Some(tree) if admitted => Checkout::new(tree.clone()).selection()?,
        // Outside Git, or where the client won't load the repository's own selection, a session
        // loads no plugin of TJ's selection.
        _ => Selection::default(),
    };
    print_notes(&selection)?;
    let personal = selection
        .personal()
        .map(|(identity, _)| identity.clone())
        .collect();
    let upstream = Upstream::new(api.url(), &selection, &endings.shared_flag())?;
    let copies = Copies::new(background.connector()?, upstream.archives())?;
    let pins = Followed::new(upstream.remote(), &worker);
    // Raced against the ending, so a slow download, which may take minutes, stops at once when
    // this process is asked to end, which is no failure.
    let place = driver.place();
    let prepared: Option<Result<Prepared, _>> = runtime.block_on(async {
        tokio::select! {
            prepared = prepare(
                selection,
                &place,
                Ports {
                    pins: &pins,
                    revisions: &copies,
                    reports: &*worker,
                },
                Utc::now,
                env!("CARGO_PKG_VERSION"),
            ) => Some(prepared),
            () = endings.flag().until_set() => None,
        }
    });
    let Some(prepared) = prepared else {
        return Ok(ExitCode::from(ENDED));
    };
    if endings.asked() {
        return Ok(ExitCode::from(ENDED));
    }
    let prepared = prepared?;
    if let Some(stale) = &prepared.stale {
        writeln!(
            io::stderr().lock(),
            "tj: used the tommystandards marketplace at {}, as last read, because GitHub \
             couldn't be asked: {}",
            stale.commit.as_str(),
            stale.reason
        )?;
    }
    let skills = prepared
        .replicas
        .iter()
        .map(|replica| Tree::new(replica.revision().clone(), replica.folder()).skills())
        .collect::<Result<Vec<_>, _>>()?;
    let listing = skills.iter().map(|skills| skills.listing).sum();
    let always_on = Skills::new(skills.into_iter().flat_map(|skills| skills.always_on));
    let notes = notes::session::brief(
        worktree.as_ref(),
        &opening.folder,
        &invocation.folders,
        admitted,
        &runtime,
        &endings,
    )?;
    let scratch = state.join("launches").join(launch.to_string());
    fs::create_dir_all(&scratch).with_context(|| format!("cannot create {}", scratch.display()))?;
    if endings.asked() {
        return Ok(ExitCode::from(ENDED));
    }
    let mut opening = opening;
    let held = opening.hold_notices(&runtime, &worker, invocation, D::CLIENT)?;
    let naming = Naming {
        tracker: items::tracker(&opening.folder),
        words: opening.title,
        items: opening.items,
        had: opening.had,
    };
    let title = naming.name();
    let opened = Opened {
        launch,
        naming,
        scratch,
        worker,
        transfer: opening.transfer,
        held: Mutex::new(held),
        _claim: claim,
        recorded_in: (D::CLIENT == Client::Claude)
            .then(|| {
                invocation
                    .folders
                    .claude()
                    .map(|profile| ClaudeProfile::new(profile.to_path_buf()))
            })
            .transpose()?,
    };
    let ran = opened.run(
        &runtime,
        &mut driver,
        &Start {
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
            prompt: opening.prompt,
            scratch: opened.scratch.clone(),
        },
        worktree.map(|tree| tree.root().to_path_buf()),
        &endings,
    );
    drop(link);
    opened.settle_held(&runtime, false);
    ran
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
    fn settle(&self, store: &mut Store, started: bool, patience: Duration) -> Vec<anyhow::Error> {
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
                Ok::<_, anyhow::Error>(())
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
}

/// What a session is told when the computer slept through its turn.
const SLEPT: &str = "The computer went to sleep while you were working, and your last turn ended in an error before it finished. Go on from where it stopped.";

impl Opened {
    /// The hold on sleep while a turn or a subagent runs.
    const AWAKE: awake::System = awake::System {
        reason: "a TJ session is working",
    };

    /// Start the screen `driver` gives for `start`, record the launch, run the client until it
    /// exits or this process is asked to end, then end what it started and record the end.
    fn run<D: Driver>(
        &self,
        runtime: &tokio::runtime::Runtime,
        driver: &mut D,
        start: &Start,
        worktree: Option<PathBuf>,
        endings: &Endings,
    ) -> Result<ExitCode> {
        let screen = runtime.block_on(driver.start(start))?;
        let wrapper = Wrapper::running(std::process::id(), &Table)?
            .ok_or_else(|| anyhow!("cannot find tj's own process"))?;
        let placement = Placement {
            client: D::CLIENT,
            cwd: start.folder.clone(),
            worktree,
            terminal: None,
            title: self.naming.words.clone(),
            item: None,
            parent: None,
        };
        let record = Launch::start(self.launch, placement, wrapper, Utc::now());
        let conversation = screen.conversation;
        runtime.block_on(
            self.worker
                .run(move |store| store.open_launch(record, conversation, &Table, Utc::now())),
        )??;
        let unnamed = conversation.is_none();
        let ran = self.foreground(
            runtime,
            &screen,
            &start.folder,
            wrapper,
            endings,
            conversation,
        );
        if unnamed && ran.is_ok() {
            self.bind(runtime, driver);
        }
        let reason = EndReason::parse(match &ran {
            Ok(_) => "closed",
            Err(_) => "not-started",
        })?;
        let launch = self.launch;
        let ended = runtime.block_on(
            self.worker
                .run(move |store| store.end_launch(launch, &reason, Utc::now())),
        );
        if let Err(error) = settled(ended) {
            report(&error.context("recording the launch's end"));
        }
        ran
    }

    /// Bind the launch to the conversation its client opened without naming it first, as a new
    /// Codex thread, once `driver` can tell which; a launch that can't be bound records a
    /// report, and still ends.
    fn bind<D: Driver>(&self, runtime: &tokio::runtime::Runtime, driver: &mut D) {
        let launch = self.launch;
        let bound = match runtime.block_on(driver.bind()) {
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
            Err(error) => Err(anyhow::Error::new(error)),
        };
        if let Err(error) = bound {
            let error = error.context(format!(
                "the launch {launch} couldn't be bound to its {} conversation",
                D::CLIENT.product()
            ));
            report(&error);
            let failure = Failure {
                at: Utc::now(),
                session: None,
                tj_version: env!("CARGO_PKG_VERSION").to_owned(),
                client_version: None,
                command: format!("tj {}", D::CLIENT.as_str()),
                output: format!("{error:#}"),
            };
            if let Err(error) = runtime.block_on(self.worker.record(&failure)) {
                report(&anyhow::Error::new(error).context("recording the failure"));
            }
        }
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
                    report(&error.context(what));
                }
            }
            Err(error) => report(&anyhow::Error::from(error).context(what)),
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
        let items = self.naming.items.clone();
        let accepted = runtime.block_on(
            self.worker
                .run(move |store| store.accept_transfer(id, handle, &items, Utc::now())),
        );
        match settled(accepted) {
            Ok(kept) => {
                for item in kept {
                    let item = item.short(self.naming.tracker.as_ref());
                    report(&anyhow!(
                        "another session came to own {item} while this offer waited, so this session doesn't own it"
                    ));
                }
            }
            Err(error) => {
                report(&error.context(format!("the recipient couldn't take transfer {id}")));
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
                    let error = anyhow::Error::new(error);
                    if last {
                        report(&error.context(format!(
                            "TJ can't tell whether the recipient started, so transfer {id} is still offered; check what it did before you retry or cancel it"
                        )));
                    } else if unreadable == UNREADABLE_POLLS {
                        report(&error.context(
                            "cannot read Claude's history, so the recipient takes the item without it",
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
    /// reach its model for. The message goes to `watched`, the conversation Claude started with:
    /// its `tj watch` serves that one, also after `/clear` opens another. `stopped` is set once
    /// Claude has exited or `tj` is asked to end.
    fn go_on_after_sleep(
        runtime: &tokio::runtime::Runtime,
        worker: &Worker,
        profile: &ClaudeProfile,
        (pid, since): (u32, DateTime<Utc>),
        watched: Handle,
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
            let told = || -> Result<bool> {
                if !profile.turn_failed(activity.conversation)? {
                    return Ok(false);
                }
                let body = Body::new(SLEPT.to_owned())?;
                let message = Message::new(TypedUuid::new_v4(), watched, body);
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
                        report(&error.context("telling the session that the computer slept"));
                    }
                }
            }
        }
    }

    /// Run `screen` in `folder`, in the foreground in a process group of its own, recorded under
    /// `wrapper` so the runtime ends it if this process dies, until it exits or this process is
    /// asked to end; then end everything it started. Once the client has started, a handoff's
    /// recipient whose conversation is already known, `conversation`, takes the item.
    fn foreground(
        &self,
        runtime: &tokio::runtime::Runtime,
        screen: &Screen,
        folder: &Path,
        wrapper: Wrapper,
        endings: &Endings,
        conversation: Option<Handle>,
    ) -> Result<ExitCode> {
        let mut command = Command::new(&screen.program);
        command.args(&screen.arguments).current_dir(folder);
        // No parent session's markers: the client marks its own session. Nor Git's location
        // variables, which a hook or alias that started `tj` exports: the client's own Git
        // commands would act on that repository, not the folder's.
        for name in Caller::MARKERS.into_iter().chain(LOCATION_VARIABLES) {
            command.env_remove(name);
        }
        command.envs(screen.environment.iter().map(|(name, value)| (name, value)));
        // The last moment an ending stops the client before it starts; held notices then stay
        // pending, which `run` records.
        if endings.asked() {
            return Ok(ExitCode::from(ENDED));
        }
        let recipient = self.transfer.zip(conversation);
        let taking = recipient.zip(self.recorded_in.as_ref());
        let taking = taking
            .map(|((id, handle), profile)| (id, handle, profile, Before::read(profile, handle)));
        let terminal = terminal::renames(|name| std::env::var_os(name), &Ancestor::all());
        // The tab `tj handoff` opened has its name already.
        #[cfg(unix)]
        if self.transfer.is_none() {
            self.naming.announce();
        }
        let since = Utc::now();
        let mut child = Child::start(command, Seat::Terminal)?;
        self.settle_held(runtime, true);
        if let (Some((id, handle)), None) = (recipient, &taking) {
            self.take(runtime, id, handle);
        }
        let group = child.group();
        let recorded = runtime.block_on(
            self.worker
                .run(move |store| store.record_group(wrapper, group)),
        );
        if let Err(error) = settled(recorded) {
            report(&error.context("recording the client's process group"));
        }
        let stopped = AtomicBool::new(false);
        let (waited, renamed) = std::thread::scope(|scope| {
            if let Some((id, handle, profile, before)) = taking {
                let stopped = &stopped;
                scope.spawn(move || {
                    self.take_once_recorded(runtime, id, handle, profile, before, stopped);
                });
            }
            let (running, ended) = mpsc::channel();
            let named = terminal.as_deref().map(|terminal| {
                let (naming, worker, stop) = (&self.naming, &self.worker, &stopped);
                let given = self.transfer.is_some();
                scope.spawn(move || {
                    naming.keep(terminal, runtime, worker, conversation, given, &ended, stop)
                })
            });
            if let Some(profile) = &self.recorded_in {
                let (worker, stopped) = (&self.worker, &stopped);
                let pid = group.leader();
                scope.spawn(move || {
                    let working = || profile.activity(pid, since).map(|now| now.working);
                    awake::while_working(&Self::AWAKE, working, stopped);
                });
                if let Some(watched) = conversation {
                    scope.spawn(move || {
                        let process = (pid, since);
                        Self::go_on_after_sleep(
                            runtime, worker, profile, process, watched, stopped,
                        );
                    });
                }
            }
            let waited = child.wait_unless(endings);
            stopped.store(true, Ordering::Release);
            drop(running);
            let renamed = named.and_then(|named| named.join().ok().flatten());
            (waited, renamed)
        });
        if let Err(error) = ending::end(vec![child]) {
            report(&anyhow::Error::new(error).context("ending what the client started"));
        }
        let forgot = runtime.block_on(self.worker.run(move |store| store.forget_group(group)));
        if let Err(error) = settled(forgot) {
            report(&error.context("forgetting the client's process group"));
        }
        if let (Some(terminal), Some((renamed, known))) = (terminal, renamed) {
            renamed.restore(&*terminal, &known);
        }
        Ok(match waited? {
            Some(status) => exit_code(status),
            None => ExitCode::from(ENDED),
        })
    }
}

impl Drop for Opened {
    /// The launch's files go once it has ended.
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.scratch)
            && error.kind() != io::ErrorKind::NotFound
        {
            report(&anyhow::Error::new(error).context(format!(
                "cannot remove the launch's folder {}",
                self.scratch.display()
            )));
        }
    }
}

/// The client never started, so a held notice didn't reach it.
#[derive(Debug, thiserror::Error)]
#[error("the client never started")]
struct NotStarted;

/// The value of work run on the store's worker, or why the work or the worker failed.
fn settled<T, E, W>(worked: Result<Result<T, E>, W>) -> Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
    W: std::error::Error + Send + Sync + 'static,
{
    worked?.map_err(anyhow::Error::new)
}

/// Tell the developer about a failure that doesn't change how the session ended.
fn report(error: &anyhow::Error) {
    // A failed write is ignored, because nothing is left to report it to.
    let _ = writeln!(io::stderr().lock(), "tj: {error:#}");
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

#[cfg(test)]
mod tests {
    use diesel::{Connection as _, connection::SimpleConnection as _};
    use tj::domain::{
        item::{Created, Title, assignment::Assignment},
        tracker::Reference,
    };

    use super::*;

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
            &Title::parse("Review never settles").unwrap(),
            session,
            None,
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
        let file = state.join("store.sqlite3");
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
}
