mod items;
mod lanes;
mod recover;
mod report;
mod review;
mod runtime;
mod selection;
mod sessions;
mod work;

use crate::hosts::{Transport, claude::watch::Monitor, codex::watch::Queue};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use clap::{Args, Parser, Subcommand};
use comfy_table::{Table, presets};
use easy_ext::ext;
use std::{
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
use tj_listener::{
    domain::{
        forge::IssueRef,
        owner::{Host, Owner},
        wait::{Candidate, ItemName},
    },
    escape::StrExt as _,
    github::Client,
    processes,
    sqlite::{Binding, Store},
    worktree::Worktree,
};
use uuid::Uuid;

/// TJ's log in its state folder, which the background runtime's errors go to as well:
/// snapshots that couldn't be taken and launches a look left out.
const LOG_FILE: &str = "runtime.log";

/// Say `message` on standard error and add it to TJ's log in `state`, dated `now`, for a problem
/// that doesn't stop the command.
fn log(state: &Path, now: DateTime<Utc>, message: &str) {
    // A message may quote a path or another program's error.
    let line = format!("{} {}", now.to_rfc3339(), message.for_terminal());
    eprintln!("{line}");
    let logged = OpenOptions::new()
        .create(true)
        .append(true)
        .open(state.join(LOG_FILE))
        .and_then(|mut log| writeln!(log, "{line}"));
    if let Err(error) = logged {
        eprintln!("Couldn't write TJ's log: {error}");
    }
}

/// How long the poller waits between rounds at first, and at most.
const FIRST_INTERVAL: Duration = Duration::from_secs(15);
const LAST_INTERVAL: Duration = Duration::from_mins(2);
/// How long the poller waits for the starting session's request before its first round.
const FIRST_ROUND_WAIT: Duration = Duration::from_secs(1);

#[derive(Parser)]
struct Cli {
    #[arg(long)]
    state: Option<PathBuf>,
    /// Interpreter from the TJ installation that started this listener.
    #[arg(long)]
    python: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Args)]
struct Address {
    #[arg(long)]
    host: Host,
    #[arg(long)]
    profile: PathBuf,
    #[arg(long)]
    thread: Uuid,
}

impl Address {
    fn into_owner(self) -> Result<Owner, tj_listener::domain::owner::ProfileError> {
        Owner::new(self.host, self.profile, self.thread)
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
    /// Inspect a Git worktree without opening the workflow database.
    Worktree {
        #[arg(long)]
        directory: PathBuf,
    },
    /// Find saved Claude and Codex conversations, or resolve one exactly.
    Recover(recover::Recover),
    /// Record a session's work finished, declared by you, once a look finds nothing left. It
    /// records the outcome only: the session keeps running, and its worktree stays.
    Finish(work::Finish),
    /// Look at the current folder's repository and GitHub, then print the sessions whose work
    /// finished, those unfinished with what is left, and open items whose sessions have all
    /// finished.
    Status,
    /// Record and query TJ launches, native sessions and tracker links.
    #[command(subcommand)]
    Sessions(sessions::Command),
    /// Create tracker items once, in the tracker the project selects.
    Items(items::Items),
    /// Print each lane's model and effort for each client, after the [lanes] table of your
    /// config.toml.
    ///
    /// Only the [lanes] table of tjentic/config.toml in your settings folder is read. Until the
    /// Rust tj replaces it, the Python tj still launches sessions on the lanes in its own
    /// lanes.toml, which this command doesn't read.
    Lanes,
    /// Print the plugins this project's sessions load, and the commit the marketplace pins each
    /// to.
    ///
    /// The project's selection is read from .claude/settings.json and .codex/config.toml, which
    /// must enable the same plugins: those of the default branch, and those this branch adds.
    /// Plugins of marketplaces that tjentic replaced are left out. The plugins listed in
    /// tjentic/config.toml in the repository's Git folder are added. Until the Rust tj keeps its
    /// own copy of the marketplace, --marketplace names one.
    Selection(selection::Selection),
    /// Print every error TJ recorded, by number, with its session, the tj and client versions,
    /// the command and its output.
    Report,
    /// Review a pull request's head and set its review status.
    ///
    /// Review the whole pull request, from its merge base to its head, in a new detached
    /// checkout, post the findings as a comment and set the head's `review` status. Run it from
    /// a clone of the pull request's repository. Exits 0 when nothing blocks, 1 when a finding
    /// does, and 2 when the review didn't finish.
    Review(review::Review),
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
    Register {
        #[command(flatten)]
        owner: Address,
        #[arg(long)]
        item: String,
        #[arg(long)]
        issue: String,
        #[arg(long)]
        directory: PathBuf,
        // Older launchers pass a fingerprint. Verify it against the same local inspection.
        #[arg(long, requires = "inode")]
        device: Option<u64>,
        #[arg(long, requires = "device")]
        inode: Option<u128>,
    },
    Watch {
        #[command(flatten)]
        owner: Address,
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
            db.finish(claim, &submission)?;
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
    python: PathBuf,
    github: Client,
}

impl Service {
    fn queue(&self) -> Queue<'_> {
        Queue {
            state: &self.state,
            python: &self.python,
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
        // under this lock while the next runtime's waits for it. A `serve` from a build before
        // the runtime took the same lock, so the poller waits for one of those to end too.
        let mut waiting = false;
        let polling = loop {
            let lock = self.lock_file("pr-listener.lock")?;
            match lock.try_lock() {
                Ok(()) => break lock,
                Err(TryLockError::WouldBlock) => {
                    if !waiting {
                        waiting = true;
                        eprintln!(
                            "another process holds pr-listener.lock, so waits are polled once it ends"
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
        let mut db = Store::open(&self.state, &processes::Table)?;
        let held = &Mutex::new(HashSet::new());
        thread::scope(|scope| {
            let mut sending: HashMap<Owner, thread::ScopedJoinHandle<'_, ()>> = HashMap::new();
            let mut interval = FIRST_INTERVAL;
            loop {
                if let Err(error) = self.observe(&mut db) {
                    eprintln!("{error:#}");
                }
                sending.retain(|_, worker| !worker.is_finished());
                match db.notices(Host::Codex, None) {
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
            owner.host().as_str(),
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
                        owner.host().as_str(),
                        owner.thread()
                    );
                }
                return Ok(());
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let mut db = Store::open(&self.state, &processes::Table)?;
        deliver(&mut db, &self.queue(), Some(owner), false)?;
        Ok(())
    }

    fn subscription(&self, owner: &Owner) -> io::Result<File> {
        let mut hash = DefaultHasher::new();
        owner.profile().hash(&mut hash);
        self.lock_file(&format!(
            "watch-{}-{}-{:x}.lock",
            owner.host().as_str(),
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

    fn watch<T: Transport>(
        &self,
        db: &mut Store,
        adapter: &T,
        owner: &Owner,
        once: bool,
    ) -> Result<()> {
        let subscription = self.subscription(owner)?;
        subscription.lock_shared()?;
        loop {
            if deliver(db, adapter, Some(owner), once)? && once {
                return Ok(());
            }
            thread::sleep(Duration::from_secs(1));
        }
    }

    fn run(self, command: Workflow) -> Result<()> {
        let mut db = Store::open(&self.state, &processes::Table)?;
        match command {
            Workflow::Init => Ok(()),
            Workflow::Ensure => self.ensure(),
            Workflow::Runtime { grace } => {
                drop(db);
                self.runtime(Duration::from_secs(grace))
            }
            Workflow::Reconcile => {
                self.observe(&mut db)?;
                deliver(&mut db, &self.queue(), None, false)?;
                Ok(())
            }
            Workflow::Register {
                owner,
                item,
                issue,
                directory,
                device,
                inode,
            } => {
                let owner = owner.into_owner()?;
                let issue = IssueRef::parse(&issue)?;
                let name = ItemName::parse(&item)?;
                let links = self.github.read(&issue)?;
                let tree = Worktree::discover(&directory)?;
                if let Some(stamp) = device.zip(inode) {
                    ensure!(
                        stamp == (tree.device(), tree.inode()),
                        "the registered worktree has been replaced"
                    );
                }
                let candidate = Candidate::accept(&links, &tree.head()?)?;
                let mut wait = db.bind(&Binding {
                    item: &name,
                    issue: &issue,
                    candidate: &candidate,
                    owner: &owner,
                    worktree: &tree,
                })?;
                wait.observe(&links)?;
                db.save(&mut wait)?;
                if db.has_closeout(&wait)? {
                    println!(
                        "Local closeout recorded for {item} at {}.",
                        candidate.revision().as_str()
                    );
                    return Ok(());
                }
                // The wait is saved either way; the runtime is only what polls it.
                let unreached = self.ensure().err();
                if owner.host() == Host::Claude && !self.subscribed(&owner)? {
                    println!(
                        "For this session, start native Bash with run_in_background=true and command `tj watch --once` to receive an event if the PR needs attention."
                    );
                }
                println!(
                    "Registered {item} at {} for {}.",
                    candidate.revision().as_str(),
                    candidate.pr()
                );
                if let Some(error) = unreached {
                    println!(
                        "Checking the background runtime failed, so the wait may not be polled until a session starts one: {error:#}"
                    );
                }
                Ok(())
            }
            Workflow::Watch { owner, once } => {
                let owner = owner.into_owner()?;
                match owner.host() {
                    Host::Claude => self.watch(&mut db, &Monitor, &owner, once),
                    Host::Codex => self.watch(&mut db, &self.queue(), &owner, once),
                }
            }
        }
    }
}

/// A single-threaded tokio runtime for one command.
pub(crate) fn tokio() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start tokio")
}

fn describe(directory: &Path) -> Result<()> {
    let tree = Worktree::discover(directory)?;
    let record = serde_json::json!({
        "root":tree.root(), "git_dir":tree.git_dir(),
        "device":tree.device().to_string(), "inode":tree.inode().to_string(),
    });
    println!("{record}");
    Ok(())
}

/// The Azure DevOps credential: a personal access token from the environment, or the Azure
/// CLI's sign-in.
fn credential() -> tj_listener::azure::Credential {
    match std::env::var("AZURE_DEVOPS_EXT_PAT") {
        Ok(pat) if !pat.is_empty() => tj_listener::azure::Credential::Pat(pat),
        _ => tj_listener::azure::Credential::AzureCli,
    }
}

pub(crate) fn run() -> Result<ExitCode> {
    let args = Cli::parse();
    let state = || {
        args.state
            .clone()
            .context("--state is required for workflow commands")
    };
    let done = |()| ExitCode::SUCCESS;
    match args.command {
        Action::Review(review) => Ok(review.run(args.state.as_deref(), credential())),
        Action::Worktree { directory } => describe(&directory).map(done),
        Action::Lanes => lanes::run().map(done),
        Action::Selection(selection) => selection.run().map(done),
        Action::Report => report::run(&state()?).map(done),
        Action::Recover(recover) => {
            recover::run(&state()?, &recover, &std::env::current_dir()?).map(done)
        }
        Action::Finish(finish) => finish.run(&state()?, chrono::Utc::now()).map(done),
        Action::Status => {
            work::status(&state()?, &std::env::current_dir()?, chrono::Utc::now()).map(done)
        }
        Action::Sessions(command) => {
            sessions::run(&state()?, command, chrono::Utc::now()).map(done)
        }
        Action::Items(command) => command
            .run(&state()?, credential(), chrono::Utc::now)
            .map(done),
        Action::Workflow(command) => {
            let state = state()?;
            let python = match args.python {
                Some(python) => python,
                None => std::env::current_exe()?
                    .with_file_name(format!("python{}", std::env::consts::EXE_SUFFIX)),
            };
            ensure!(
                python.is_absolute(),
                "the TJ interpreter path must be absolute"
            );
            Service {
                state,
                python,
                github: Client,
            }
            .run(command)
            .map(done)
        }
    }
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

    #[test]
    fn polls_queued_behind_a_poll_are_one_poll() {
        let (signals, queued) = mpsc::channel();
        signals.send(Signal::Poll).unwrap();
        signals.send(Signal::Poll).unwrap();

        assert!(matches!(Signal::Poll.settle(&queued), Signal::Poll));
        assert!(queued.try_recv().is_err());
    }
}
