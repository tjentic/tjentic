//! The hidden `runtime` command: the one background process every session of a state folder
//! connects to, and the `ensure` that connects to it, starting it when none answers.

use std::{
    cell::Cell,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use chrono::Utc;
use easy_ext::ext;
use file_id::FileId;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tj::{
    awake::{self, Awake},
    domain::{
        message::ports::Messages,
        plugin::{
            ports::HoldError,
            replica::{Place, Replica},
            service,
        },
        session::{self, Wrapper},
    },
    folders::PathExt as _,
    ipc::{
        PROTOCOL,
        endpoint::Endpoint,
        link::{Connector, Link},
        listener::{
            AcceptError, GreetingError, Holding, ListenError, Listener, Lost, Peer, Request,
            RequestError,
        },
    },
    plugins::revisions::copies::Copies,
    processes::{Table, signals::Endings},
    sqlite::{Store, worker::Worker},
};
use tokio::{
    sync::{oneshot, watch},
    task::{JoinSet, LocalSet},
    time::{Instant, interval, timeout},
};

use super::{Service, Signal, tokio};

/// How long a session has to send its greeting before the runtime drops it.
const GREETING: Duration = Duration::from_secs(5);

/// How long open connections get to hear that the runtime is leaving.
const FAREWELL: Duration = Duration::from_secs(1);

/// How long the runtime keeps the computer awake after work that asked it to: enough for the
/// session that waited for the work to start its next turn, and take a hold of its own.
const LINGER: Duration = Duration::from_secs(15);

/// Keep the computer awake for [`LINGER`], on a thread of its own. Returns once the hold is in
/// place, or the computer has none to give.
async fn linger() {
    let (held, holds) = oneshot::channel();
    thread::spawn(move || {
        let system = awake::System {
            reason: "tj hands work over",
        };
        let awake = Awake::quietly(system, &AtomicBool::new(false));
        // The runtime may have left, which ends this thread too.
        let _ = held.send(());
        thread::sleep(LINGER);
        drop(awake);
    });
    let _ = holds.await;
}

/// The user this process runs as: a user number on Unix, a security identifier on Windows.
fn current_user() -> Option<sysinfo::Uid> {
    let pid = sysinfo::get_current_pid().ok()?;
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        false,
        ProcessRefreshKind::nothing().with_user(UpdateKind::Always),
    );
    system.process(pid)?.user_id().cloned()
}

impl Service {
    /// The state folder as every process names it, so the same folder always keys the same
    /// runtime. A fresh one is created first, since only an existing folder resolves.
    fn canonical_state(&self) -> Result<PathBuf> {
        self.state
            .create_private()
            .with_context(|| format!("cannot create the state folder {}", self.state.display()))?;
        std::fs::canonicalize(&self.state)
            .with_context(|| format!("cannot resolve the state folder {}", self.state.display()))
    }

    /// The endpoint of this state folder's runtime, from this process's environment:
    /// `XDG_RUNTIME_DIR`, the temporary folder and the user it runs as.
    fn endpoint(&self) -> Result<Endpoint> {
        let state = self.canonical_state()?;
        let user = current_user().context("cannot tell which user tj runs as")?;
        #[cfg(unix)]
        let endpoint = {
            let runtime = std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|folder| !folder.is_empty())
                .map(PathBuf::from);
            Endpoint::locate(runtime.as_deref(), &std::env::temp_dir(), *user, &state)?
        };
        #[cfg(windows)]
        let endpoint = Endpoint::locate(&user.to_string(), &state)?;
        Ok(endpoint)
    }

    /// What connects a session to this state folder's runtime, starting one when none answers.
    pub(super) fn connector(&self) -> Result<Connector> {
        let program = Upgrade::installed()?;
        // The runtime finds the same state folder from the environment it inherits, and runs
        // in it, given absolute but not canonical.
        let state = std::path::absolute(&self.state)
            .with_context(|| format!("cannot resolve the state folder {}", self.state.display()))?;
        let arguments: Vec<OsString> = vec!["runtime".into()];
        let endpoint = self.endpoint()?;
        Ok(Connector::new(endpoint, program, arguments, state))
    }

    /// Connect to this state folder's runtime, starting one when none answers, and check that it
    /// speaks this build's protocol. A runtime whose program was replaced retires first.
    pub(super) fn ensure(&self) -> Result<()> {
        let link: Link = tokio()?.block_on(self.connector()?.connect(None))?;
        drop(link);
        Ok(())
    }

    /// Have the runtime keep the computer awake a little longer, before this process lets go of
    /// its own hold. Where it can't, the work goes on, and the computer may sleep.
    pub(super) fn linger(&self) {
        let _: Result<()> = tokio().and_then(|runtime| {
            runtime.block_on(async {
                let connector = self.connector()?;
                let asked = async { Ok(connector.connect(None).await?.linger().await?) };
                timeout(LINGER, asked).await?
            })
        });
    }

    /// Reach this state folder's runtime, when one may be running, before the caller opens the
    /// store. Reaching it is what makes an older build's runtime retire, and one that has the
    /// store open keeps a newer build from resetting it, so a command that opened the store
    /// first would fail with "another TJ process has it open" after an update. With no socket
    /// none is running, and starting one would only cost a process for the next thirty seconds,
    /// which the commands that need one start for themselves. A runtime that can't be reached
    /// doesn't stop a command that needs none: the store then says what holds it.
    pub(super) fn reach_running(&self) {
        let reached = self.endpoint().and_then(|endpoint| {
            if endpoint.socket().as_path().exists() || endpoint.recorded().is_some() {
                self.ensure()
            } else {
                Ok(())
            }
        });
        if let Err(error) = reached {
            eprintln!(
                "tj: cannot reach TJ's background runtime, which an older build may have left holding the store: {error:#}"
            );
        }
    }

    /// Run as the runtime until no session is connected and no wait remains for `grace`, or until
    /// a session of a newer build finds this program replaced. Exits at once, successfully, when
    /// another runtime holds the lock.
    pub(super) fn runtime(self, grace: Duration) -> Result<()> {
        let local = LocalSet::new();
        tokio()?.block_on(local.run_until(self.serve(grace)))
    }

    async fn serve(self, grace: Duration) -> Result<()> {
        let state = self.canonical_state()?;
        let endpoint = self.endpoint()?;
        let listener = match Listener::bind(&endpoint) {
            Err(ListenError::Locked) => return Ok(()),
            bound => bound?,
        };
        let upgrade = Rc::new(Upgrade::new()?);
        let worker = Rc::new(Worker::spawn(Store::open(&state)?)?);
        let writer = Rc::new(Writer {
            key: Endpoint::key(&state),
            // Copies' folders are handed to clients, which can't take Windows' `\\?\` form.
            state: dunce::simplified(&state).to_path_buf(),
        });
        // What a crash or a reset left behind goes, once a retiring runtime's copy work ends,
        // without keeping sessions waiting: each hold clears first too.
        writer.start_sweep();
        eprintln!(
            "runtime {} started on {}",
            std::process::id(),
            endpoint.socket().as_path().display()
        );
        // Without them, a signal ends the runtime at once, leaving its socket to the next one.
        let endings = Endings::take()
            .map_err(|error| eprintln!("{:#}", anyhow::Error::from(error)))
            .ok();

        // A session process killed outright leaves groups only the runtime can end. It sweeps
        // first, for sessions that died with an earlier runtime, then whenever a session leaves.
        let (sweep, sweeps) = mpsc::channel();
        let reaper = thread::Builder::new().name("reaper".to_owned()).spawn({
            let state = state.clone();
            move || reap(&state, &sweeps)
        })?;
        let _ = sweep.send(());

        let (signals, inbox) = mpsc::channel();
        let (ended, mut poller_ended) = oneshot::channel();
        let service = Arc::new(self);
        let poller = thread::Builder::new().name("poller".to_owned()).spawn({
            let service = Arc::clone(&service);
            move || {
                let polled = service.poll(&inbox);
                let _ = ended.send(());
                polled
            }
        })?;

        let (retire, mut retired) = watch::channel(false);
        let retire = Rc::new(retire);
        let presence = Rc::new(Presence::new());
        let (arrivals, mut arrived) = tokio::sync::mpsc::unbounded_channel();
        let mut listener = Rc::new(listener);
        let mut accepting = accept(&listener, arrivals.clone());
        let mut endpoint = endpoint;
        let mut sessions = JoinSet::new();
        let mut tick = interval(Duration::from_secs(1));
        let mut forsaken = false;
        loop {
            tokio::select! {
                Some(accepted) = arrived.recv() => match accepted {
                    Ok(peer) => {
                        let attendant = Attendant {
                            worker: Rc::clone(&worker),
                            writer: Rc::clone(&writer),
                            upgrade: Rc::clone(&upgrade),
                            retire: Rc::clone(&retire),
                            presence: Rc::clone(&presence),
                            signals: signals.clone(),
                        };
                        sessions.spawn_local(attendant.attend(peer));
                    }
                    Err(error) => eprintln!("{:#}", anyhow::Error::from(error)),
                },
                _ = retired.changed() => break,
                // A runtime that no longer polls leaves, so the next session starts one that does.
                _ = &mut poller_ended => break,
                _ = tick.tick() => {
                    let mut left = false;
                    while sessions.try_join_next().is_some() {
                        left = true;
                    }
                    if left {
                        let _ = sweep.send(());
                        // A session killed outright held plugin copies: its rows go now, and
                        // then each folder only it used.
                        writer.start_sweep();
                    }
                    if endings.as_ref().is_some_and(Endings::asked) {
                        eprintln!("asked to end; leaving");
                        break;
                    }
                    match listener.lost() {
                        None => {}
                        // Its waits are still this runtime's to poll, so it listens again.
                        Some(Lost::Socket) => {
                            accepting.abort();
                            let _ = (&mut accepting).await;
                            // Only the accepting task, now ended, shared it.
                            let mut alone = match Rc::try_unwrap(listener) {
                                Ok(alone) => alone,
                                Err(shared) => {
                                    listener = shared;
                                    accepting = accept(&listener, arrivals.clone());
                                    forsaken = true;
                                    break;
                                }
                            };
                            let rebound = service.endpoint().and_then(|found| {
                                alone.rebind(&found)?;
                                Ok(found)
                            });
                            listener = Rc::new(alone);
                            match rebound {
                                Ok(found) => {
                                    eprintln!(
                                        "{} was gone; listening again on {}",
                                        endpoint.socket().as_path().display(),
                                        found.socket().as_path().display()
                                    );
                                    endpoint = found;
                                    accepting = accept(&listener, arrivals.clone());
                                }
                                Err(error) => {
                                    eprintln!(
                                        "{} is gone and can't be bound again, so leaving: {error:#}",
                                        endpoint.socket().as_path().display()
                                    );
                                    accepting = accept(&listener, arrivals.clone());
                                    forsaken = true;
                                    break;
                                }
                            }
                        }
                        // Its database went with the folder, so the waits it polled are gone; a
                        // session registering one in the new folder starts that folder's runtime,
                        // which binds this path, so the file is left to it.
                        Some(Lost::State) => {
                            eprintln!(
                                "the state folder {} was replaced; leaving it to the next runtime",
                                state.display()
                            );
                            forsaken = true;
                            break;
                        }
                        // No runtime serves a folder that isn't there, so the socket goes too.
                        Some(Lost::Removed) => {
                            eprintln!("the state folder {} was removed; leaving", state.display());
                            break;
                        }
                    }
                    if presence.idle_for().is_some_and(|idle| idle >= grace) {
                        let none_waiting =
                            worker.run(|store| store.waits().map(|waits| waits.is_empty())).await;
                        // A session may have arrived while the store answered.
                        let still_idle = presence.idle_for().is_some_and(|idle| idle >= grace);
                        match none_waiting {
                            Ok(Ok(true)) if still_idle => break,
                            Ok(Ok(_)) => {}
                            Ok(Err(error)) => eprintln!("reading the waits: {error:#}"),
                            Err(error) => eprintln!("reading the waits: {error}"),
                        }
                        presence.restart();
                    }
                }
            }
        }

        // Every open connection hears that this runtime is leaving, and the socket file and the
        // runtime's lock go, in that order, so a session arriving now starts the next runtime at
        // once. Its poller waits on `store-poller.lock` while this one finishes its round and any
        // delivery in progress, and the store finishes its last write.
        let _ = retire.send(true);
        // Accept no more, and close each session that arrived but wasn't served yet, so it tries
        // again and starts the next runtime.
        accepting.abort();
        let _ = accepting.await;
        drop(arrived);
        let _ = timeout(FAREWELL, async {
            while sessions.join_next().await.is_some() {}
        })
        .await;
        sessions.abort_all();
        while sessions.join_next().await.is_some() {}
        // The accepting task has ended, so this is the last copy.
        if let Ok(mut listener) = Rc::try_unwrap(listener) {
            if forsaken {
                listener.forsake();
            }
            drop(listener);
        }
        let _ = signals.send(Signal::Stop);
        match poller.join() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("the poller stopped: {error:#}"),
            Err(_) => eprintln!("the poller panicked"),
        }
        // It finishes the sweep it is in, ending any group it began to.
        drop(sweep);
        if reaper.join().is_err() {
            eprintln!("the reaper panicked");
        }
        // Every task that shared it has ended, so this is the last copy.
        drop(worker);
        eprintln!("runtime {} exited", std::process::id());
        Ok(())
    }
}

/// How often the reaper sweeps without being asked, for a session process killed while no
/// connection of this runtime's closed.
const SWEEP_EVERY: Duration = Duration::from_secs(30);

/// End the process groups of session processes that have died, each time `sweeps` asks, every
/// [`SWEEP_EVERY`], and once more when the runtime closes `sweeps`, as it leaves.
fn reap(state: &Path, sweeps: &mpsc::Receiver<()>) {
    let mut store = None;
    loop {
        let leaving = match sweeps.recv_timeout(SWEEP_EVERY) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
        };
        // Asks queued behind this one are answered by this sweep.
        while sweeps.try_recv().is_ok() {}
        if store.is_none() {
            match Store::open(state) {
                Ok(opened) => store = Some(opened),
                Err(error) => eprintln!(
                    "the reaper can't open the store: {:#}",
                    anyhow::Error::from(error)
                ),
            }
        }
        if let Some(store) = &mut store
            && let Err(error) = sweep(store)
        {
            eprintln!("ending the process groups of a session that died: {error:#}");
        }
        if leaving {
            return;
        }
    }
}

/// End every recorded group whose session process no longer runs, together, and forget each
/// that ended. A row that fails is logged and kept for the next sweep, and the others go on. Every
/// row is kept while the machine's boot time can't be read, since the ID of a group recorded
/// before it may be another's.
fn sweep(store: &mut Store) -> Result<()> {
    let booted_at = Table.booted_at()?;
    let found = session::service::orphans(&Table, Some(booted_at), store.groups()?);
    for (owner, error) in found.unread {
        eprintln!(
            "whether session process {} still runs: {:#}",
            owner.pid(),
            anyhow::Error::from(error)
        );
    }
    let orphans = found.groups;
    let groups = orphans.iter().map(|(_, group)| *group).collect();
    for ((owner, group), ended) in orphans.iter().zip(Table.end(groups, booted_at)) {
        match ended {
            Ok(ended) => {
                eprintln!(
                    "process group {} of session process {}, which died: {ended:?}",
                    group.leader(),
                    owner.pid()
                );
                if let Err(error) = store.forget_group(*group) {
                    eprintln!(
                        "forgetting process group {}: {:#}",
                        group.leader(),
                        anyhow::Error::from(error)
                    );
                }
            }
            Err(error) => eprintln!(
                "ending process group {} of session process {}: {:#}",
                group.leader(),
                owner.pid(),
                anyhow::Error::from(error)
            ),
        }
    }
    Ok(())
}

/// Accept sessions in a task of their own, handing each over `arrivals`, so the runtime's
/// `select!` never drops an accept half done.
fn accept(
    listener: &Rc<Listener>,
    arrivals: tokio::sync::mpsc::UnboundedSender<Result<Peer, AcceptError>>,
) -> tokio::task::JoinHandle<()> {
    let listener = Rc::clone(listener);
    tokio::task::spawn_local(async move {
        loop {
            let accepted = listener.accept().await;
            // A failing accept, such as one out of file handles, would otherwise spin.
            let failed = accepted.is_err();
            if arrivals.send(accepted).is_err() {
                return;
            }
            if failed {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    })
}

/// Whether `tj` was upgraded under this runtime: the file it started from has been replaced.
pub(super) struct Upgrade {
    program: PathBuf,
    started_as: Option<FileId>,
}

impl Upgrade {
    /// Where this process's program is installed, even once an update has replaced the file,
    /// which Linux then names with " (deleted)".
    pub(super) fn installed() -> Result<PathBuf> {
        let program = std::env::current_exe().context("cannot find tj's own program")?;
        Ok(program.to_installed())
    }

    /// The program this runtime runs. On Linux its identity comes from `/proc/self/exe`, which
    /// stays the file this process started from even when an update replaced it before this ran.
    fn new() -> Result<Self> {
        let program = Self::installed()?;
        #[cfg(target_os = "linux")]
        let started_as = file_id::get_file_id("/proc/self/exe").ok();
        #[cfg(not(target_os = "linux"))]
        let started_as = file_id::get_file_id(&program).ok();
        Ok(Self {
            program,
            started_as,
        })
    }

    /// The file at the program's path isn't the one this runtime started from: another replaced
    /// it, or none is there, as when the install it ran from was removed. It is asked when a
    /// session greets, and that session's install can start a runtime of its own.
    fn happened(&self) -> bool {
        match (&self.started_as, file_id::get_file_id(&self.program)) {
            (Some(started), Ok(now)) => *started != now,
            (Some(_), Err(_)) => true,
            (None, _) => false,
        }
    }
}

/// The sessions connected now, and since when none has been.
struct Presence {
    open: Cell<usize>,
    idle_since: Cell<Instant>,
}

impl Presence {
    fn new() -> Self {
        Self {
            open: Cell::new(0),
            idle_since: Cell::new(Instant::now()),
        }
    }

    fn arrive(&self) {
        self.open.set(self.open.get() + 1);
    }

    /// The grace starts again from the last session to leave, however briefly it stayed.
    fn leave(&self) {
        self.open.set(self.open.get() - 1);
        self.restart();
    }

    fn restart(&self) {
        self.idle_since.set(Instant::now());
    }

    /// How long no session has been connected, or `None` while one is.
    fn idle_for(&self) -> Option<Duration> {
        (self.open.get() == 0).then(|| self.idle_since.get().elapsed())
    }
}

/// The only writer of a state folder's plugin copies. It writes on a blocking thread, with a
/// store connection of its own, one request at a time across every runtime of the folder.
struct Writer {
    state: PathBuf,
    key: String,
}

impl Writer {
    /// Run `work` on a blocking thread with its own store and this writer's folder and key,
    /// holding `revisions.lock` in the state folder.
    async fn alone<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store, &std::path::Path, &str) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (state, key) = (self.state.clone(), self.key.clone());
        tokio::task::spawn_blocking(move || exclusive(&state, &key, work)).await?
    }

    /// Clear what a crash or a reset left in TJ's own folder and the Codex profiles the store
    /// names, in the background.
    fn start_sweep(&self) {
        let (state, key) = (self.state.clone(), self.key.clone());
        // Detached: the runtime never waits for it, and a hold waits for its lock.
        drop(tokio::task::spawn_blocking(move || {
            let swept = exclusive(&state, &key, |store, state, key| {
                let archives = tj::plugins::revisions::copies::Archives::new(
                    url::Url::parse(tj::plugins::revisions::copies::Archives::GITHUB)?,
                    None,
                );
                let holder = Wrapper::running(std::process::id(), &Table)?
                    .context("cannot find the runtime's own process")?;
                for problem in
                    Copies::new(store, state, key, &archives, holder, Utc::now).sweep(&[])
                {
                    eprintln!(
                        "clearing the plugin copies: {:#}",
                        anyhow::Error::from(problem)
                    );
                }
                Ok(())
            });
            if let Err(error) = swept {
                eprintln!("clearing the plugin copies: {error:#}");
            }
        }));
    }

    /// Hold `holding`'s plugins at their pins, clearing first.
    async fn hold(&self, holding: Holding) -> Result<Vec<Replica>, HoldError> {
        let held = self
            .alone(move |store, state, key| {
                let holder = Wrapper::running(holding.process, &Table)?
                    .with_context(|| format!("process {} isn't running", holding.process))?;
                // One profile has one spelling in the store, whatever links lead to it, and
                // not Windows' `\\?\` form, which clients can't take as a plugin root.
                let place = match holding.place {
                    Place::Own => Place::Own,
                    Place::Codex(home) => {
                        fs::create_dir_all(&home)
                            .with_context(|| format!("cannot create {}", home.display()))?;
                        Place::Codex(
                            dunce::canonicalize(&home)
                                .with_context(|| format!("cannot find {}", home.display()))?,
                        )
                    }
                };
                let mut copies =
                    Copies::new(store, state, key, &holding.archives, holder, Utc::now);
                let homes: Vec<PathBuf> = match &place {
                    Place::Own => Vec::new(),
                    Place::Codex(home) => vec![home.clone()],
                };
                // What can't be cleared now is left for the next hold.
                for problem in copies.sweep(&homes) {
                    eprintln!(
                        "clearing the plugin copies: {:#}",
                        anyhow::Error::from(problem)
                    );
                }
                Ok(service::hold(&mut copies, &place, &holding.plugins))
            })
            .await;
        held.unwrap_or_else(|error| Err(HoldError::Unavailable(error.into())))
    }
}

/// Run `work` with a store of its own, holding `revisions.lock` in `state`. A retiring
/// runtime may still be writing a copy while its successor starts, so the lock is the file's,
/// not one process's.
fn exclusive<T>(
    state: &std::path::Path,
    key: &str,
    work: impl FnOnce(&mut Store, &std::path::Path, &str) -> Result<T>,
) -> Result<T> {
    let path = state.join("revisions.lock");
    let turn = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    turn.lock()
        .with_context(|| format!("cannot lock {}", path.display()))?;
    let mut store = Store::open(state)?;
    work(&mut store, state, key)
}

/// What a task serving one session shares with the runtime.
struct Attendant {
    worker: Rc<Worker>,
    writer: Rc<Writer>,
    upgrade: Rc<Upgrade>,
    retire: Rc<watch::Sender<bool>>,
    presence: Rc<Presence>,
    signals: mpsc::Sender<Signal>,
}

impl Attendant {
    /// Serve one session: answer its greeting, deliver its pending messages and record each
    /// receipt, until it leaves or the runtime does.
    async fn attend(self, mut peer: Peer) {
        let mut leaving = self.retire.subscribe();
        let greeting = match timeout(GREETING, peer.greeting()).await {
            Ok(Ok(greeting)) => greeting,
            Ok(Err(GreetingError::Closed)) | Err(_) => return,
            Ok(Err(error)) => {
                eprintln!("a session's greeting: {error:#}");
                // A later build's greeting may not read here, but its program still replaced
                // this one's.
                if !*leaving.borrow() && self.upgrade.happened() {
                    self.retire_for(&mut peer, "a later build").await;
                }
                return;
            }
        };
        if *leaving.borrow() {
            let _ = peer.retire().await;
            return;
        }
        if self.upgrade.happened() {
            self.retire_for(&mut peer, &format!("build {}", greeting.build))
                .await;
            return;
        }
        if peer.welcome(std::process::id()).await.is_err() || greeting.protocol != PROTOCOL {
            // A session of another protocol runs without a runtime; this one stays.
            return;
        }
        self.presence.arrive();
        // The session may have registered a wait: read it now. A session the runtime retires for
        // gets here never, so a retiring runtime starts no new round of polling.
        let _ = self.signals.send(Signal::Poll);
        if let Err(error) = self.serve(&mut peer, greeting.session, &mut leaving).await {
            eprintln!("serving a session: {error:#}");
        }
        self.presence.leave();
    }

    /// Retire this runtime, whose program was replaced, telling the session that found it.
    async fn retire_for(&self, peer: &mut Peer, session: &str) {
        eprintln!(
            "{} was replaced; retiring for a session of {session}",
            self.upgrade.program.display()
        );
        let _ = self.retire.send(true);
        let _ = peer.retire().await;
    }

    async fn serve(
        &self,
        peer: &mut Peer,
        session: Option<tj::domain::session::Handle>,
        leaving: &mut watch::Receiver<bool>,
    ) -> Result<()> {
        if let Some(session) = session {
            for message in self.worker.pending(session).await? {
                peer.deliver(&message).await?;
            }
        }
        loop {
            tokio::select! {
                request = peer.request() => match request {
                    Ok(Request::Received(id)) => {
                        let session = session
                            .ok_or_else(|| anyhow!("a session that named no conversation sent a receipt"))?;
                        self.worker.record_receipt(session, id).await?;
                    }
                    Ok(Request::Hold(holding)) => {
                        let held = self.writer.hold(*holding).await;
                        peer.answer_hold(&held).await?;
                    }
                    Ok(Request::Linger) => {
                        linger().await;
                        peer.answer_linger().await?;
                    }
                    Err(RequestError::Closed) => return Ok(()),
                    Err(error) => return Err(error.into()),
                },
                _ = leaving.changed() => {
                    peer.retire().await?;
                    return Ok(());
                }
            }
        }
    }
}

/// The program a process runs, as the system names it.
#[ext(PathExt)]
impl Path {
    /// The program as installed: Linux names the program a process runs with ` (deleted)`
    /// after it once an update replaced the file.
    fn to_installed(&self) -> PathBuf {
        self.to_str()
            .and_then(|path| path.strip_suffix(" (deleted)"))
            .map_or_else(|| self.to_path_buf(), PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_an_update_replaced_is_named_to_installed() {
        assert_eq!(
            Path::new("/home/u/.cargo/bin/tj (deleted)").to_installed(),
            PathBuf::from("/home/u/.cargo/bin/tj")
        );
        assert_eq!(
            Path::new("/home/u/.cargo/bin/tj").to_installed(),
            PathBuf::from("/home/u/.cargo/bin/tj")
        );
    }
}
