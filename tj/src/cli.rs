mod items;
mod lanes;
mod recover;
mod report;
mod review;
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
    collections::{HashMap, hash_map::Entry},
    fs::{self, File, OpenOptions, TryLockError},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, SystemTime},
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

/// TJ's log in its state folder: the background watcher's output, snapshots that couldn't be
/// taken and launches a look left out.
const LOG_FILE: &str = "pr-listener.log";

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
    /// Record a session's work finished, declared by you, after looking at its repository. It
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
    Ensure,
    Serve,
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

/// What a running `serve` needs to start the build an update installed in its place.
struct HandOver {
    request: PathBuf,
    program: PathBuf,
    started: SystemTime,
}

impl HandOver {
    /// Record the program `serve` was started from, and the time, where the update's request is
    /// looked for in `state`.
    ///
    /// The path is read now because once an update replaces the file, `current_exe` on Linux
    /// names it with " (deleted)".
    fn new(state: &Path) -> io::Result<Self> {
        Ok(Self {
            request: state.join("pr-listener.handover"),
            program: std::env::current_exe()?,
            started: SystemTime::now(),
        })
    }

    /// Delete any request, and say whether it was written after `serve` started.
    ///
    /// A request that can't be read or deleted is logged, and looked for again on the next call.
    fn take_request(&self) -> bool {
        let taken = fs::metadata(&self.request)
            .and_then(|file| file.modified())
            .and_then(|written| fs::remove_file(&self.request).map(|()| written));
        match taken {
            Ok(written) => written > self.started,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("hand-over request {}: {error}", self.request.display());
                }
                false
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

    fn start(&self) -> Result<()> {
        self.start_from(&std::env::current_exe()?)
    }

    /// Take the lock that makes one process the poller, or `None` if another holds it.
    fn take_lock(&self) -> Result<Option<File>> {
        let lock = self.lock_file("pr-listener.lock")?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn start_from(&self, program: &Path) -> Result<()> {
        let Some(lock) = self.take_lock()? else {
            return Ok(());
        };
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.state.join(LOG_FILE))?;
        let mut child = Command::new(program);
        child
            .arg("--state")
            .arg(&self.state)
            .arg("--python")
            .arg(&self.python)
            .arg("serve")
            .current_dir(&self.state)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            child.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            child.creation_flags(0x0800_0200);
        }
        drop(lock);
        child.spawn()?;
        Ok(())
    }

    fn serve(&self, db: &mut Store) -> Result<()> {
        let Some(held) = self.take_lock()? else {
            return Ok(());
        };
        // `None` only between a failed hand-over and the next poll that retakes the lock.
        let mut lock = Some(held);
        let hand_over = HandOver::new(&self.state)?;
        thread::scope(|scope| {
            let mut sending: HashMap<Owner, thread::ScopedJoinHandle<'_, ()>> = HashMap::new();
            let mut interval = Duration::from_secs(15);
            loop {
                if let Err(error) = self.observe(db) {
                    eprintln!("{error:#}");
                }
                sending.retain(|_, worker| !worker.is_finished());
                for notice in db.notices(Host::Codex, None)? {
                    if let Entry::Vacant(slot) = sending.entry(notice.owner().clone()) {
                        let owner = slot.key().clone();
                        let worker = thread::Builder::new().spawn_scoped(scope, move || {
                            if let Err(error) = self.deliver_to(&owner) {
                                eprintln!("{error:#}");
                            }
                        })?;
                        slot.insert(worker);
                    }
                }
                if db.waits()?.is_empty() {
                    // Release the poller before waiting for outstanding native receipts.
                    drop(lock);
                    if !db.waits()?.is_empty() {
                        self.start()?;
                    }
                    return Ok(());
                }
                for _ in 0..interval.as_secs() {
                    if lock.is_none() {
                        match self.take_lock() {
                            Ok(Some(retaken)) => lock = Some(retaken),
                            // Another process started a listener meanwhile.
                            Ok(None) => return Ok(()),
                            Err(error) => eprintln!("retaking the poller lock: {error:#}"),
                        }
                    }
                    if hand_over.take_request() {
                        // The deliveries in progress finish first, while this serve still
                        // holds the lock.
                        for (_, worker) in sending.drain() {
                            if worker.join().is_err() {
                                eprintln!("a delivery to a native session panicked");
                            }
                        }
                        drop(lock.take());
                        match self.start_from(&hand_over.program) {
                            Ok(()) => return Ok(()),
                            // Keep serving rather than leave no listener: the lock is
                            // retaken on the next poll.
                            Err(error) => {
                                let program = hand_over.program.display();
                                eprintln!("hand-over to {program}: {error:#}");
                            }
                        }
                    }
                    thread::sleep(Duration::from_secs(1));
                }
                interval = (interval * 2).min(Duration::from_mins(2));
            }
        })
    }

    fn deliver_to(&self, owner: &Owner) -> Result<()> {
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

    fn run(&self, command: Workflow) -> Result<()> {
        let mut db = Store::open(&self.state, &processes::Table)?;
        match command {
            Workflow::Init => Ok(()),
            Workflow::Ensure => {
                if !db.waits()?.is_empty() {
                    self.start()?;
                }
                Ok(())
            }
            Workflow::Serve => self.serve(&mut db),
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
                self.start()?;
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
